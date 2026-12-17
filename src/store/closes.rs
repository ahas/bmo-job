//! Where an item's closes stand, and the one move of them (docs/api.md, 「Where its closes stand」). The record is
//! the service's whole judgement of a merge: an entry reaches `waiting-batch` only through `open`, at the commit
//! `open` named, so a commit standing on a main branch is on its own the record that somebody examined it. What a
//! caller may move is read from who the token names, and nothing outside this module writes the record.

use bmo_job_client::{Close, CloseMove, ClosePhase, Code, EventKind, ItemEvent};

use super::events::emit;
use super::hold_waits::settle_waits_on;
use super::items::{item_at, item_keys, save_item};
use super::{Store, Tx};
use crate::access::Caller;
use crate::refusal::Refusal;
use crate::same_repository;

/// Whether two `repository` values name one repository: each names it, under either of its two names, or
/// neither names one.
fn names_one(one: &Option<String>, other: &Option<String>) -> bool {
  match (one, other) {
    (Some(one), Some(other)) => same_repository(one, other),
    (None, None) => true,
    _ => false,
  }
}

/// The entry of `record` standing for the repository `move` names, under either of its names. An item closed in
/// one repository that names none keeps one unnamed entry, so an unnamed move is that entry.
fn held<'a>(record: &'a [Close], move_of: &CloseMove) -> Option<&'a Close> {
  record.iter().find(|entry| names_one(&entry.repository, &move_of.repository))
}

fn named(repository: &Option<String>) -> String {
  repository.clone().unwrap_or_else(|| "the repository".to_owned())
}

/// Where a move takes an entry from, as the record stands.
fn from(standing: Option<&Close>) -> Option<ClosePhase> {
  standing.map(|entry| entry.phase)
}

/// Why a move is refused whoever makes it: an entry standing at no phase names no commit, so a phase that names
/// one must be given it (docs/api.md, 「Where its closes stand」).
fn shapeless(move_of: &CloseMove, standing: Option<&Close>) -> Option<Refusal> {
  if !matches!(move_of.phase, Some(ClosePhase::Open | ClosePhase::WaitingBatch))
    || move_of.commit.is_some()
    || standing.is_some_and(|entry| entry.commit.is_some())
  {
    return None;
  }

  Some(Refusal::bad_request(format!(
    "A close moving {} to {} names the commit it stands at.",
    named(&move_of.repository),
    move_of.phase.map_or("", ClosePhase::as_str)
  )))
}

/// Why a caller that supervises nothing is refused in moving an entry, and what it waits for; none where the move
/// walks the phases as they stand and carries the commit the entry was permitted at. A `testing` entry moves back
/// to `open` at the same commit, which is a close giving up and no new permission.
fn refusal(item: i64, move_of: &CloseMove, standing: Option<&Close>) -> Option<Refusal> {
  let what = named(&move_of.repository);
  let asked = move_of.phase;
  let stood = from(standing);

  // A permission names the commit the examination passed: only the caller that examines the work gives a new one,
  // and a commit is new whenever the move names another than the entry's own.
  if asked == Some(ClosePhase::Open)
    && move_of.commit.is_some()
    && move_of.commit != standing.and_then(|entry| entry.commit.clone())
  {
    return Some(
      Refusal::new(
        Code::CloseSupervisor,
        format!(
          "{what}'s commit {commit} was never examined: only a caller that supervises the work permits a merge, \
           and a close gives up only to the permission it came from.",
          commit = move_of.commit.clone().unwrap_or_default()
        ),
      )
      .who_may("a caller the settings mark as supervising")
      .next("Let the review examine what the checkout holds now, then close again."),
    );
  }

  match (stood, asked) {
    // Only the caller that examines the work opens a merge; a close giving up returns to the permission it came
    // from, which is the same commit and so no new permission.
    (stood, Some(ClosePhase::Open)) if !matches!(stood, Some(ClosePhase::Open | ClosePhase::Testing)) => Some(
      Refusal::new(
        Code::CloseSupervisor,
        format!("Only a caller that supervises the work permits a merge, and {what} is not permitted."),
      )
      .who_may("a caller the settings mark as supervising"),
    ),
    (None, Some(_)) if asked != Some(ClosePhase::Open) => Some(
      Refusal::new(
        Code::CloseOrdered,
        format!(
          "Item {item} holds no permission to merge {what}, so the close that asks to be {} is refused. It waits \
           for the examination of every stage that works before the merge.",
          asked.map_or("taken back", ClosePhase::as_str)
        ),
      )
      .who_may("the review that examines the work")
      .next(
        "Finish the stage under way and report it; the close is handed over by itself once the last stage before \
         it passes, and a job's close merges only what its review examined.",
      ),
    ),
    (None, Some(ClosePhase::Open)) => None,
    // A merged commit waits for its deployment: nothing but what reads what is live moves it again.
    (Some(ClosePhase::WaitingBatch), Some(to)) if to != ClosePhase::WaitingBatch => Some(
      Refusal::new(
        Code::CloseOrdered,
        format!(
          "{what}'s close stands merged at {}, so it neither returns to {} nor is checked again: item {item} \
           waits for {what}'s batch deployment.",
          standing.and_then(|entry| entry.commit.clone()).unwrap_or_default(),
          to.as_str(),
        ),
      )
      .who_may("the watch that reads what stands live"),
    ),
    (Some(ClosePhase::WaitingBatch), None) => Some(
      Refusal::new(
        Code::CloseOrdered,
        format!(
          "{what}'s close merged its commit and waits for {what}'s batch deployment, so only the one that reads \
           what stands live takes it back; item {item} is not deployed yet."
        ),
      )
      .who_may("the watch that reads what stands live"),
    ),
    _ => None,
  }
}

