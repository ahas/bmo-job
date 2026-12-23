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
mod several;
mod standing;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::close_line::{HeldLines, hold_lines};
use crate::close_watch::{RealTime, Running, StepTime};

use checks::check;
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

/// How many times a close lets its lines go because a main moved under its check, before it keeps them through
/// its next check.
const PUSHED_PAST: usize = 3;

/// Closes a job's change: checks what the job changed, pushes its commits onto the remote's main, and leaves the
/// commit waiting there for its repository's batch deployment. A close with commits to push rebases and checks
/// outside its repository's close line and holds the line to find main where it checked it and to push. The check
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

impl Prepared {
  // The remote fetched again and, where its main no longer stands under `HEAD`, the job's commits rebased onto it,
  // said in one line. A checkout whose `HEAD` is no longer the one the close read, or with uncommitted changes to
  // tracked files, is not rebased, and a rebase that stops on a conflict is aborted, leaving the checkout as it
  // was; all are refused.
  fn onto_main(&mut self) -> Result<(), String> {
    let main = fetched_main(&self.root)?;
    let stands = git(&self.root, &["rev-parse", "HEAD"])?;

    if stands != self.head {
      return Err(format!(
        "the checkout's HEAD moved from {} to {} while the close ran, so nothing more of it is checked or pushed; close again",
        short_of(&self.head),
        short_of(&stands)
      ));
    }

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

  // The lines let go by `how`, their time held counted.
  fn let_go(&mut self, lines: HeldLines, how: fn(HeldLines)) {
    how(lines);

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

  // Every checkout with commits to push rebased and all of them checked outside their close lines, then the lines
  // taken and each main read again: where every one stands as it was checked, the lines are answered held, for the
  // pushes. Where one moved the lines are let go and the rest is done again, save after `PUSHED_PAST` times, when
  // they are kept through the next check. `checking` is told once, before the first check.
  fn checked_in_lines(
    &mut self,
    owes: &mut [Owed],
    order: &[usize],
    checking: &mut dyn FnMut(&[Owed]),
  ) -> Result<Option<HeldLines>, String> {
    let several = self.several;
    let named = |repository: &str, why: String| match several {
      true => format!("{repository}: {why}"),
      false => why,
    };
    let mut held: Option<HeldLines> = None;
    let mut pushed_past = 0;
    let mut told = false;

    loop {
      for &at in order {
        let (repository, prepared) = &mut owes[at];

        if prepared.to_push {
          prepared.onto_main().map_err(|why| named(repository, why))?;
        }
      }

      if !told {
        told = true;
        checking(owes);
      }

      // The check reads the checkouts as they were given; their lines are asked for in push order.
      let checked: Vec<(&str, &Prepared)> =
        owes.iter().map(|(repository, prepared)| (repository.as_str(), prepared)).collect();

      let began = self.now();

      check(self.from, self.data_root, self.steps, &checked, self.several)?;
      self.took.checking += self.since(began);
      self.took.checks += 1;

      let pushing = || order.iter().map(|&at| &owes[at]).filter(|(_, prepared)| prepared.to_push);
      let roots: Vec<&PathBuf> = pushing().map(|(_, prepared)| &prepared.root).collect();

      if held.is_some() || roots.is_empty() {
        return Ok(held);
      }

      let asked = self.now();
      let lines = hold_lines(self.steps.testbed, self.from, &roots, self.steps.say)?;

      self.took.waiting += self.since(asked);
      self.took.holding = Some(self.now());

      let mut moved = false;

      for (repository, prepared) in pushing() {
        moved |=
          fetched_main(&prepared.root).map_err(|why| named(repository, why))?.tip != prepared.main.tip;
      }

      if !moved {
        return Ok(Some(lines));
      }

      pushed_past += 1;
      // Where they are not kept, the lines are let go before the next round asks for them.
      if pushed_past >= PUSHED_PAST {
        held = Some(lines);
      } else {
        self.let_go(lines, drop);
      }
    }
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
    landing.let_go(held, HeldLines::landed);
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
