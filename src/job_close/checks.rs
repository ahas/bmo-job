//! The check a close runs and the logs a failing one names.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use super::account::Answered;
use super::declaration::home;
use super::git::git;
use super::several::FAILED_REPOSITORY_LINE;
use super::{Prepared, Steps};
use crate::close_line::NEXT_VARIABLE;
use crate::close_watch::{StepEnd, run_step_cut};

/// How a check names a log of its own, and how a failing one names the copy it kept apart.
const LOG_MARKS: [&str; 2] = ["failing log kept: ", "log: "];

/// The folder of the data root a check's own logs stand under.
const LOG_FOLDER: &str = "testbed";

/// How a check ended short of passing.
pub(super) enum CheckEnd {
  /// The close ended it, as what it checked is no longer what would land.
  Cut,
  Failed(String),
}

// The testbed's check of every checkout, each since its own base, run in `from` and watched. One that does not
// pass says the repositories and steps the check named as failed, else its last line; one the close ended for
// falling silent says how each checkout stands against how the close found it, each by its repository where
// `several`. What it names of its logs is read as a path openable on this machine (`with_logs`). It is handed the
// variable that stands its seats next after the front.
pub(super) fn check(
  from: &Path,
  data_root: &Path,
  steps: &Steps,
  owes: &[(&str, &Prepared)],
  several: bool,
  cut: &mut dyn FnMut() -> bool,
) -> (Result<(), CheckEnd>, Answered) {
  let found: Vec<Option<String>> =
    owes.iter().map(|(_, prepared)| checkout_state(&prepared.root)).collect();
  let mut command = Command::new(steps.testbed);

  command.args(["check", "--json"]).current_dir(from).env(NEXT_VARIABLE, "1");
  for (_, prepared) in owes {
    command.arg("--checkout").arg(format!("{}@{}", prepared.root.display(), prepared.base));
  }

  let what = if several { "the combined check" } else { "the static check" };
  let (ran, mut kept) = run_step_cut(command, what, &steps.clocks, &steps.running, steps.say, cut);

  // The answer is not a line that says what failed.
  let answered = take_answer(&mut kept);
  let ended = ran.map_err(|end| {
    let why = match end {
      StepEnd::Cut => return CheckEnd::Cut,
      StepEnd::Failed(why) => failed_steps(why, &kept),
      StepEnd::Hung(why) => {
        let stands: Vec<String> = owes
          .iter()
          .zip(&found)
          .map(|((repository, prepared), found)| {
            let against = checkout_against(&prepared.root, found.as_deref());

            match several {
              true => format!("{repository}: {against}"),
              false => against,
            }
          })
          .collect();

        format!("{why}; {}", stands.join("; "))
      }
    };

    CheckEnd::Failed(with_logs(why, &kept, data_root, from))
  });

  (ended, answered)
}

// What the check answered with `--json`, its line taken out of `kept`.
fn take_answer(kept: &mut Vec<String>) -> Answered {
  let answer = |line: &String| {
    serde_json::from_str::<Answer>(line).ok().map(|answer| Answered {
      spent_ms: Some(answer.spent_ms),
      waited_ms: Some(answer.waited_ms),
    })
  };
  let Some((at, answered)) = kept.iter().enumerate().rev().find_map(|(at, line)| Some((at, answer(line)?)))
  else {
    return Answered::default();
  };

  kept.remove(at);
  answered
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
  spent_ms: i64,
  waited_ms: i64,
}

// What a check that ended short of passing said of what failed: the lines it opened with what a failed repository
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

#[derive(Deserialize)]
pub(super) struct Record {
  pub(super) commit: String,
}