/// `record` with `entry` written: in place where the repository already stands, under either of its names, and
/// standing under the name `entry` gives it from then on, else added at the end.
fn placed(record: &[Close], entry: Close) -> Vec<Close> {
  let mut moved = record.to_vec();

  match moved.iter().position(|standing| names_one(&standing.repository, &entry.repository)) {
    Some(at) => moved[at] = entry,
    None => moved.push(entry),
  }
  moved
}

/// The record's order is the order the change goes live, as the last call that named these repositories wrote
/// them: the entries `moves` names stand in its order, each repository once however it is spelled, and every
/// entry the call left alone keeps its place after them. This is how a close of several checkouts leaves its base
/// library's entry ahead of what builds against it, which is the order their deployments go in (docs/api.md,
/// 「Where its closes stand」).
fn ordered(record: Vec<Close>, moves: &[CloseMove]) -> Vec<Close> {
  let mut out: Vec<Close> = Vec::with_capacity(record.len());

  for repository in moves.iter().map(|move_of| move_of.repository.clone()).collect::<Vec<_>>() {
    if out.iter().any(|entry| names_one(&entry.repository, &repository)) {
      continue;
    }

    if let Some(entry) = record.iter().find(|entry| names_one(&entry.repository, &repository)) {
      out.push(entry.clone());
    }
  }

  out.extend(
    record
      .into_iter()
      .filter(|entry| !moves.iter().any(|move_of| names_one(&move_of.repository, &entry.repository))),
  );
  out
}

/// Moves `item`'s closes as `moves` says, each repository's in turn, and answers the record as it now stands.
/// Every move is judged against where that repository stands and against who the caller is: a caller the settings
/// mark as supervising moves an entry as it likes, and every other caller only along the phases, never into a
/// permission and never back from a merged commit (docs/api.md, 「Where its closes stand」). One move refused
/// leaves the record as it stood; a record the moves leave as it was writes nothing and tells nothing.
pub(crate) async fn moved(
  item: i64,
  moves: &[CloseMove],
  caller: &Caller,
  now: i64,
  tx: &mut Tx,
) -> Result<Vec<Close>, Refusal> {
  if moves.is_empty() {
    return Err(Refusal::bad_request(
      "A move of an item's closes names at least one repository.".to_owned(),
    ));
  }

  let stood = item_at(tx, item).await?;
  let mut record = stood.close_record.clone();

  for move_of in moves {
    let standing = held(&record, move_of);

    if let Some(refusal) = shapeless(move_of, standing) {
      return Err(refusal);
    }

    if !caller.supervises
      && let Some(refusal) = refusal(item, move_of, standing)
    {
      return Err(refusal);
    }

    record = match move_of.phase {
      None => {
        if let Some(at) = record.iter().position(|entry| names_one(&entry.repository, &move_of.repository))
        {
          record.remove(at);
        }
        record
      }
      // A move that names no commit stands at the one the entry already carries: the commit is what was
      // examined, and it is stated once, when the review permits and when the close merges.
      Some(phase) => placed(
        &record,
        Close {
          repository: move_of.repository.clone(),
          phase,
          commit: move_of.commit.clone().or_else(|| standing.and_then(|entry| entry.commit.clone())),
        },
      ),
    };
  }

  let record = ordered(record, moves);

  if record == stood.close_record {
    return Ok(record);
  }

  let mut moved = stood.clone();
  moved.close_record = record.clone();
  moved.changed_at = now;
  save_item(tx, &moved).await?;

  let told = ItemEvent {
    item: moved,
    previous_state: None,
    changed_by: caller.name.clone(),
  };
  emit(tx, now, EventKind::ItemChanged.as_str(), &told, &item_keys(&stood)).await?;
  settle_waits_on(tx, now, &told.item).await?;
  Ok(record)
}

impl Store {
  /// Where `item`'s closes stand, in the order its change goes live.
  pub async fn closes(&self, item: i64) -> Result<Vec<Close>, Refusal> {
    let mut tx = self.begin().await?;
    let stood = item_at(&mut tx, item).await?;
    self.commit(tx).await?;
    Ok(stood.close_record)
  }

  /// Moves `item`'s closes in a transaction of its own, as `moved` moves them in another's.
  pub async fn move_closes(
    &self,
    item: i64,
    moves: &[CloseMove],
    caller: &Caller,
  ) -> Result<Vec<Close>, Refusal> {
    let now = self.now();
    let mut tx = self.begin().await?;
    let record = moved(item, moves, caller, now, &mut tx).await?;
    self.commit(tx).await?;
    Ok(record)
  }
}
