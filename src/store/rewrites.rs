//! An item's own three texts and the one act that writes them (docs/api.md, Items, 「Its three texts」): the
//! rewrite, which sets the background and goal, adds the conversation pieces an instruction brought, and keeps the
//! words it superseded as one row no job is ever launched from.

use bmo_job_client::{
  ConversationEntry, ConversationPiece, Item, ItemRewrite, ItemState, Page, Rewrite, RunningWork,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use super::items::{item_at, save_item, told_changed};
use super::{Store, Tx, filled, page_limit, paged};
use crate::access::Caller;
use crate::refusal::Refusal;

/// The conversation a raise or a rewrite leaves: the pieces given, each timed at `now` where it names no time.
pub(crate) fn pieces_into(pieces: Vec<ConversationPiece>, now: i64) -> Vec<ConversationEntry> {
  pieces.into_iter().map(|piece| piece.entry(now)).collect()
}

/// Why a raise is refused for naming a `brief`: nothing writes one, since an item's own words are three.
pub(crate) fn refuse_brief(named: bool) -> Result<(), Refusal> {
  if !named {
    return Ok(());
  }

  Err(
    Refusal::bad_request(
      "An item's own words are its goal, its background and its conversation; there is no brief.",
    )
    .next("Name the words as `goal`, and what stands around the work as `background`."),
  )
}

/// Why a change of an item is refused for naming one of its own texts: they move only with a rewrite, which keeps
/// what it supersedes.
pub(crate) fn refuse_text_change(named: bool) -> Result<(), Refusal> {
  if !named {
    return Ok(());
  }

  Err(
    Refusal::bad_request(
      "An item's background, goal and conversation are written by a rewrite, which keeps the words it supersedes, \
       and not by a change of the item.",
    )
    .next("Rewrite the item through POST /items/{itemId}/rewrites."),
  )
}

fn rewrite_from(row: &SqliteRow) -> Result<Rewrite, Refusal> {
  Ok(Rewrite {
    id: row.try_get("id")?,
    item_id: row.try_get("item_id")?,
    background: row.try_get("background")?,
    goal: row.try_get("goal")?,
    found: row.try_get("found")?,
    actor_name: row.try_get("actor_name")?,
    at: row.try_get("at")?,
  })
}

/// One background and goal, as the item stands: empty where it holds none, which is what a rewrite row keeps.
fn stood(text: &Option<String>) -> String {
  text.clone().unwrap_or_default()
}

/// The words a rewrite takes out of the item, kept as one row: the background, goal and found as they stood, with
/// the empty standing for the none the item had.
async fn supersede(
  tx: &mut Tx,
  item_id: i64,
  stood: (&str, &str, &str),
  actor_name: &str,
  now: i64,
) -> Result<(), Refusal> {
  let (stood_background, stood_goal, stood_found) = stood;

  sqlx::query(
    "INSERT INTO rewrites (item_id, background, goal, found, actor_name, at) VALUES ($1, $2, $3, $4, $5, $6)",
  )
  .bind(item_id)
  .bind(stood_background)
  .bind(stood_goal)
  .bind(stood_found)
  .bind(actor_name)
  .bind(now)
  .execute(&mut **tx)
  .await?;
  Ok(())
}

impl Store {
  /// Rewrites the item's own words in one act: the texts, the conversation and the plan ahead of the work go in
  /// one transaction, and the background and goal this takes out of the item become one rewrite row. The answer
  /// says what the change does to the work a lease stands for, which is that it runs on to its end.
  pub async fn rewrite_item(
    &self,
    item_id: i64,
    rewrite: ItemRewrite,
    caller: &Caller,
  ) -> Result<Item, Refusal> {
    let ItemRewrite {
      actor_name,
      background,
      goal,
      found,
      conversation,
    } = rewrite;
    filled("actorName", &actor_name)?;

    if background.is_none() && goal.is_none() && found.is_none() && conversation.is_empty() {
      return Err(Refusal::bad_request(
        "A rewrite writes the item's own words: name a background, a goal, what was found or the conversation \
         pieces to add.",
      ));
    }

    if let Some(background) = background.as_deref() {
      filled("background", background)?;
    }
    if let Some(found) = found.as_deref() {
      filled("found", found)?;
    }
    if let Some(goal) = goal.as_deref() {
      filled("goal", goal)?;
    }
    for piece in &conversation {
      filled("speakerName", &piece.speaker_name)?;
      filled("text", &piece.text)?;
    }

    let now = self.now();
    let mut tx = self.begin().await?;
    let mut item = item_at(&mut tx, item_id).await?;
    let previous = item.state;

    if item.state.is_final() {
      return Err(Refusal::conflict(format!(
        "The item {item_id} is {}, which says what it says: no rewrite reaches it.",
        item.state
      )));
    }

    let (stood_background, stood_goal, stood_found) =
      (stood(&item.background), stood(&item.goal), stood(&item.found));
    let wrote_text = (background.is_some() && background.as_deref() != item.background.as_deref())
      || (goal.is_some() && goal.as_deref() != item.goal.as_deref())
      || (found.is_some() && found.as_deref() != item.found.as_deref());

    if let Some(background) = background {
      item.background = Some(background);
    }
    if let Some(goal) = goal {
      item.goal = Some(goal);
    }
    if let Some(found) = found {
      item.found = Some(found);
    }

    if !conversation.is_empty() {
      item.conversation.extend(pieces_into(conversation, now));
    }

    // Only words that stood are superseded: an item raised with no background and no goal, or a rewrite that
    // writes the same words again, leaves no row behind.
    if wrote_text && !(stood_background.is_empty() && stood_goal.is_empty() && stood_found.is_empty()) {
      supersede(&mut tx, item_id, (&stood_background, &stood_goal, &stood_found), &actor_name, now).await?;
    }

    item.changed_at = now;
    save_item(&mut tx, &item).await?;
    told_changed(&mut tx, now, &item, previous, caller.name.as_deref()).await?;

    self.commit(tx).await?;

    // A rewrite never stops the work under way: the words reach the item, and the stage
    // runs to its end (docs/api.md, Items, 「Its three texts」).
    if previous == ItemState::Leased {
      item.running_work = Some(RunningWork::RunToEnd);
    }

    Ok(item)
  }

  /// The item's rewrites past `after`, oldest first: the words each one took out of the item. No job is launched
  /// from this read, and no event carries these words.
  pub async fn rewrites(
    &self,
    item_id: i64,
    after: Option<i64>,
    limit: Option<i64>,
  ) -> Result<Page<Rewrite>, Refusal> {
    let limit = page_limit(limit)?;
    let mut tx = self.begin().await?;
    item_at(&mut tx, item_id).await?;
    let rows = sqlx::query(
      "SELECT id, item_id, background, goal, found, actor_name, at FROM rewrites WHERE item_id = $1 AND id > $2 \
       ORDER BY id LIMIT $3",
    )
    .bind(item_id)
    .bind(after.unwrap_or(0))
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let rewrites = rows.iter().map(rewrite_from).collect::<Result<Vec<_>, _>>()?;
    Ok(paged(rewrites, limit))
  }
}
