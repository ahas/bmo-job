//! `bmo-job job close` from a shell (docs/cli.md, docs/deploy.md): what the job changed checked, its commits
//! pushed onto the remote's main, and the item left waiting for its repository's batch deployment. The close runs
//! no suite and waits for no deployment. Where the close stands is written on the item it was told, as its record
//! of closes: one entry per repository the work was closed in, each naming the commit its close left there, the
//! entries standing in the order the change goes live.

mod checks;
mod declaration;
mod git;
mod locks;
mod refusals;
mod rounds;
mod several;
mod stacked;
mod standing;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::close_line::CloseQueue;
use crate::close_watch::{RealTime, Running, StepTime};

pub use checks::local_log;
pub use declaration::deployed_commit_of;
use declaration::{declaration, names_deploy_tree};
pub use git::{COMMAND_WITHIN, REMOTE_WITHIN, repository_of};
use git::{
  Main, OwnCommit, fetched_main, git, is_ancestor, merged_list, own_commits, push, range_on_main, short_of,
};
use locks::bring_up_locks;
pub use refusals::commits_refusal;
use refusals::{message_refusal, reasons_refusal};
pub use several::{Checkouts, FAILED_REPOSITORY_LINE, checkout_roots, close_checkouts};
pub use stacked::restore;
use standing::refused_before;
pub use standing::{
  ANSWER_WITHIN, Closing, STANDING_WITHIN, Standing, Stands, entry_of, keep_record, keep_standings,
  move_of, moves_of, permission_refusal, waiting_commit, waiting_commits, write_standings,
};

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

/// What a close is asked: why the commit goes live, and a reason for skipping the suite, which the close reads
/// for its language alone since it runs no suite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobCloseArgs {
  pub then_reason: String,
  pub skip_suite: Option<String>,
}

/// Closes a job's change: checks what the job changed, pushes its commits onto the remote's main, and leaves the
/// commit waiting there for its repository's batch deployment. A close with commits to push stands in its
/// repository's close line, rebases onto the closes ahead and checks while they do, and pushes once it is first. The check
/// runs as `steps` says, watched. `closing` says where the item's record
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

  match closed.as_ref().map(|(closed, _)| closed) {
    Ok(Closed::Waiting(_, commit)) => tell(Standing::WaitingBatch(commit.clone())),
    // A close that ended with nothing waiting spends the permission: the commit is live or deploys nothing.
    Ok(Closed::Ended(_)) => tell(Standing::Off),
    // A close refused before it began wrote nothing on the item and takes back nothing it was permitted.
    Err(_) if started.get() => tell(Standing::GivenUp),
    Err(_) => {}
  }

  // Asked once the standing is written, since the call may wait long on the consumers' close lines.
  closed.map(|(closed, base)| {
    let mut lines = match closed {
      Closed::Waiting(lines, _) | Closed::Ended(lines) => lines,
    };

    if let Some(base) = base {
      lines.extend(bring_up_locks(steps, root, &[(root, &base)]));
    }

    lines
  })
}

// How a close ended where it was not refused: its commit on main waiting for the batch deployment, or ended
// with nothing to wait for, the commit already deployed or its repository deploying nothing.
enum Closed {
  Waiting(Vec<String>, String),
  Ended(Vec<String>),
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
// how it was rebased. Where it has commits to push, its main and its base are read again before each check.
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
}

// The checkout read before anything of it is rebased: its record, its remote fetched, its range and the language
// of its messages. `waiting` is the commit the item names as waiting on main for its repository, which
// leaves a `HEAD` already on main out. Where the record permits no such head, the checkout is refused here, before
// it is rebased or checked: a head holding commits the examination never saw is new work, and a clean
// rebase onto a main that has moved on is the one change of the head the permission survives, which is why the
// comparison is made against what needs pushing rather than against the head alone.
fn read_checkout(
  root: &Path,
  data_root: &Path,
  waiting: Option<&str>,
  repository: &str,
  closing: &Closing,
) -> Result<Reading, String> {
  // A close that was killed may have left the checkout on another close's commits.
  stacked::restore(root)?;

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
  }))
}

