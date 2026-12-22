//! `bmo-job job close` from a shell (docs/cli.md, docs/deploy.md): what the job changed checked, its commits
//! pushed onto the remote's main, and the item left waiting for its repository's batch deployment. The close runs
//! no suite and waits for no deployment. Where the close stands is written on the item it was told, as its record
//! of closes: one entry per repository the work was closed in, each naming the commit its close left there, the
//! entries standing in the order the change goes live.

use std::collections::BTreeMap;
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bmo_job_client::{ClientFailure, Close, CloseMove, ClosePhase, ClosesMove, Item, JobClient};
use serde::Deserialize;

use crate::again::{Halt, until_answered};
use crate::close_line::{HeldLines, NEXT_VARIABLE, hold_lines};
use crate::close_watch::{RealTime, Running, StepEnd, StepTime, output_within, run_step_kept, spoken};
use crate::same_repository;

/// How long the check may write nothing and touch nothing before it is hung, in a checkout whose declaration
/// sets no testbed silence: the testbed's own ten-minute default and the margin above it.
pub const SILENCE: Duration = Duration::from_secs(15 * 60);
/// How far the close's silence stands above the testbed's own bound on a silent unit, so the testbed ends a hung
/// unit first and names it.
pub const SILENCE_MARGIN: Duration = Duration::from_secs(5 * 60);
/// How long a process sent a TERM is given before a KILL.
pub const GRACE: Duration = Duration::from_secs(10);
/// How often the running check is looked at.
pub const LOOK: Duration = Duration::from_millis(100);
/// How often a running close says where it stands.
pub const STANDING_EVERY: Duration = Duration::from_secs(60);
/// How long a local `git` call may run before it is ended and read as failed.
pub const COMMAND_WITHIN: Duration = Duration::from_secs(60);
/// How long a `git` call that reaches the remote, the fetch and the push, may run before it is ended and read as
/// failed.
pub const REMOTE_WITHIN: Duration = Duration::from_secs(5 * 60);
/// How long one request writing an item's labels is waited for before it is taken as no answer.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(10);
/// How long the labels are written again while the service gives no answer, before the close goes on.
pub const STANDING_WITHIN: Duration = Duration::from_secs(2 * 60);

/// What the close's preparation runs: bmo-testbed's quick checks over the whole branch, every path between the
/// base and the working tree rather than the changed ones alone. The base is handed it as the check's is.
const SWEEP_WORDS: [&str; 3] = ["check", "quick", "--all"];
/// What the close names its preparation step.
const SWEEP: &str = "the pre-close sweep";
/// The one line a close says where this machine's testbed cannot make the preparation, and the close goes on to
/// the check it has always run.
pub const SWEEP_UNAVAILABLE: &str =
  "job-close: the pre-close sweep is unavailable on this machine's testbed; the close goes on to its check";
/// The words a run says where it was given a flag it does not take, each a parser's own.
const UNKNOWN_WORDS: [&str; 5] = [
  "unexpected argument",
  "unknown option",
  "unrecognized",
  "no such option",
  "invalid option",
];
/// The flag whose unknownness says this machine's testbed knows no preparation.
const SWEEP_FLAG: &str = "--all";
/// How a check names a log of its own, and how a failing one names the copy it kept apart.
const LOG_MARKS: [&str; 2] = ["failing log kept: ", "log: "];
/// The folder of the data root a check's own logs stand under.
const LOG_FOLDER: &str = "testbed";

/// The clocks a close keeps to (docs/cli.md, 「`bmo-job job close`」), each the constant of its name where a
/// close runs for a job, and the time they are read on, the machine's own there.
#[derive(Clone, Debug)]
pub struct Clocks {
  pub silence: Duration,
  pub grace: Duration,
  pub look: Duration,
  pub standing_every: Duration,
  pub time: Arc<dyn StepTime>,
}

impl Default for Clocks {
  fn default() -> Self {
    Self {
      silence: SILENCE,
      grace: GRACE,
      look: LOOK,
      standing_every: STANDING_EVERY,
      time: Arc::new(RealTime),
    }
  }
}

impl Clocks {
  /// The clocks a close keeps to in the checkout at `root`: the defaults, its silence read from the checkout's
  /// declaration (`silence_for`).
  pub fn for_checkout(root: &Path) -> Self {
    Self {
      silence: silence_for(root),
      ..Self::default()
    }
  }

  /// The clocks a close of several checkouts keeps to: the defaults, its silence the largest any of them gives
  /// (`silence_for`).
  pub fn for_checkouts(roots: &[PathBuf]) -> Self {
    Self {
      silence: roots.iter().map(|root| silence_for(root)).max().unwrap_or(SILENCE),
      ..Self::default()
    }
  }
}

/// The close's silence in the checkout at `root`: the margin above the testbed silence its `testbed.toml` declares
/// (`[test] silence_seconds`), else `SILENCE` where it declares none or its declaration does not read.
pub fn silence_for(root: &Path) -> Duration {
  declaration(root)
    .and_then(|declaration| declaration.test?.silence_seconds)
    .map_or(SILENCE, |seconds| Duration::from_secs(seconds).saturating_add(SILENCE_MARGIN))
}

/// What a close runs its check with: the testbed's command, the clocks it keeps to, the step it is running for a
/// stop to end, and where its lines saying where it stands go.
pub struct Steps<'a> {
  pub testbed: &'a Path,
  pub clocks: Clocks,
  pub running: Running,
  pub say: &'a dyn Fn(&str),
}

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

