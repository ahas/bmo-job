//! Queues: paused or open, under holds or not, and how many items wait in each (docs/api.md, "Queues").

use bmo_job_client::{
  EventKind, Hold, NewHold, Page, Queue, QueueChange, QueueQuery, QueueState, RunningWork,
};
use serde::Deserialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use super::events::{EventKeys, emit};
use super::{Store, Tx, filled, from_json, page_limit, paged, stored, to_json};
use crate::refusal::Refusal;

const QUEUE_COLUMNS: &str = "name, state, holds, changed_at, \
  (SELECT COUNT(*) FROM items WHERE items.queue_name = queues.name AND items.state = 'open') AS open_count, \
  (SELECT COUNT(*) FROM items WHERE items.queue_name = queues.name AND items.state = 'leased') AS leased_count";

fn queue_from(row: &SqliteRow) -> Result<Queue, Refusal> {
  Ok(Queue {
    name: row.try_get("name")?,
    state: stored(row.try_get("state")?, QueueState::parse)?,
    holds: stored_holds(row.try_get::<&str, _>("holds")?)?,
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

/// A queue's holds as its column keeps them, each with its key: one kept with none takes the next past the
/// highest, in the order they stand, so every read names it alike until a change writes it.
pub(crate) fn stored_holds(text: &str) -> Result<Vec<Hold>, Refusal> {
  let stored: Vec<StoredHold> = from_json(text)?;
  let mut next = stored.iter().filter_map(|hold| hold.id).max().unwrap_or(0);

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

/// The key the next hold of `holds` takes: larger than every one of them.
fn next_hold_id(holds: &[Hold]) -> i64 {
  holds.iter().map(|hold| hold.id).max().unwrap_or(0) + 1
}

/// A hold as a caller gave it, checked, keyed as the next of `holds`.
fn keyed(hold: NewHold, holds: &[Hold]) -> Result<Hold, Refusal> {
  filled("hold's reason", &hold.reason)?;
  filled("hold's actorName", &hold.actor_name)?;

  Ok(Hold {
    id: next_hold_id(holds),
    reason: hold.reason,
    actor_name: hold.actor_name,
    until: hold.until,
  })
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

  /// Pauses or opens a queue, and replaces its holds whole, each keyed afresh.
  pub async fn change_queue(&self, name: &str, change: QueueChange) -> Result<Queue, Refusal> {
    let mut holds: Option<Vec<Hold>> = None;
    if let Some(given) = change.holds {
      let mut keyed_holds = Vec::with_capacity(given.len());
      for hold in given {
        let hold = keyed(hold, &keyed_holds)?;
        keyed_holds.push(hold);
      }
      holds = Some(keyed_holds);
    }
    self
      .write_queue(name, |queue| {
        if let Some(state) = change.state {
          queue.state = state;
        }
        if let Some(holds) = holds {
          queue.holds = holds;
        }
        Ok(())
      })
      .await
  }

  /// Adds one hold to a queue, keyed past every hold it carries.
  pub async fn add_hold(&self, name: &str, hold: NewHold) -> Result<Queue, Refusal> {
    self
      .write_queue(name, |queue| {
        let hold = keyed(hold, &queue.holds)?;
        queue.holds.push(hold);
        Ok(())
      })
      .await
  }

  /// Releases the one hold of a queue its key names.
  pub async fn release_hold(&self, name: &str, hold_id: i64) -> Result<Queue, Refusal> {
    self
      .write_queue(name, |queue| {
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
    change: impl FnOnce(&mut Queue) -> Result<(), Refusal>,
  ) -> Result<Queue, Refusal> {
    let now = self.now();
    let mut tx = self.begin().await?;
    let mut queue = queue_at(&mut tx, name).await?;
    change(&mut queue)?;
    queue.changed_at = now;
    sqlx::query("UPDATE queues SET state = $1, holds = $2, changed_at = $3 WHERE name = $4")
      .bind(queue.state.as_str())
      .bind(to_json(&queue.holds))
      .bind(now)
      .bind(&queue.name)
      .execute(&mut *tx)
      .await?;
    told_queue(&mut tx, now, &queue).await?;
    self.commit(tx).await?;

    if queue.leased_count > 0 {
      queue.running_work = Some(RunningWork::RunToEnd);
    }

    Ok(queue)
  }
}
