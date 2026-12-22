//! The close record of the item as a close reads and writes it: what each standing moves, what the item waits on,
//! and what a review permitted to merge.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::time::Duration;

use bmo_job_client::{ClientFailure, Close, CloseMove, ClosePhase, ClosesMove, Item, JobClient};

use super::git::same_changes;
use crate::again::{Halt, until_answered};
use crate::close_watch::spoken;
use crate::same_repository;

/// How long one request writing an item's labels is waited for before it is taken as no answer.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// How long the labels are written again while the service gives no answer, before the close goes on.
pub const STANDING_WITHIN: Duration = Duration::from_secs(2 * 60);

/// The move of an item's close record that each standing is: the entry written at its phase, or taken back where
/// the close ended with nothing waiting (docs/api.md, 「Where its closes stand」). A close names its commit only
/// where it merged one: a move to `testing` keeps the permitted commit the entry already carries.
pub fn move_of(repository: &str, standing: &Standing) -> CloseMove {
  CloseMove {
    repository: Some(repository.to_owned()),
    phase: Some(match standing {
      Standing::Testing => ClosePhase::Testing,
      Standing::WaitingBatch(_) => ClosePhase::WaitingBatch,
      // Back to the permission it came from, at the commit that permission named, which the entry keeps.
      Standing::GivenUp => ClosePhase::Open,
      Standing::Off => {
        return CloseMove {
          repository: Some(repository.to_owned()),
          phase: None,
          commit: None,
        };
      }
    }),
    commit: match standing {
      Standing::WaitingBatch(commit) => Some(commit.clone()),
      _ => None,
    },
  }
}

/// The moves of an item's close record that `standings` are, each repository's in turn.
pub fn moves_of(standings: &[Stands]) -> Vec<CloseMove> {
  standings.iter().map(|(repository, standing)| move_of(repository, standing)).collect()
}

/// Where the close of `repository` stands in an item's record, under either of that repository's names: its
/// entry, or none where the item holds no close of that repository.
pub fn entry_of<'a>(record: &'a [Close], repository: &str) -> Option<&'a Close> {
  record
    .iter()
    .find(|entry| entry.repository.as_deref().is_some_and(|named| same_repository(named, repository)))
}

/// The commits an item waits on to be deployed: each repository whose close left its commit waiting on main, with
/// that commit, by repository name.
pub fn waiting_commits(record: &[Close]) -> BTreeMap<String, String> {
  record
    .iter()
    .filter(|entry| entry.phase == ClosePhase::WaitingBatch)
    .filter_map(|entry| Some((entry.repository.clone()?, entry.commit.clone()?)))
    .collect()
}

/// The commit an item's record says it waits on to be deployed, where it waits on one.
pub fn waiting_commit(item: &Item) -> Option<&str> {
  item
    .close_record
    .iter()
    .find(|entry| entry.phase == ClosePhase::WaitingBatch)?
    .commit
    .as_deref()
}

/// Why a close of the repository named `repository` at `head` is refused before it checks, rebases or pushes
/// anything, where the item's record stands as `record` and the close is made as `hand`: nothing a job's own run
/// merges goes to main without a permission naming the commit it stands at, and a head with other commits than
/// the examined one is new work, not a rebase (docs/api.md, 「Where its closes stand」).
pub fn permission_refusal(
  item: Option<i64>,
  record: &[Close],
  repository: &str,
  head: &str,
  hand: bool,
) -> Option<String> {
  if hand {
    return None;
  }

  let said = item.map_or_else(|| "no item".to_owned(), |item| format!("item {item}"));

  match entry_of(record, repository) {
    None => Some(format!(
      "{repository} is not permitted to merge: {said} holds no permission for it, so the close is refused before \
       anything is checked. It waits for the review to pass every stage that works before the merge; the close is \
       handed over by itself once the last of them passes."
    )),
    Some(entry) if entry.commit.as_deref().is_some_and(|one| one == head) => None,
    Some(entry) if entry.phase == ClosePhase::WaitingBatch => Some(format!(
      "{repository}'s close merged {} and {} stands at {head}: what the checkout holds beyond the merged commit \
       is not examined yet, so the close is refused before anything is checked. Let the review examine {head}, \
       then close again.",
      entry.commit.clone().unwrap_or_default(),
      repository
    )),
    Some(entry) => Some(format!(
      "{repository}'s permitted commit is {}, and the checkout stands at {head}: what the checkout holds beyond \
       the examined commit is not examined yet, so the close is refused before anything is checked. Let the \
       review examine {head}, then close again.",
      entry.commit.clone().unwrap_or_default()
    )),
  }
}

/// Why the close of `repository` standing at `head` is refused where its checkout is at `root` and its main
/// stands at `main`: the record's own judgement, unless the head carries the same changes over that main as the
/// commit the examination passed. A close that gave up after rebasing onto a main that had moved on left the
/// entry naming the commit from before the rebase, and the work it stands for is the examined work still
/// (docs/api.md, 「Where its closes stand」).
pub(super) fn refused_before(
  closing: &Closing,
  root: &Path,
  main: &str,
  repository: &str,
  head: &str,
) -> Option<String> {
  let refusal = closing.refused_at(repository, head)?;
  let permitted = entry_of(&closing.record, repository).and_then(|entry| entry.commit.as_deref());

  if permitted.is_some_and(|one| same_changes(root, main, one, head)) {
    return None;
  }

  Some(refusal)
}

