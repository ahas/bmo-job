//! The check a close runs, the sweep before it, and the logs a failing one names.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use super::Steps;
use super::declaration::home;
use super::git::git;
use super::several::FAILED_REPOSITORY_LINE;
use crate::close_line::NEXT_VARIABLE;
use crate::close_watch::{StepEnd, run_step_kept};

/// What the close's preparation runs: bmo-testbed's quick checks over the whole branch, every path between the
/// base and the working tree rather than the changed ones alone. The base is handed it as the check's is.
const SWEEP_WORDS: [&str; 3] = ["check", "quick", "--all"];

/// What the close names its preparation step.
pub(super) const SWEEP: &str = "the pre-close sweep";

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

// The testbed's check of what changed since `base`, run in the checkout and watched. A check the close ended for
// falling silent says, besides its last line and what was running, how the checkout stands against `found`. What
// it names of its logs is read as a path openable on this machine (`with_logs`).
pub(super) fn check(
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
pub(super) fn sweep(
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
pub(super) fn failed_steps(why: String, kept: &[String]) -> String {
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
pub(super) fn with_logs(why: String, kept: &[String], data_root: &Path, from: &Path) -> String {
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
pub(super) fn stand_next(command: &mut Command, next: bool) {
  if next {
    command.env(NEXT_VARIABLE, "1");
  }
}

// What the checkout holds as git reads it: its HEAD and every entry of its status, untracked files each named.
pub(super) fn checkout_state(root: &Path) -> Option<String> {
  let head = git(root, &["rev-parse", "HEAD"]).ok()?;
  let status = git(root, &["status", "--porcelain=v1", "--untracked-files=all"]).ok()?;

  Some(format!("HEAD {head}\n{status}"))
}

// How the checkout stands against what the close read before its check: as found, or the entries that differ.
pub(super) fn checkout_against(root: &Path, found: Option<&str>) -> String {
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

// The test run `passed --check --json` answers, as far as a close reads it: the checkouts that check saw.
#[derive(Deserialize)]
pub(super) struct PassedRun {
  #[serde(default)]
  pub(super) set: Vec<SeenCheckout>,
}

#[derive(Deserialize)]
pub(super) struct SeenCheckout {
  pub(super) repository: String,
  pub(super) head: String,
  pub(super) since: String,
}

#[derive(Deserialize)]
pub(super) struct Record {
  pub(super) commit: String,
}