/// The commit the review permitted `repository` to merge: the commit its entry carries, which is the one the
/// examination passed and, once the close merged it after a clean rebase, the one that stands on main.
pub fn permitted<'a>(record: &'a [Close], repository: &str) -> Option<&'a str> {
  entry_of(record, repository).and_then(|entry| entry.commit.as_deref())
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
fn refused_before(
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

/// Whether two commits carry the same changes over the main they land on, by the id git gives a patch's content:
/// a branch rebased onto a main that moved on reads as the same work, and a commit written after the examination
/// does not. Where git cannot be read, or either commit carries no changes of its own, they are not the same.
fn same_changes(root: &Path, main: &str, permitted: &str, head: &str) -> bool {
  let (one, other) = (changes_over(root, main, permitted), changes_over(root, main, head));

  one.is_some() && one == other
}

/// The changes `commit` carries over the main it will land on, by their patch id.
fn changes_over(root: &Path, main: &str, commit: &str) -> Option<String> {
  patch_id(&git(root, &["diff", &format!("{main}...{commit}")]).ok()?)
}

/// The id git gives the changes of a patch, read as they are written: its line numbers are left out of the
/// reading, so work rebased onto a main that moved on keeps its id, while its white space is kept in it, so work
/// that differs from the examined patch only in how it is indented is other work, not the same change.
fn patch_id(patch: &str) -> Option<String> {
  let mut child = Command::new("git")
    .args(["patch-id", "--verbatim"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .ok()?;
  let held = child.stdin.as_mut()?;

  held.write_all(patch.as_bytes()).ok()?;
  drop(child.stdin.take()?);

  String::from_utf8(child.wait_with_output().ok()?.stdout)
    .ok()?
    .split_whitespace()
    .next()
    .map(str::to_owned)
}

/// The repository a close in the checkout at `root` writes its labels for: the name its testbed declaration
/// gives, else the last part of the address of the remote its main is fetched from, without `.git`, else the
/// checkout's directory name.
pub fn repository_of(root: &Path) -> String {
  declaration(root)
    .and_then(|declaration| declaration.name)
    .filter(|name| !name.trim().is_empty())
    .or_else(|| {
      let address = git(root, &["remote", "get-url", &followed_remote(root)]).ok()?;
      let last = Path::new(address.trim_end_matches('/')).file_name()?.to_string_lossy().into_owned();
      let name = last.strip_suffix(".git").unwrap_or(&last);

      (!name.is_empty()).then(|| name.to_owned())
    })
    .unwrap_or_else(|| {
      root
        .file_name()
        .map_or_else(|| "checkout".to_owned(), |name| name.to_string_lossy().into_owned())
    })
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

/// Where the close of `repository` stands written on its item, as one move of its record; nothing is written
/// where the record already says it.
pub async fn write_standing(
  client: &JobClient,
  item: i64,
  repository: &str,
  standing: &Standing,
) -> Result<(), ClientFailure> {
  write_standings(client, item, &[(repository.to_owned(), standing.clone())]).await
}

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

/// Where the close stands written on its item, written again while the service gives no answer, since a
/// restart is no answer (docs/cli.md, 「`bmo-job job close`」), until it lands, `within` has passed or `stop`
/// ends. A request unanswered for `ANSWER_WITHIN` is no answer. A refusal, the clock and a stop come back as the
/// one line the close says before it goes on.
pub async fn keep_standing(
  client: &JobClient,
  item: i64,
  repository: &str,
  standing: &Standing,
  within: Duration,
  stop: impl Future<Output = ()>,
) -> Result<(), String> {
  keep_standings(client, item, &[(repository.to_owned(), standing.clone())], within, stop).await
}

/// Where the closes of several repositories stand written on their item at once, kept as `keep_standing` keeps
/// one.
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

/// What a close is asked: why the commit goes live, and a reason for skipping the suite, which the close reads
/// for its language alone since it runs no suite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobCloseArgs {
  pub then_reason: String,
  pub skip_suite: Option<String>,
}

/// What one checkout of a close of several already passed: how many checkouts that check saw, and each of them
/// by its repository's name and the two commits its own check was read between, as this machine's record has
/// them (bmo-testbed's `docs/checks.md`, 「The change check over several checkouts」).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassedCheck {
  pub saw: usize,
  pub seen: Vec<(String, String, String)>,
}

impl PassedCheck {
  /// Whether this pass stands for the check a close of several would now make of a checkout of `repository`:
  /// it read that checkout since this base at this `HEAD`, and it read every base library the close holds a
  /// checkout of at the commits that library stands on now. A library the pass names nowhere was checked
  /// beside no part of this change, so the pass says nothing of what it held.
  pub fn covers(
    &self,
    repository: &str,
    head: &str,
    base: &str,
    libraries: &[(String, String, String)],
  ) -> bool {
    let stands = |named: &(String, String, String)| {
      self
        .seen
        .iter()
        .any(|(seen, head, base)| seen == &named.0 && head == &named.1 && base == &named.2)
    };

    stands(&(repository.to_owned(), head.to_owned(), base.to_owned())) && libraries.iter().all(stands)
  }
}

/// A commit of the job's own: its short key and subject for a refusal and for what the close says it merged, and
/// its whole message for the language the repository keeps.
struct OwnCommit {
  short: String,
  subject: String,
  text: String,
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

/// Closes a job's change: prepares it with the quick checks over the whole branch, checks what the job changed,
/// pushes its commits onto the remote's main, and leaves the commit waiting there for its repository's batch
/// deployment. A close with commits to push holds its repository's close line from before its rebase to the end of
/// its push. The preparation and the check run as `steps` says, watched. `closing` says where the item's record
/// stands and whose hand closes, and a head the record does not permit is refused before anything is read. `tell`
/// is handed where the close stands as it moves: testing once the check starts, waiting for the batch once the
/// commit stands on main in a repository that deploys, and off where it ends any other way. What comes back is
/// what the close says of itself: the commits it merged and the check that passed.
pub fn close(
  root: &Path,
  data_root: &Path,
  args: &JobCloseArgs,
  steps: &Steps,
  closing: &Closing,
  tell: &dyn Fn(Standing),
) -> Result<Vec<String>, String> {
  if let Some(refusal) = reasons_refusal(args).or_else(|| closing.refusal()) {
    return Err(refusal);
  }

  let repository = repository_of(root);
  // Whether the close wrote its standing on the item at all: one refused before it began takes back the
  // permission it was never given leave to spend.
  let started = std::cell::Cell::new(false);
  let watched = |standing| {
    started.set(true);
    tell(standing);
  };
  let closed = merged(root, data_root, args, steps, &repository, closing, &watched);

  match &closed {
    Ok(Closed::Waiting(_, commit)) => tell(Standing::WaitingBatch(commit.clone())),
    // A close that ended with nothing waiting spends the permission: the commit is live or deploys nothing.
    Ok(Closed::Ended(_)) => tell(Standing::Off),
    // A close refused before it began wrote nothing on the item and takes back nothing it was permitted.
    Err(_) if started.get() => tell(Standing::GivenUp),
    Err(_) => {}
  }

  closed.map(|closed| match closed {
    Closed::Waiting(lines, _) | Closed::Ended(lines) => lines,
  })
}

// How a close ended where it was not refused: its commit on main waiting for the batch deployment, or ended
// with nothing to wait for, the commit already deployed or its repository deploying nothing.
enum Closed {
  Waiting(Vec<String>, String),
  Ended(Vec<String>),
}

// The remote's main a close lands on: the remote the checkout's branch follows, else `origin`, and its `main`,
// else its `master`, with the commit it stands at once fetched.
struct Main {
  remote: String,
  branch: String,
  tip: String,
}

impl Main {
  fn name(&self) -> String {
    format!("{}/{}", self.remote, self.branch)
  }

  // The command that rebases a branch onto main by hand.
  fn bring_up(&self) -> String {
    format!("git pull --rebase {} {}", self.remote, self.branch)
  }
}

const ALREADY_DEPLOYED: &str = "this commit is already what is deployed";

// A checkout as a close reads it before any check: what it leaves out, or what its check and its push need.
enum Reading {
  // The record already names its `HEAD` as live.
  Deployed,
  // Its `HEAD` stands on main and the item names it as waiting there: an earlier close checked and pushed it.
  ClosedBefore { main: Main, head: String },
  // It owes a check, and a push where main lacks its `HEAD`.
  Owes(Prepared),
}

// A checkout that owes a check: its `HEAD`, the main it lands on, whether that main lacks `HEAD`, the base its
// check reads the change since, its own commits past that base, and the lines saying which range was used and
// how it was rebased. Where it has commits to push, its main and its base are read again inside its close line.
struct Prepared {
  root: PathBuf,
  head: String,
  main: Main,
  to_push: bool,
  base: String,
  own: Vec<OwnCommit>,
  notes: Vec<String>,
  // Whether its declaration names a deploy tree, so a batch deployment puts its commit live.
  deploys: bool,
  // The check this machine's record says the checkout already passed, where a close of several is to leave it
  // out of its check and its preparation.
  skipped: Option<PassedCheck>,
}

// The checkout read as far as its close line: its record, its remote fetched, its range and the language of its
// messages. `waiting` is the commit the item names as waiting on main for its repository, which
// leaves a `HEAD` already on main out. Where the record permits no such head, the checkout is refused here, before
// it is rebased, prepared or checked: a head holding commits the examination never saw is new work, and a clean
// rebase onto a main that has moved on is the one change of the head the permission survives, which is why the
// comparison is made against what needs pushing rather than against the head alone.
fn read_checkout(
  root: &Path,
  data_root: &Path,
  waiting: Option<&str>,
  repository: &str,
  closing: &Closing,
) -> Result<Reading, String> {
  let head =
    git(root, &["rev-parse", "HEAD"]).map_err(|why| format!("the checkout is on no commit: {why}"))?;
  let deploys = names_deploy_tree(root)?;
  let deployed = deployed_commit_of(root, data_root)?;

  // A commit its deployment already records as live runs nothing and ends clean.
  if deployed.as_deref() == Some(head.as_str()) {
    return Ok(Reading::Deployed);
  }

  let main = fetched_main(root)?;
  let to_push = !is_ancestor(root, &head, &main.tip);

  if to_push && let Some(refusal) = refused_before(closing, root, &main.tip, repository, &head) {
    return Err(refusal);
  }

  if !to_push && waiting == Some(head.as_str()) {
    return Ok(Reading::ClosedBefore { main, head });
  }

  let mut notes = Vec::new();
  let base = if to_push {
    main.tip.clone()
  } else {
    range_on_main(root, deployed.as_deref(), &head, &mut notes)?
  };

  let own = own_commits(root, &base)?;

  if let Some(refusal) = message_refusal(&own, &main.name()) {
    return Err(refusal);
  }

  Ok(Reading::Owes(Prepared {
    root: root.to_owned(),
    head,
    main,
    to_push,
    base,
    own,
    notes,
    deploys,
    skipped: None,
  }))
}

impl Prepared {
  // Inside its close line: the remote fetched again and, where its main no longer stands under `HEAD`, the job's
  // commits rebased onto it, said in one line. A checkout with uncommitted changes to tracked files is not rebased,
  // and a rebase that stops on a conflict is aborted, leaving the checkout as it was; both are refused.
  fn rebase_in_line(&mut self) -> Result<(), String> {
    let main = fetched_main(&self.root)?;

    if !is_ancestor(&self.root, &main.tip, &self.head) {
      let changed = git(&self.root, &["diff", "--name-only", "HEAD"])?;

      if !changed.is_empty() {
        let paths: Vec<&str> = changed.lines().collect();

        return Err(format!(
          "{} has moved on, and the checkout holds uncommitted changes to {}, so it is not rebased; commit them or put them aside and close again",
          main.name(),
          paths.join(", ")
        ));
      }

      if let Err(why) = git(&self.root, &["rebase", "--quiet", &main.tip]) {
        let conflicted = git(&self.root, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
        let _ = git(&self.root, &["rebase", "--abort"]);
        let paths = conflicted.lines().collect::<Vec<_>>().join(", ");

        return Err(format!(
          "the rebase onto {} stopped on a conflict in {} and was aborted, the checkout left as it was ({why}); rebase by hand with {}, resolve it and close again",
          main.name(),
          if paths.is_empty() { "an unnamed path".to_owned() } else { paths },
          main.bring_up()
        ));
      }

      let moved_from = std::mem::replace(&mut self.head, git(&self.root, &["rev-parse", "HEAD"])?);

      self.notes.push(format!(
        "rebased: HEAD moved from {} onto {}, and stands on {}",
        short_of(&moved_from),
        main.name(),
        short_of(&self.head)
      ));
    }

    self.to_push = !is_ancestor(&self.root, &self.head, &main.tip);
    if self.to_push {
      self.base = main.tip.clone();
      self.own = own_commits(&self.root, &self.base)?;
    }
    self.main = main;
    self.deploys = names_deploy_tree(&self.root)?;
    Ok(())
  }
}

// A checked commit landed: pushed where main lacks it, with the lines the close says of it and where it then
// stands, waiting for the batch, or off where its repository has no deploy tree and the merge is the end.
fn land(prepared: &Prepared) -> Result<(Vec<String>, Standing), String> {
  let short = short_of(&prepared.head);
  let main = prepared.main.name();
  let mut lines = Vec::new();

  if prepared.to_push {
    push(&prepared.root, &prepared.main)?;
    lines.push(format!("merged: {} onto {main}", merged_list(&prepared.own)));
  } else {
    lines.push(format!("merged: {short} already stands on {main}"));
  }

  match &prepared.skipped {
    Some(pass) => lines.push(format!(
      "check skipped: the change check passed at {} since {} over {} checkout(s), and nothing it read has moved since",
      short_of(&prepared.head),
      short_of(&prepared.base),
      pass.saw
    )),
    None => lines.push(format!(
      "checked: the static check passed over what changed since {}",
      short_of(&prepared.base)
    )),
  }

  // No batch deployment ever puts a repository with no deploy tree live, so its commit on main is the end.
  if !prepared.deploys {
    lines.push(format!("on main: {short} stands on {main}, and this repository deploys nothing"));
    return Ok((lines, Standing::Off));
  }

  lines.push(format!("waiting for the batch deployment: {short} stands on {main}"));
  Ok((lines, Standing::WaitingBatch(prepared.head.clone())))
}

// The lines every close opens with: why it goes live, and that a skip reason changes nothing.
fn opening(args: &JobCloseArgs) -> Vec<String> {
  let mut lines = vec![format!("job-close: {}", args.then_reason.trim())];

  if args.skip_suite.is_some() {
    lines.push("the suite is the deployment's: --skip-suite changes nothing".to_owned());
  }

  lines
}

fn merged(
  root: &Path,
  data_root: &Path,
  args: &JobCloseArgs,
  steps: &Steps,
  repository: &str,
  closing: &Closing,
  tell: &dyn Fn(Standing),
) -> Result<Closed, String> {
  let mut lines = opening(args);
  let mut prepared = match read_checkout(root, data_root, None, repository, closing)? {
    Reading::Owes(prepared) => prepared,
    Reading::Deployed | Reading::ClosedBefore { .. } => {
      lines.push(ALREADY_DEPLOYED.to_owned());
      return Ok(Closed::Ended(lines));
    }
  };

  // Held from before the rebase to the end of the push, and let go however the close ends.
  let held = in_lines(steps, root, &[&prepared])?;

  if held.is_some() {
    prepared.rebase_in_line()?;
  }

  lines.extend(prepared.notes.iter().cloned());

  let found = checkout_state(root);

  tell(Standing::Testing);
  sweep(root, data_root, &prepared.base, SWEEP, steps, held.is_some())?;
  check(root, data_root, steps, &prepared.base, found.as_deref(), held.is_some())?;

  let (landed, standing) = land(&prepared)?;

  drop(held);
  lines.extend(landed);
  Ok(match standing {
    Standing::WaitingBatch(commit) => Closed::Waiting(lines, commit),
    _ => Closed::Ended(lines),
  })
}

/// The checkouts a close of several is named, each at its top level as git names it, a path read from `from`;
/// refused where a path names no checkout or two name one.
pub fn checkout_roots(from: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
  let mut roots: Vec<PathBuf> = Vec::with_capacity(paths.len());

  for path in paths {
    let root = git(&from.join(path), &["rev-parse", "--show-toplevel"])
      .map(PathBuf::from)
      .map_err(|_| format!("--checkout {} names no checkout", path.display()))?;

    if roots.contains(&root) {
      return Err(format!(
        "--checkout {} names a checkout another --checkout already names",
        path.display()
      ));
    }

    roots.push(root);
  }

  Ok(roots)
}

/// What a close of several checkouts closes: the directory it runs in, the checkouts at their top levels in the
/// order given, and, by repository, the commit the item already names as waiting on main.
pub struct Checkouts<'a> {
  pub from: &'a Path,
  pub roots: &'a [PathBuf],
  pub waiting: &'a BTreeMap<String, String>,
}

/// Closes every checkout a job changed in one close (docs/cli.md, 「Several checkouts in one close」): each read
/// first and every refusal said at once, what the item waits on in a repository none of these checkouts is of said
/// as left unclosed, the close lines of those with commits to push held together, each of them rebased inside the
/// lines, each prepared by the quick checks over its whole branch, one check over those that owe one, then each
/// pushed in the order their base libraries ask. `tell` is handed each repository's standing as it moves, several
/// at once where they move together. What comes back is what the close says of every checkout, each line opening
/// with its repository.
pub fn close_checkouts(
  checkouts: &Checkouts,
  data_root: &Path,
  args: &JobCloseArgs,
  steps: &Steps,
  closing: &Closing,
  tell: &dyn Fn(&[Stands]),
) -> Result<Vec<String>, String> {
  if let Some(refusal) = reasons_refusal(args).or_else(|| closing.refusal()) {
    return Err(refusal);
  }

  let mut said: Vec<(String, Vec<String>)> = Vec::with_capacity(checkouts.roots.len());
  let mut owes: Vec<(String, Prepared)> = Vec::new();
  let mut covered: Vec<String> = Vec::with_capacity(checkouts.roots.len());
  let mut refusals = Vec::new();

  for root in checkouts.roots {
    let repository = repository_of(root);

    covered.push(repository.clone());

    if said.iter().any(|(named, _)| same_repository(named, &repository)) {
      refusals.push(format!("{repository}: two checkouts are of this repository; name one of them"));
      continue;
    }

    let waiting = checkouts
      .waiting
      .iter()
      .find(|(named, _)| same_repository(named, &repository))
      .map(|(_, commit)| commit.as_str());

    match read_checkout(root, data_root, waiting, &repository, closing) {
      Ok(Reading::Deployed) => said.push((repository, vec![ALREADY_DEPLOYED.to_owned()])),
      Ok(Reading::ClosedBefore { main, head }) => {
        said.push((repository, vec![format!("already waits on {}: {}", main.name(), short_of(&head))]));
      }
      Ok(Reading::Owes(prepared)) => {
        said.push((repository.clone(), prepared.notes.clone()));
        owes.push((repository, prepared));
      }
      Err(why) => {
        said.push((repository.clone(), Vec::new()));
        refusals.push(format!("{repository}: {why}"));
      }
    }
  }

  let order = push_order(&owes).unwrap_or_else(|ring| {
    refusals.push(ring);
    Vec::new()
  });

  if !refusals.is_empty() {
    return Err(refusals.join("\n"));
  }

  // What the item already waits on in a repository this close names no checkout of: said as what is left
  // unclosed, and the close goes on with the checkouts it was given.
  if let Some(left) = left_unclosed(checkouts.waiting, &covered) {
    (steps.say)(&left);
  }

  let pushing: Vec<&Prepared> = order.iter().map(|&index| &owes[index].1).collect();
  // Every line held before any is used, from before the first rebase to the end of the last push.
  let held = in_lines(steps, checkouts.from, &pushing)?;

  for &index in &order {
    let (repository, prepared) = &mut owes[index];

    if prepared.to_push {
      prepared.rebase_in_line().map_err(|why| format!("{repository}: {why}"))?;

      if let Some((_, lines_of)) = said.iter_mut().find(|(named, _)| named == repository) {
        *lines_of = prepared.notes.clone();
      }
    }
  }

  if !owes.is_empty() {
    tell(&standing_all(&owes, &order, &Standing::Testing));

    // A checkout the record says the combined check already passed, over commits it still stands on with
    // nothing of its own moved, owes neither the check nor its preparation: it is pushed as it stands.
    let libraries: Vec<Vec<String>> =
      owes.iter().map(|(_, prepared)| base_libraries(&prepared.root)).collect();
    let read_with = |at: usize| -> Vec<(String, String, String)> {
      (0..owes.len())
        .filter(|&other| other != at && libraries[at].contains(&owes[other].0))
        .map(|other| (owes[other].0.clone(), owes[other].1.head.clone(), owes[other].1.base.clone()))
        .collect()
    };
    let passed: Vec<Option<PassedCheck>> = owes
      .iter()
      .enumerate()
      .map(|(at, (repository, prepared))| {
        let found = passed_check(steps.testbed, &prepared.root, &prepared.head)?;

        // A checkout holding anything of its own that git would report owes the check: the pass read a
        // different tree.
        match found.covers(repository, &prepared.head, &prepared.base, &read_with(at))
          && tree_clean(&prepared.root)
        {
          true => Some(found),
          false => None,
        }
      })
      .collect();

    for (prepared, passed) in owes.iter_mut().zip(passed) {
      prepared.1.skipped = passed;
    }

    // Each checkout's preparation, over its whole branch, before the one check over them all.
    for &index in &order {
      let (repository, prepared) = &owes[index];

      if prepared.skipped.is_some() {
        continue;
      }

      let what = if owes.len() == 1 { SWEEP.to_owned() } else { format!("{SWEEP} of {repository}") };

      sweep(&prepared.root, data_root, &prepared.base, &what, steps, held.is_some())
        .map_err(|why| format!("{repository}: {why}"))?;
    }

    let checking: Vec<(&str, &Prepared)> = owes
      .iter()
      .filter(|(_, prepared)| prepared.skipped.is_none())
      .map(|(repository, prepared)| (repository.as_str(), prepared))
      .collect();

    if !checking.is_empty()
      && let Err(why) = check_set(checkouts.from, data_root, steps, &checking, held.is_some())
    {
      tell(&standing_all(&owes, &order, &Standing::GivenUp));
      return Err(why);
    }
  }

  let mut pushed: Vec<&str> = Vec::new();

  // Where each repository of the change stands, kept whole in the order the change goes live. Every standing the
  // close writes names them all: the record takes its order from the last call that named the repositories it
  // wrote, so a landing that named its repository alone would leave the ones already pushed behind it out of
  // their place (docs/api.md, 「Where its closes stand」).
  let mut stands = standing_all(&owes, &order, &Standing::Testing);

  for (at, &index) in order.iter().enumerate() {
    let (repository, prepared) = &owes[index];

    match land(prepared) {
      Ok((lines, standing)) => {
        set_standing(&mut stands, repository, standing);
        tell(&stands);
        if let Some((_, lines_of)) = said.iter_mut().find(|(named, _)| named == repository) {
          lines_of.extend(lines);
        }
        pushed.push(repository);
      }
      Err(why) => {
        for &left in &order[at..] {
          set_standing(&mut stands, &owes[left].0, Standing::GivenUp);
        }

        let stay = if pushed.is_empty() {
          String::new()
        } else {
          format!("{} stay on their main with their pairs; ", pushed.join(", "))
        };

        tell(&stands);
        return Err(format!(
          "{repository}: {why}; {stay}run the close again with the same --checkout list, and only what is not yet on main is checked and pushed"
        ));
      }
    }
  }

  drop(held);

  let mut lines = opening(args);

  for (repository, lines_of) in said {
    lines.extend(lines_of.into_iter().map(|line| format!("{repository}: {line}")));
  }

  Ok(lines)
}

// The close lines of every checkout of `owes` with commits to push, held through the testbed run in `from`; none
// where none has commits to push.
fn in_lines(steps: &Steps, from: &Path, owes: &[&Prepared]) -> Result<Option<HeldLines>, String> {
  let roots: Vec<&PathBuf> =
    owes.iter().filter(|prepared| prepared.to_push).map(|prepared| &prepared.root).collect();

  if roots.is_empty() {
    return Ok(None);
  }

  hold_lines(steps.testbed, from, &roots, steps.say).map(Some)
}

// Every repository of `owes` standing as `standing`, in `order`: the order the change goes live, which is the
// order the item's record is left in (docs/api.md, 「Where its closes stand」).
fn standing_all(owes: &[(String, Prepared)], order: &[usize], standing: &Standing) -> Vec<Stands> {
  order.iter().map(|&at| (owes[at].0.clone(), standing.clone())).collect()
}

// `stands` with `repository` standing as `standing`, in the place it already holds: the set the close writes keeps
// its order, and a repository the set does not name yet joins it at the end.
fn set_standing(stands: &mut Vec<Stands>, repository: &str, standing: Standing) {
  match stands.iter().position(|(named, _)| same_repository(named, repository)) {
    Some(at) => stands[at].1 = standing,
    None => stands.push((repository.to_owned(), standing)),
  }
}

// The line a close of several says where the item waits on a commit in a repository none of its checkouts is of:
// what this close leaves unclosed, each with the commit that waits. None where every repository the item waits on
// is one the close covers.
fn left_unclosed(waiting: &BTreeMap<String, String>, covered: &[String]) -> Option<String> {
  let left: Vec<String> = waiting
    .iter()
    .filter(|(repository, _)| !covered.iter().any(|named| same_repository(named, repository)))
    .map(|(repository, commit)| format!("{repository} (waiting on main at {})", short_of(commit)))
    .collect();

  (!left.is_empty()).then(|| {
    format!(
      "job-close: warning — the item's change is closed only in part; left unclosed: {}",
      left.join(", ")
    )
  })
}

// The order the checkouts that owe a check are pushed in, as indexes into `owes`: a checkout whose repository
// another's declaration lists among its base libraries before that one, the rest in the order given. Declarations
// naming one another in a ring are refused.
fn push_order(owes: &[(String, Prepared)]) -> Result<Vec<usize>, String> {
  let libraries: Vec<Vec<String>> =
    owes.iter().map(|(_, prepared)| base_libraries(&prepared.root)).collect();
  let ready = |at: usize, placed: &[usize]| {
    owes
      .iter()
      .enumerate()
      .filter(|(other, (repository, _))| *other != at && libraries[at].contains(repository))
      .all(|(other, _)| placed.contains(&other))
  };
  let mut order: Vec<usize> = Vec::with_capacity(owes.len());

  while order.len() < owes.len() {
    match (0..owes.len()).find(|at| !order.contains(at) && ready(*at, &order)) {
      Some(next) => order.push(next),
      None => {
        let ring: Vec<&str> =
          (0..owes.len()).filter(|at| !order.contains(at)).map(|at| owes[at].0.as_str()).collect();

        return Err(format!(
          "{} list one another in [check] base_libraries, so no one of them can be pushed first; mend their testbed.toml and close again",
          ring.join(", ")
        ));
      }
    }
  }

  Ok(order)
}

// What this machine's record says of a checkout's earlier change check over several checkouts: bmo-testbed's
// `passed --check` run in the checkout for the commit it stands on, its answer read back. None where it ends
// other than on a pass or a plain absence, cannot be started, or answers words that do not read: a close that
// cannot tell makes the check.
fn passed_check(testbed: &Path, root: &Path, head: &str) -> Option<PassedCheck> {
  let answer = output_within(
    Command::new(testbed)
      .args(["passed", "--check", "--commit", head, "--json"])
      .current_dir(root),
    COMMAND_WITHIN,
  )
  .ok()
  .filter(|done| done.status.success())?;
  let said: PassedRun = serde_json::from_slice(&answer.stdout).ok()?;

  Some(PassedCheck {
    saw: said.set.len(),
    seen: said.set.into_iter().map(|one| (one.repository, one.head, one.since)).collect(),
  })
}

// Whether the checkout holds nothing git would report: no change to a tracked file and no file it would
// track, so the tree the pass read is the tree that stands.
fn tree_clean(root: &Path) -> bool {
  git(root, &["status", "--porcelain=v1", "--untracked-files=all"]).is_ok_and(|said| said.is_empty())
}

// The repositories the checkout's declaration lists in `[check] base_libraries`; none where it lists none or
// does not read.
fn base_libraries(root: &Path) -> Vec<String> {
  declaration(root)
    .and_then(|declaration| declaration.check)
    .map(|check| check.base_libraries)
    .unwrap_or_default()
}

/// The line bmo-testbed's check over several checkouts opens each failed repository's line with.
pub const FAILED_REPOSITORY_LINE: &str = "check FAILED: ";

// The testbed's check over several checkouts, each since its own base, run in the directory the close runs in and
// watched. One that does not pass says the repositories and steps the check named as failed, else its last line;
// one the close ended for falling silent says how each checkout stands against how the close found it. What it
// names of its logs is read as a path openable on this machine (`with_logs`).
fn check_set(
  from: &Path,
  data_root: &Path,
  steps: &Steps,
  owes: &[(&str, &Prepared)],
  next: bool,
) -> Result<(), String> {
  let found: Vec<Option<String>> =
    owes.iter().map(|(_, prepared)| checkout_state(&prepared.root)).collect();
  let mut command = Command::new(steps.testbed);

  command.arg("check").current_dir(from);
  stand_next(&mut command, next);
  for (_, prepared) in owes {
    command.arg("--checkout").arg(format!("{}@{}", prepared.root.display(), prepared.base));
  }

  let (ran, kept) = run_step_kept(command, "the combined check", &steps.clocks, &steps.running, steps.say);

  ran.map_err(|end| {
    with_logs(
      match end {
        StepEnd::Failed(why) => failed_steps(why, &kept),
        StepEnd::Hung(why) => {
          let stands: Vec<String> = owes
            .iter()
            .zip(&found)
            .map(|((repository, prepared), found)| {
              format!("{repository}: {}", checkout_against(&prepared.root, found.as_deref()))
            })
            .collect();

          format!("{why}; {}", stands.join("; "))
        }
      },
      &kept,
      data_root,
      from,
    )
  })
}

// The range of a job whose commits already stand on main: past the commit the deployment records as live, where
// this repository holds it under HEAD, else past the job's own base, said in one line.
fn range_on_main(
  root: &Path,
  deployed: Option<&str>,
  head: &str,
  lines: &mut Vec<String>,
) -> Result<String, String> {
  match deployed {
    Some(commit) if is_ancestor(root, commit, head) => Ok(commit.to_owned()),
    record => {
      let base = job_base(root).ok_or_else(|| no_range_refusal(root, record))?;
      let short = short_of(head);

      lines.push(match record {
        Some(commit) => format!(
          "the deployment record's {} is not in this repository or not an ancestor of HEAD; the range is {}..{}",
          short_of(commit),
          short_of(&base),
          short
        ),
        None => format!(
          "no deployment record names the live commit; the range is {}..{}",
          short_of(&base),
          short
        ),
      });

      Ok(base)
    }
  }
}

// The remote's main, fetched, so whether HEAD stands on it, or it under HEAD, is read against what the remote holds
// now: its `main`, else its `master`.
fn fetched_main(root: &Path) -> Result<Main, String> {
  let remote = followed_remote(root);
  let mut failed = Vec::new();

  for branch in ["main", "master"] {
    match remote_git(root, &["fetch", "--quiet", &remote, &format!("refs/heads/{branch}")]) {
      Ok(_) => {
        let tip = git(root, &["rev-parse", "FETCH_HEAD"])
          .map_err(|why| format!("{remote}/{branch} was fetched but could not be read: {why}"))?;

        return Ok(Main {
          remote,
          branch: branch.to_owned(),
          tip,
        });
      }
      Err(why) => failed.push(why),
    }
  }

  Err(format!(
    "the main of the remote {remote} could not be fetched: {}",
    failed.first().map_or("", String::as_str)
  ))
}

// The remote the checkout's branch follows, else `origin`.
fn followed_remote(root: &Path) -> String {
  git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
    .ok()
    .and_then(|branch| git(root, &["config", "--get", &format!("branch.{branch}.remote")]).ok())
    .filter(|remote| !remote.is_empty() && remote != ".")
    .unwrap_or_else(|| "origin".to_owned())
}

// HEAD pushed onto the remote's main. A push the remote refuses, its main moved by a push that stood in no close
// line here, says to close again, which rebases onto that main inside the line.
fn push(root: &Path, main: &Main) -> Result<(), String> {
  remote_git(root, &["push", "--quiet", &main.remote, &format!("HEAD:refs/heads/{}", main.branch)])
    .map(drop)
    .map_err(|why| {
      format!(
        "the push onto {} was refused: {why}; close again, and the close rebases onto it inside its close line",
        main.name()
      )
    })
}

// The commits a close merged, each as its short commit and subject, oldest first.
fn merged_list(own: &[OwnCommit]) -> String {
  own
    .iter()
    .rev()
    .map(|commit| format!("{} {}", commit.short, commit.subject))
    .collect::<Vec<_>>()
    .join("; ")
}

/// The commit the checkout's own deployment last put live (docs/deploy.md, "A job closes"): the record under
/// the deploy root its declaration names (`testbed.toml`, `[deploy] root`), else the platform's own record
/// under the data root where the checkout declares no root. None where no `deployed.json` stands there; a record
/// that stands and cannot be read, or a declared root under a home that is not set, is refused.
pub fn deployed_commit_of(root: &Path, data_root: &Path) -> Result<Option<String>, String> {
  match declared_deploy_root(root)? {
    Some(deploy_root) => deployed_commit_under(&deploy_root),
    None => deployed_commit_under(data_root),
  }
}

/// The refusal of the job's own commits, those past `base`, where any message holds Hangul or names a co-author
/// or the tool that wrote it: each such commit named. None where every message is English and names neither.
pub fn commits_refusal(root: &Path, base: &str, main: &str) -> Result<Option<String>, String> {
  Ok(message_refusal(&own_commits(root, base)?, main))
}

// The first refusal the job's own commit messages earn: Hangul first, then an attribution line.
fn message_refusal(own: &[OwnCommit], main: &str) -> Option<String> {
  language_refusal(own, main).or_else(|| attribution_refusal(own, main))
}

fn attribution_refusal(own: &[OwnCommit], main: &str) -> Option<String> {
  let named: Vec<String> = own
    .iter()
    .filter(|commit| attribution(&commit.text))
    .map(|commit| format!("{} {}", commit.short, commit.subject))
    .collect();

  (!named.is_empty()).then(|| {
    format!(
      "these commits carry a Co-Authored-By or a Generated with line, and no commit names a co-author or the tool that wrote it: {}. Remove each such line (git commit --amend for the last, git rebase -i {main} for an earlier one) and close again",
      named.join("; ")
    )
  })
}

fn language_refusal(own: &[OwnCommit], main: &str) -> Option<String> {
  let named: Vec<String> = own
    .iter()
    .filter(|commit| hangul(&commit.text))
    .map(|commit| format!("{} {}", commit.short, commit.subject))
    .collect();

  (!named.is_empty()).then(|| {
    format!(
      "these commits hold Hangul, and what goes into git is English only: {}. Reword each in English (git commit --amend for the last, git rebase -i {main} for an earlier one) and close again",
      named.join("; ")
    )
  })
}

// The reasons a close is given: both English.
fn reasons_refusal(args: &JobCloseArgs) -> Option<String> {
  if args.then_reason.trim().is_empty() {
    return Some(
      "usage: bmo job close --then '<why this goes live, in English>' [--item <item>] [--skip-suite '<why, in English>']"
        .to_owned(),
    );
  }
  for (flag, reason) in
    [("then", Some(args.then_reason.as_str())), ("skip-suite", args.skip_suite.as_deref())]
  {
    if reason.is_some_and(hangul) {
      return Some(format!("--{flag} holds Hangul; what goes into git is English only"));
    }
  }

  None
}

// Whether the checkout has a deploy tree, which the testbed's deployment needs: its declaration names a
// `[deploy] root`. A checkout with no `testbed.toml` has none; one whose `testbed.toml` does not read is refused,
// since the testbed refuses it too and nobody can tell whether it deploys until it is mended.
fn names_deploy_tree(root: &Path) -> Result<bool, String> {
  let path = root.join("testbed.toml");
  let text = match std::fs::read_to_string(&path) {
    Ok(text) => text,
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(false),
    Err(why) => return Err(format!("{} cannot be read ({why}); mend it and close again", path.display())),
  };
  let declaration: Declaration = toml::from_str(&text).map_err(|why| {
    format!(
      "{} does not read as a declaration, so whether its repository deploys is unknown ({}); mend it and close again",
      path.display(),
      why.message()
    )
  })?;

  Ok(declaration.deploy.and_then(|deploy| deploy.root).is_some())
}

// The checkout's declaration, `testbed.toml` at its root; none where it stands absent or does not read.
fn declaration(root: &Path) -> Option<Declaration> {
  let text = std::fs::read_to_string(root.join("testbed.toml")).ok()?;

  toml::from_str(&text).ok()
}

// The deploy root the checkout's declaration names, a bare `~` or `~/` standing for the home and a relative
// path taken from the checkout; none where it declares none or its declaration does not read.
fn declared_deploy_root(root: &Path) -> Result<Option<PathBuf>, String> {
  let Some(named) = declaration(root).and_then(|declared| declared.deploy?.root) else {
    return Ok(None);
  };
  let expanded = if named == "~" {
    home()?
  } else if let Some(rest) = named.strip_prefix("~/") {
    home()?.join(rest)
  } else {
    PathBuf::from(&named)
  };

  Ok(Some(if expanded.is_absolute() { expanded } else { root.join(expanded) }))
}

// The commit recorded as live under a deploy root, read from its `deployed.json`; none where that file does not
// stand.
fn deployed_commit_under(deploy_root: &Path) -> Result<Option<String>, String> {
  let path = deploy_root.join("deployed.json");
  let text = match std::fs::read_to_string(&path) {
    Ok(text) => text,
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(why) => return Err(format!("the deployment record {} cannot be read: {why}", path.display())),
  };
  let record: Record = serde_json::from_str(&text)
    .map_err(|why| format!("the deployment record {} does not read: {why}", path.display()))?;

  Ok(Some(record.commit))
}

fn own_commits(root: &Path, base: &str) -> Result<Vec<OwnCommit>, String> {
  let list = git(root, &["rev-list", &format!("{base}..HEAD")])?;
  let mut commits = Vec::new();

  for hash in list.lines().filter(|line| !line.is_empty()) {
    let text = git(root, &["show", "-s", "--format=%B", hash])?;
    let subject = git(root, &["show", "-s", "--format=%s", hash])?;
    commits.push(OwnCommit {
      short: hash.chars().take(12).collect(),
      subject,
      text,
    });
  }

  Ok(commits)
}

// The remote branch the checkout's branch follows, where it follows one.
fn remote_branch(root: &Path) -> Option<String> {
  git(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
    .ok()
    .filter(|branch| !branch.is_empty() && branch != "@{upstream}")
}

fn is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> bool {
  output_within(
    Command::new("git")
      .arg("-C")
      .arg(root)
      .args(["merge-base", "--is-ancestor", ancestor, descendant]),
    COMMAND_WITHIN,
  )
  .is_ok_and(|output| output.status.success())
}

// The job's own base commit: the last commit HEAD shares with the branch the checkout was made from, so the
// range past it holds this job's commits alone.
fn job_base(root: &Path) -> Option<String> {
  let landing = landing_ref(root)?;
  let base = git(root, &["merge-base", "HEAD", &landing]).ok()?;

  (!base.is_empty()).then_some(base)
}

// The branch the checkout was made from: the one its git configuration writes down, else `main`, else
// `master`, else the remote branch it follows.
fn landing_ref(root: &Path) -> Option<String> {
  let current = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
    .ok()
    .filter(|branch| !branch.is_empty());
  let remote = remote_branch(root);

  if let Some(branch) = current.as_deref() {
    for key in ["bmo-main", "bmo-from"] {
      if let Ok(from) = git(root, &["config", "--get", &format!("branch.{branch}.{key}")])
        && !from.is_empty()
        && resolves(root, &from)
      {
        return Some(from);
      }
    }

    if branch != "main" && branch != "master" {
      for name in ["main", "master"].into_iter().chain(remote.as_deref()) {
        if resolves(root, name) {
          return Some(name.to_owned());
        }
      }
    }
  }

  if let Some(remote) = remote.filter(|remote| resolves(root, remote)) {
    return Some(remote);
  }

  ["main", "master"].into_iter().find(|name| resolves(root, name)).map(str::to_owned)
}

fn resolves(root: &Path, name: &str) -> bool {
  git(root, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]).is_ok()
}

// Why no range was established: the record's commit when it names one, and the repository the close runs in.
fn no_range_refusal(root: &Path, record: Option<&str>) -> String {
  let repository = root
    .file_name()
    .map_or_else(|| "this repository".to_owned(), |name| name.to_string_lossy().into_owned());

  match record {
    Some(commit) => format!(
      "no range can be established in {repository}: the deployment record names {}, which is not an ancestor of HEAD there, and no branch of it serves as the job's base",
      short_of(commit)
    ),
    None => format!(
      "no range can be established in {repository}: no deployment record names the live commit, and no branch of it serves as the job's base"
    ),
  }
}

fn short_of(commit: &str) -> String {
  commit.chars().take(12).collect()
}

// The testbed's check of what changed since `base`, run in the checkout and watched. A check the close ended for
// falling silent says, besides its last line and what was running, how the checkout stands against `found`. What
// it names of its logs is read as a path openable on this machine (`with_logs`).
fn check(
  root: &Path,
  data_root: &Path,
  steps: &Steps,
  base: &str,
  found: Option<&str>,
  next: bool,
) -> Result<(), String> {
  let mut command = Command::new(steps.testbed);
  command.args(["check", "--since", base]).current_dir(root);
  stand_next(&mut command, next);

  let (ran, kept) = run_step_kept(command, "the static check", &steps.clocks, &steps.running, steps.say);

  ran.map_err(|end| {
    with_logs(
      match end {
        StepEnd::Failed(why) => why,
        StepEnd::Hung(why) => format!("{why}; {}", checkout_against(root, found)),
      },
      &kept,
      data_root,
      root,
    )
  })
}

// The close's preparation, run in the checkout before anything of the close lands: bmo-testbed's quick checks
// over the whole branch since `base`, watched as its check is. Where this machine's testbed knows no such sweep,
// or cannot be run at all, the close says the one line and goes on to its check; a sweep that does not pass, or
// that the close ended for falling silent, refuses the close, and names the logs of what failed as paths a reader
// on this machine opens.
fn sweep(
  root: &Path,
  data_root: &Path,
  base: &str,
  what: &str,
  steps: &Steps,
  next: bool,
) -> Result<(), String> {
  let found = checkout_state(root);
  let mut command = Command::new(steps.testbed);

  command.args(SWEEP_WORDS).arg("--since").arg(base).current_dir(root);
  stand_next(&mut command, next);

  let (ran, kept) = run_step_kept(command, what, &steps.clocks, &steps.running, steps.say);

  match ran {
    Ok(()) => Ok(()),
    Err(StepEnd::Failed(why)) if sweep_unknown(&why, &kept) => {
      (steps.say)(SWEEP_UNAVAILABLE);
      Ok(())
    }
    Err(end) => Err(with_logs(
      match end {
        StepEnd::Failed(why) => failed_steps(why, &kept),
        StepEnd::Hung(why) => format!("{why}; {}", checkout_against(root, found.as_deref())),
      },
      &kept,
      data_root,
      root,
    )),
  }
}

// What a step that ended short of passing said of what failed: the lines it opened with what a failed repository
// and its steps, where it names any, else its last whole line.
fn failed_steps(why: String, kept: &[String]) -> String {
  let failed: Vec<&str> = kept
    .iter()
    .map(String::as_str)
    .filter(|line| line.starts_with(FAILED_REPOSITORY_LINE))
    .collect();

  match (failed.is_empty(), kept.last()) {
    (false, _) => format!("{why}: {}", failed.join("; ")),
    (true, Some(last)) => format!("{why}; its last line: {last}"),
    (true, None) => why,
  }
}

// Whether a sweep that did not pass is this machine's testbed not knowing it rather than the branch failing it:
// the run says it was given `--all` as an argument it does not take, or the sweep never started, save where the
// close had been told to stop.
fn sweep_unknown(why: &str, kept: &[String]) -> bool {
  if why.contains("could not be started") {
    return !why.contains("told to stop");
  }

  kept.iter().any(|line| {
    let line = line.to_lowercase();

    line.contains(SWEEP_FLAG) && UNKNOWN_WORDS.iter().any(|word| line.contains(word))
  })
}

// A refusal of a check, ending with every log the check's own lines named, each as a path a reader opens on this
// machine; as it stands where they named none.
fn with_logs(why: String, kept: &[String], data_root: &Path, from: &Path) -> String {
  let logs: Vec<String> = log_paths(kept)
    .iter()
    .map(|named| local_log(named, data_root, from).display().to_string())
    .collect();

  if logs.is_empty() {
    return why;
  }

  format!("{why}; logs: {}", logs.join(", "))
}

// Every log a check's own lines named, in the order they came, each once. A check names its log at the end of a
// line, and a failing one names the copy it kept apart the same way.
fn log_paths(kept: &[String]) -> Vec<String> {
  let mut named: Vec<String> = Vec::new();

  for line in kept {
    let Some(mark) = LOG_MARKS.iter().find(|mark| line.contains(*mark)) else { continue };
    let path = line[line.rfind(mark).expect("the mark the line holds") + mark.len()..].trim();

    if !path.is_empty() && !named.iter().any(|once| once == path) {
      named.push(path.to_owned());
    }
  }

  named
}

/// The path a check named for one of its logs, as a reader on this machine opens it: a `~` standing for the home,
/// an absolute path as it stands, and a path given without one read from the data root where it opens with
/// `testbed/`, else from where the close ran the check. Where the file stands, its own canonical path is the
/// answer; where it does not, the path it would be read from.
pub fn local_log(named: &str, data_root: &Path, from: &Path) -> PathBuf {
  let opened = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

  // A `~` path under a home that is not set is answered as the check named it.
  if named == "~" {
    return home().map_or_else(|_| PathBuf::from(named), |home| opened(&home));
  }
  if let Some(rest) = named.strip_prefix("~/") {
    return home().map_or_else(|_| PathBuf::from(named), |home| opened(&home.join(rest)));
  }

  let said = Path::new(named);

  if said.is_absolute() {
    return opened(said);
  }

  // The first is where a path of that shape is kept; the second is read only where the first holds nothing.
  let (first, second) = if said.starts_with(LOG_FOLDER) {
    (data_root.join(said), from.join(said))
  } else {
    (from.join(said), data_root.join(said))
  };

  if first.exists() {
    return opened(&first);
  }
  if second.exists() {
    return opened(&second);
  }

  first
}

// A check run inside a close line is handed the variable that stands its seats next after the front.
fn stand_next(command: &mut Command, next: bool) {
  if next {
    command.env(NEXT_VARIABLE, "1");
  }
}

// What the checkout holds as git reads it: its HEAD and every entry of its status, untracked files each named.
fn checkout_state(root: &Path) -> Option<String> {
  let head = git(root, &["rev-parse", "HEAD"]).ok()?;
  let status = git(root, &["status", "--porcelain=v1", "--untracked-files=all"]).ok()?;

  Some(format!("HEAD {head}\n{status}"))
}

// How the checkout stands against what the close read before its check: as found, or the entries that differ.
fn checkout_against(root: &Path, found: Option<&str>) -> String {
  let (Some(found), Some(now)) = (found, checkout_state(root)) else {
    return "the checkout's state could not be read".to_owned();
  };
  // Each entry is read trimmed, since the first line of what git answers reaches here trimmed already.
  let entries = |state: &str| state.lines().map(|entry| entry.trim().to_owned()).collect::<Vec<_>>();
  let (before, after) = (entries(found), entries(&now));
  let differ: Vec<String> = after
    .iter()
    .filter(|entry| !before.contains(entry))
    .map(|entry| format!("now {entry}"))
    .chain(before.iter().filter(|entry| !after.contains(entry)).map(|entry| format!("was {entry}")))
    .collect();

  if differ.is_empty() {
    "the checkout stands as the close found it".to_owned()
  } else {
    format!("the checkout differs from how the close found it: {}", differ.join("; "))
  }
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
  git_within(root, args, COMMAND_WITHIN)
}

// A `git` call that reaches the remote, on the longer clock, never stopping to ask for a password.
fn remote_git(root: &Path, args: &[&str]) -> Result<String, String> {
  git_within(root, args, REMOTE_WITHIN)
}

fn git_within(root: &Path, args: &[&str], within: Duration) -> Result<String, String> {
  let output = output_within(
    Command::new("git").arg("-C").arg(root).args(args).env("GIT_TERMINAL_PROMPT", "0"),
    within,
  )
  .map_err(|why| format!("git {} could not be run: {why}", args.first().copied().unwrap_or_default()))?;

  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
  }

  Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

// Whether a commit message holds a `Co-Authored-By:` trailer, whoever it names, or a line opening with
// `Generated with`, a mark or an emoji before it allowed.
fn attribution(text: &str) -> bool {
  text.lines().any(|line| {
    let line = line.trim_start().to_lowercase();
    let words = line.trim_start_matches(|letter: char| !letter.is_alphanumeric()).trim_start();
    line.starts_with("co-authored-by:") || words.starts_with("generated with")
  })
}

fn hangul(text: &str) -> bool {
  text.chars().any(|letter| ('가'..='힣').contains(&letter))
}

fn home() -> Result<PathBuf, String> {
  std::env::var_os("HOME")
    .map(PathBuf::from)
    .ok_or_else(|| "HOME is not set, so a path opening with ~ names no folder".to_owned())
}

#[derive(Deserialize)]
struct Declaration {
  #[serde(default)]
  name: Option<String>,
  #[serde(default)]
  deploy: Option<Deploy>,
  #[serde(default)]
  test: Option<TestTable>,
  #[serde(default)]
  check: Option<CheckTable>,
}

#[derive(Deserialize)]
struct CheckTable {
  #[serde(default)]
  base_libraries: Vec<String>,
}

#[derive(Deserialize)]
struct TestTable {
  #[serde(default)]
  silence_seconds: Option<u64>,
}

#[derive(Deserialize)]
struct Deploy {
  #[serde(default)]
  root: Option<String>,
}

// The test run `passed --check --json` answers, as far as a close reads it: the checkouts that check saw.
#[derive(Deserialize)]
struct PassedRun {
  #[serde(default)]
  set: Vec<SeenCheckout>,
}

#[derive(Deserialize)]
struct SeenCheckout {
  repository: String,
  head: String,
  since: String,
}

#[derive(Deserialize)]
struct Record {
  commit: String,
}
