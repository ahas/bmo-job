//! Queues: paused or open, under holds or not, and how many items wait in each (docs/api.md, "Queues").

use bmo_job_client::{
  EventKind, Hold, NewHold, Page, Queue, QueueChange, QueueQuery, QueueState, ReplacedHold, RunningWork,
};
use serde::Deserialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use super::events::{EventKeys, emit};
use super::{Store, Tx, filled, from_json, page_limit, paged, stored, to_json};
use crate::refusal::Refusal;

const QUEUE_COLUMNS: &str = "name, state, holds, last_hold_id, changed_at, \
  (SELECT COUNT(*) FROM items WHERE items.queue_name = queues.name AND items.state = 'open') AS open_count, \
  (SELECT COUNT(*) FROM items WHERE items.queue_name = queues.name AND items.state = 'leased') AS leased_count";

fn queue_from(row: &SqliteRow) -> Result<Queue, Refusal> {
  Ok(Queue {
    name: row.try_get("name")?,
    state: stored(row.try_get("state")?, QueueState::parse)?,
    holds: stored_holds(row.try_get::<&str, _>("holds")?, row.try_get("last_hold_id")?)?,
    open_count: row.try_get("open_count")?,
    leased_count: row.try_get("leased_count")?,
    changed_at: row.try_get("changed_at")?,
    running_work: None,
  })
}

/// A hold as the store keeps it: one written before holds were keyed carries no key.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredHold {
  #[serde(default)]
  id: Option<i64>,
  reason: String,
  actor_name: String,
  #[serde(default)]
  until: Option<i64>,
}

/// A queue's holds as its column keeps them, each with its key: one kept with none takes the next past the last
/// key the queue gave, in the order they stand, so every read names it alike until a change writes it.
pub(crate) fn stored_holds(text: &str, last_hold_id: i64) -> Result<Vec<Hold>, Refusal> {
  let stored: Vec<StoredHold> = from_json(text)?;
  let mut next = last_hold_id.max(stored.iter().filter_map(|hold| hold.id).max().unwrap_or(0));

  Ok(
    stored
      .into_iter()
      .map(|hold| Hold {
        id: hold.id.unwrap_or_else(|| {
          next += 1;
          next
        }),
        reason: hold.reason,
        actor_name: hold.actor_name,
        until: hold.until,
      })
      .collect(),
  )
}

/// The keys a queue gives its holds: past every key it gave before, so a key released, run out or replaced is never
/// given again.
pub(crate) struct HoldKeys {
  last: i64,
}

impl HoldKeys {
  /// The keys of a queue whose last given key is `last`, past every hold it carries.
  pub(crate) fn past(last: i64, holds: &[Hold]) -> Self {
    Self {
      last: holds.iter().map(|hold| hold.id).fold(last, i64::max),
    }
  }

  /// The last key given, which the queue's row keeps.
  pub(crate) fn last(&self) -> i64 {
    self.last
  }

  /// A hold as a caller gave it, checked, under the key `kept` names where it is given, else the next one.
  fn keyed(
    &mut self,
    reason: String,
    actor_name: String,
    until: Option<i64>,
    kept: Option<i64>,
  ) -> Result<Hold, Refusal> {
    filled("hold's reason", &reason)?;
    filled("hold's actorName", &actor_name)?;
    let id = match kept {
      Some(id) => id,
      None => {
        self.last += 1;
        self.last
      }
    };

    Ok(Hold {
      id,
      reason,
      actor_name,
      until,
    })
  }
}

/// The last key a queue gave a hold, as its row keeps it.
async fn last_hold_id(tx: &mut Tx, name: &str) -> Result<i64, Refusal> {
  Ok(
    sqlx::query_scalar("SELECT last_hold_id FROM queues WHERE name = $1")
      .bind(name)
      .fetch_optional(&mut **tx)
      .await?
      .unwrap_or(0),
  )
}

/// Writes a queue's holds and the last key it gave.
pub(crate) async fn write_holds(
  tx: &mut Tx,
  name: &str,
  holds: &[Hold],
  keys: &HoldKeys,
  now: i64,
) -> Result<(), Refusal> {
  sqlx::query("UPDATE queues SET holds = $1, last_hold_id = $2, changed_at = $3 WHERE name = $4")
    .bind(to_json(&holds))
    .bind(keys.last())
    .bind(now)
    .bind(name)
    .execute(&mut **tx)
    .await?;
  Ok(())
}

/// Makes the queue stand where it does not yet.
pub(crate) async fn ensure_queue(tx: &mut Tx, name: &str, now: i64) -> Result<(), Refusal> {
  sqlx::query("INSERT INTO queues (name, state, holds, changed_at) VALUES ($1, 'open', '[]', $2) ON CONFLICT DO NOTHING")
    .bind(name)
    .bind(now)
    .execute(&mut **tx)
    .await?;
  Ok(())
}

/// The queue named, or none.
pub(crate) async fn find_queue(tx: &mut Tx, name: &str) -> Result<Option<Queue>, Refusal> {
  let row = sqlx::query(&format!("SELECT {QUEUE_COLUMNS} FROM queues WHERE name = $1"))
    .bind(name)
    .fetch_optional(&mut **tx)
    .await?;
  row.as_ref().map(queue_from).transpose()
}

