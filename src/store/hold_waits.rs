//! What a hold waits for: the items a held item waits on and the moment of each, settled in the transaction of the
//! change that brings the moment, never by a pass that looks (docs/api.md, Items, "What a hold waits for").

use bmo_job_client::{
  Code, EventKind, HoldUntil, HoldWait, HoldWaitGiven, Item, ItemEvent, ItemState, WaitOutcome,
};

use super::events::emit;
use super::items::{find_item, item_at, item_keys, save_item};
use super::{OWN_NAME, Tx};
use crate::refusal::Refusal;

/// How a wait for `until` on `waited` stands: met where the item reached the moment, unreachable where it ended
/// so the moment cannot come, none while it may still come.
pub(crate) fn outcome(until: HoldUntil, waited: &Item) -> Option<WaitOutcome> {
  match (waited.state, until) {
    (ItemState::Done, HoldUntil::Done) => Some(WaitOutcome::Met),
    (ItemState::Done, HoldUntil::Live) if waited.close_record.is_empty() => Some(WaitOutcome::Met),
    (ItemState::Dropped | ItemState::Merged, _) => Some(WaitOutcome::Unreachable),
    _ => None,
  }
}

/// The waits a change gives `held`, each judged: an item of its own other than `held`, named once, whose moment
/// has not come yet and still can.
pub(crate) async fn waits_given(
  tx: &mut Tx,
  held: i64,
  given: Vec<HoldWaitGiven>,
) -> Result<Vec<HoldWait>, Refusal> {
  let mut waits: Vec<HoldWait> = Vec::with_capacity(given.len());

  for wait in given {
    if wait.item == held {
      return Err(Refusal::bad_request("A hold cannot wait on its own item."));
    }
    if waits.iter().any(|kept| kept.item == wait.item) {
      return Err(Refusal::bad_request(format!(
        "waitsFor names the item {} twice; name each item once, with the one moment it waits for.",
        wait.item
      )));
    }
    let Some(waited) = find_item(tx, wait.item).await? else {
      return Err(Refusal::new(Code::UnknownItem, format!("There is no item {} to wait on.", wait.item)));
    };
    match outcome(wait.until, &waited) {
      Some(WaitOutcome::Met) => {
        return Err(
          Refusal::conflict(format!(
            "The item {} is {} already, so a hold waiting for it would wait on nothing.",
            wait.item,
            reached(wait.until)
          ))
          .next("Go on with the work now, or hold it for the reason that still stands."),
        );
      }
      Some(WaitOutcome::Unreachable) => {
        return Err(
          Refusal::conflict(format!(
            "The item {} is {}, so it will never be {}.",
            wait.item,
            waited.state,
            reached(wait.until)
          ))
          .next("Wait on the item its work went to, or decide the work without it."),
        );
      }
      None => {}
    }
    waits.push(HoldWait {
      item: wait.item,
      until: wait.until,
      outcome: None,
      ended_at: None,
    });
  }

  Ok(waits)
}

/// The moment `until` names, as a sentence says it.
fn reached(until: HoldUntil) -> &'static str {
  match until {
    HoldUntil::Done => "done",
    HoldUntil::Live => "done with nothing left to go live",
  }
}

/// Settles every wait on `waited` its change brings to an end, in that change's transaction: each held item
/// waiting on it keeps how and when its wait ended and is told as `item.changed`, and one whose every wait has
/// ended is told as `item.wait-ended` beside it.
pub(crate) async fn settle_waits_on(tx: &mut Tx, now: i64, waited: &Item) -> Result<(), Refusal> {
  let held: Vec<i64> = sqlx::query_scalar(
    "SELECT id FROM items WHERE state = 'held' AND EXISTS (SELECT 1 FROM json_each(items.hold_waits) \
     WHERE json_extract(json_each.value, '$.item') = $1 AND json_extract(json_each.value, '$.outcome') IS NULL) \
     ORDER BY id",
  )
  .bind(waited.id)
  .fetch_all(&mut **tx)
  .await?;

  for id in held {
    let mut item = item_at(tx, id).await?;
    let Some(hold) = item.hold.as_mut() else { continue };
    let mut settled = false;

    for wait in hold
      .waits_for
      .iter_mut()
      .filter(|wait| wait.item == waited.id && wait.outcome.is_none())
    {
      if let Some(outcome) = outcome(wait.until, waited) {
        wait.outcome = Some(outcome);
        wait.ended_at = Some(now);
        settled = true;
      }
    }
    if !settled {
      continue;
    }
    let ended = hold.waits_for.iter().all(|wait| wait.outcome.is_some());

    item.changed_at = now;
    save_item(tx, &item).await?;
    let told = ItemEvent {
      item: item.clone(),
      previous_state: None,
      changed_by: Some(OWN_NAME.to_owned()),
    };
    emit(tx, now, EventKind::ItemChanged.as_str(), &told, &item_keys(&item)).await?;
    if ended {
      emit(tx, now, EventKind::ItemWaitEnded.as_str(), &told, &item_keys(&item)).await?;
    }
  }

  Ok(())
}