// A checked commit landed: pushed where main lacks it, with the lines the close says of it and where it then
// stands, waiting for the batch, or off where its repository has no deploy tree and the merge is the end.
fn land(prepared: &Prepared) -> Result<(Vec<String>, Standing), String> {
  let short = short_of(&prepared.head);
  let main = prepared.main.name();
  let mut lines = Vec::new();

  if prepared.to_push {
    push(&prepared.root, &prepared.main, &prepared.head)?;
    lines.push(format!("merged: {} onto {main}", merged_list(&prepared.own)));
  } else {
    lines.push(format!("merged: {short} already stands on {main}"));
  }

  lines.push(format!(
    "checked: the static check passed over what changed since {}",
    short_of(&prepared.base)
  ));

  // No batch deployment ever puts a repository with no deploy tree live, so its commit on main is the end.
  if !prepared.deploys {
    lines.push(format!("on main: {short} stands on {main}, and this repository deploys nothing"));
    return Ok((lines, Standing::Off));
  }

  lines.push(format!("waiting for the batch deployment: {short} stands on {main}"));
  Ok((lines, Standing::WaitingBatch(prepared.head.clone())))
}

// A checkout that owes a check, by its repository.
type Owed = (String, Prepared);

// What a close checks and lands: the checkouts that owe a check, each by its repository, in the order they are
// pushed, the directory its lines and a check of several are asked for in, and whether it is a close of several,
// which names a checkout's repository where it speaks of it.
struct Landing<'a> {
  steps: &'a Steps<'a>,
  data_root: &'a Path,
  from: &'a Path,
  several: bool,
  took: Took,
}

// What a landing has taken so far, on the close's clock: its checks and how many ran, its waits for the close
// lines, the time they were held, since `holding` while they are, and its pushes.
#[derive(Default)]
struct Took {
  checking: Duration,
  checks: u32,
  waiting: Duration,
  held: Duration,
  holding: Option<Instant>,
  pushing: Duration,
}

impl Landing<'_> {
  fn now(&self) -> Instant {
    self.steps.clocks.time.now()
  }

  fn since(&self, at: Instant) -> Duration {
    self.now().saturating_duration_since(at)
  }

  // The lines left, their time held counted.
  fn let_go(&mut self, queue: CloseQueue) {
    drop(queue);
    self.count_held();
  }

  fn count_held(&mut self) {
    if let Some(since) = self.took.holding.take() {
      self.took.held += self.since(since);
    }
  }

  fn land(&mut self, prepared: &Prepared) -> Result<(Vec<String>, Standing), String> {
    let began = self.now();
    let landed = land(prepared);

    self.took.pushing += self.since(began);
    landed
  }

  // The one line saying where the merge's time went.
  fn times(&self) -> String {
    format!(
      "times: {} check(s) {}s, waiting for the close line {}s, holding it {}s, pushing {}s",
      self.took.checks,
      self.took.checking.as_secs(),
      self.took.waiting.as_secs(),
      self.took.held.as_secs(),
      self.took.pushing.as_secs()
    )
  }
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
) -> Result<(Closed, Option<String>), String> {
  let mut lines = opening(args);
  let prepared = match read_checkout(root, data_root, None, repository, closing)? {
    Reading::Owes(prepared) => prepared,
    Reading::Deployed | Reading::ClosedBefore { .. } => {
      lines.push(ALREADY_DEPLOYED.to_owned());
      return Ok((Closed::Ended(lines), None));
    }
  };
  let mut owes = [(repository.to_owned(), prepared)];
  let mut landing = Landing {
    steps,
    data_root,
    from: root,
    several: false,
    took: Took::default(),
  };
  // Held to the end of the push, and let go however the close ends.
  let held = landing.checked_in_lines(&mut owes, &[0], &mut |_| tell(Standing::Testing))?;
  let [(_, prepared)] = owes;

  lines.extend(prepared.notes.iter().cloned());

  let (landed, standing) = landing.land(&prepared)?;

  if let Some(held) = held {
    landing.let_go(held);
  }

  lines.extend(landed);
  lines.push(landing.times());
  let closed = match standing {
    Standing::WaitingBatch(commit) => Closed::Waiting(lines, commit),
    _ => Closed::Ended(lines),
  };

  // The main it was pushed onto, where this close pushed it.
  Ok((closed, prepared.to_push.then_some(prepared.base)))
}