async fn queue_at(tx: &mut Tx, name: &str) -> Result<Queue, Refusal> {
  find_queue(tx, name)
    .await?
    .ok_or_else(|| Refusal::not_found(format!("There is no queue {name:?}.")))
}

/// Whether a hold stands at `now`: it has no end, or its end has not come.
pub(crate) fn hold_stands(hold: &Hold, now: i64) -> bool {
  hold.until.is_none_or(|until| until > now)
}

/// Whether the queue gives leases at `now`: open, and under no standing hold.
pub(crate) fn gives_leases(queue: &Queue, now: i64) -> bool {
  queue.state == QueueState::Open && !queue.holds.iter().any(|hold| hold_stands(hold, now))
}

/// Tells that the queue changed.
pub(crate) async fn told_queue(tx: &mut Tx, at: i64, queue: &Queue) -> Result<(), Refusal> {
  let keys = EventKeys {
    queue_name: Some(queue.name.clone()),
    ..EventKeys::default()
  };
  emit(tx, at, EventKind::QueueChanged.as_str(), queue, &keys).await?;
  Ok(())
}

impl Store {
  /// Every queue, by name.
  pub async fn queues(&self, query: &QueueQuery) -> Result<Page<Queue>, Refusal> {
    let limit = page_limit(query.limit)?;
    let mut tx = self.begin().await?;
    let rows =
      sqlx::query(&format!("SELECT {QUEUE_COLUMNS} FROM queues WHERE name > $1 ORDER BY name LIMIT $2"))
        .bind(query.after.clone().unwrap_or_default())
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    let queues = rows.iter().map(queue_from).collect::<Result<Vec<_>, _>>()?;
    Ok(paged(queues, limit))
  }

  pub async fn queue(&self, name: &str) -> Result<Queue, Refusal> {
    let mut tx = self.begin().await?;
    let queue = queue_at(&mut tx, name).await?;
    tx.commit().await?;
    Ok(queue)
  }

  /// Pauses or opens a queue, and replaces its holds whole: a hold given with the key of one the queue carries keeps
  /// it, and every other takes a new one.
  pub async fn change_queue(&self, name: &str, change: QueueChange) -> Result<Queue, Refusal> {
    self
      .write_queue(name, |queue, keys| {
        if let Some(state) = change.state {
          queue.state = state;
        }
        if let Some(given) = change.holds {
          let mut holds: Vec<Hold> = Vec::with_capacity(given.len());
          for ReplacedHold {
            id,
            reason,
            actor_name,
            until,
          } in given
          {
            let carried = id.filter(|id| {
              queue.holds.iter().any(|hold| hold.id == *id) && !holds.iter().any(|hold| hold.id == *id)
            });
            holds.push(keys.keyed(reason, actor_name, until, carried)?);
          }
          queue.holds = holds;
        }
        Ok(())
      })
      .await
  }

  /// Adds one hold to a queue, under a key it never gave before.
  pub async fn add_hold(&self, name: &str, hold: NewHold) -> Result<Queue, Refusal> {
    self
      .write_queue(name, |queue, keys| {
        let hold = keys.keyed(hold.reason, hold.actor_name, hold.until, None)?;
        queue.holds.push(hold);
        Ok(())
      })
      .await
  }

  /// Releases the one hold of a queue its key names.
  pub async fn release_hold(&self, name: &str, hold_id: i64) -> Result<Queue, Refusal> {
    self
      .write_queue(name, |queue, _| {
        let before = queue.holds.len();
        queue.holds.retain(|hold| hold.id != hold_id);
        if queue.holds.len() == before {
          return Err(Refusal::not_found(format!("The queue {name:?} carries no hold {hold_id}.")));
        }
        Ok(())
      })
      .await
  }

  // Changes a queue as `change` says and writes it, telling that it changed; the leases standing in it keep their
  // work running to its end (docs/api.md, Queues), which the answer says.
  async fn write_queue(
    &self,
    name: &str,
    change: impl FnOnce(&mut Queue, &mut HoldKeys) -> Result<(), Refusal>,
  ) -> Result<Queue, Refusal> {
    let now = self.now();
    let mut tx = self.begin().await?;
    let mut queue = queue_at(&mut tx, name).await?;
    let mut keys = HoldKeys::past(last_hold_id(&mut tx, name).await?, &queue.holds);
    change(&mut queue, &mut keys)?;
    queue.changed_at = now;
    sqlx::query("UPDATE queues SET state = $1 WHERE name = $2")
      .bind(queue.state.as_str())
      .bind(&queue.name)
      .execute(&mut *tx)
      .await?;
    write_holds(&mut tx, &queue.name, &queue.holds, &keys, now).await?;
    told_queue(&mut tx, now, &queue).await?;
    self.commit(tx).await?;

    if queue.leased_count > 0 {
      queue.running_work = Some(RunningWork::RunToEnd);
    }

    Ok(queue)
  }
}