/// Where a close stands, as its item's record says it: its check under way, its commit waiting on main for its
/// repository's batch deployment, given up before it merged, or spent with nothing left waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
  Testing,
  WaitingBatch(String),
  /// The close gave up before it merged anything: what the examination passed stays passed, so the same commit is
  /// closed again without another one.
  GivenUp,
  /// The close ended with nothing waiting: its commit is already live, or its repository deploys nothing in a
  /// batch, so the permission it was given is spent and its entry goes.
  Off,
}

/// A repository with where its close stands.
pub type Stands = (String, Standing);

/// Where the closes of several repositories stand written on their item at once, as one move of its record: the
/// service judges every repository's move against where it stands, and a record the moves leave as it was writes
/// nothing. A move the service refuses is a refusal, not a wait: the record moved under the close.
pub async fn write_standings(
  client: &JobClient,
  item: i64,
  standings: &[Stands],
) -> Result<(), ClientFailure> {
  let asked = ClosesMove {
    closes: moves_of(standings),
  };

  client.move_closes(item, &asked).await.map(drop)
}

/// Where the closes of several repositories stand written on their item at once, written again while the service
/// gives no answer, since a restart is no answer (docs/cli.md, 「`bmo-job job close`」), until it lands, `within`
/// has passed or `stop` ends. A request unanswered for `ANSWER_WITHIN` is no answer. A refusal, the clock and a
/// stop come back as the one line the close says before it goes on.
pub async fn keep_standings(
  client: &JobClient,
  item: i64,
  standings: &[Stands],
  within: Duration,
  stop: impl Future<Output = ()>,
) -> Result<(), String> {
  let stop = std::pin::pin!(stop);
  let write = || async {
    tokio::time::timeout(ANSWER_WITHIN, write_standings(client, item, standings))
      .await
      .unwrap_or_else(|_| {
        Err(ClientFailure::Unreachable(format!("no answer within {}", spoken(ANSWER_WITHIN))))
      })
  };

  match tokio::time::timeout(within, until_answered("job-close", stop, write)).await {
    Ok(written) => written.map_err(|halt| match halt {
      Halt::Answered(why) => format!("item {item} was not written on: {why}"),
      Halt::Stopped => format!("item {item} was not written on: the run was told to stop"),
    }),
    Err(_) => Err(format!(
      "item {item} was not written on: the job service gave no answer within {}",
      spoken(within)
    )),
  }
}

/// Where an item's closes stand, read again while the service gives no answer, as `keep_standings` writes again:
/// the close merges only what the record permits, so it goes nowhere without reading it (docs/api.md, 「Where its
/// closes stand」). A record the service cannot be asked for is no record: the close is refused, not trusted.
pub async fn keep_record(
  client: &JobClient,
  item: i64,
  within: Duration,
  stop: impl Future<Output = ()>,
) -> Result<Vec<Close>, String> {
  let stop = std::pin::pin!(stop);
  let read = || async {
    tokio::time::timeout(ANSWER_WITHIN, client.item(item))
      .await
      .map_err(|_| ClientFailure::Unreachable(format!("no answer within {}", spoken(ANSWER_WITHIN))))
      .and_then(|asked| asked)
      .map(|stood| stood.close_record)
  };

  match tokio::time::timeout(within, until_answered("job-close", stop, read)).await {
    Ok(Ok(record)) => Ok(record),
    Ok(Err(Halt::Answered(why))) => Err(format!("item {item} could not be read: {why}")),
    Ok(Err(Halt::Stopped)) => Err(format!("item {item} could not be read: the run was told to stop")),
    Err(_) => Err(format!(
      "item {item} could not be read: the job service gave no answer within {}",
      spoken(within)
    )),
  }
}

/// What the item the close writes on says before the close touches anything, and whose hand the close is made by
/// (docs/api.md, 「Where its closes stand」). A close made by a job merges what its review examined and nothing
/// else: the record's permission names the commit, and the head is compared with it before a fetch, a rebase or a
/// check. A close made by a caller the settings mark as supervising is a hand close: it permits itself.
#[derive(Clone, Debug, Default)]
pub struct Closing {
  /// The item the close writes its record on, where one is named.
  pub item: Option<i64>,
  /// Where that item's closes stand, as read before the close began.
  pub record: Vec<Close>,
  /// Whether the caller supervises the work, which binds its close to no review.
  pub hand: bool,
}

impl Closing {
  /// A close made by a hand no review binds, naming no item: it permits itself and writes no record.
  pub fn hand() -> Self {
    Self {
      item: None,
      record: vec![],
      hand: true,
    }
  }

  /// Why this close is refused before a checkout is read: a close naming no item leaves no record of what was
  /// examined, and only a hand close may be made that way.
  pub fn refusal(&self) -> Option<String> {
    (!self.hand && self.item.is_none()).then(|| {
      "job close names no item, so nothing it merged would stand examined: the close is refused. Name the item it \
       closes with --item, or close by hand as a caller the settings mark as supervising."
        .to_owned()
    })
  }

  /// Why the close of `repository` standing at `head` is refused, where the record permits another commit or
  /// permits nothing.
  pub fn refused_at(&self, repository: &str, head: &str) -> Option<String> {
    permission_refusal(self.item, &self.record, repository, head, self.hand)
  }
}
