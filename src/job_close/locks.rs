//! The consumers' locks brought up once a change is on main, through bmo-testbed's `dependents --locks`.

use std::path::Path;
use std::process::Command;

use super::Steps;
use crate::close_watch::{StepEnd, run_step_kept};

/// What bmo-testbed opens each line saying what became of a consumer's lock with.
const LOCKS_LINE: &str = "locks: ";

// A checkout whose commits this close pushed, and the commit its main stood at before the push.
pub(super) type Landed<'a> = (&'a Path, &'a str);

// Brings up the locks of the repositories using what `landed` pushed, run in `from` and watched, and answers the
// lines the testbed said of them. The change is on main already, so a call that does not pass fails no close: it
// answers one more line saying why. The caller holds no close line, which the testbed takes for each it pushes.
pub(super) fn bring_up_locks(steps: &Steps, from: &Path, landed: &[Landed]) -> Vec<String> {
  if landed.is_empty() {
    return Vec::new();
  }

  let mut command = Command::new(steps.testbed);

  command.args(["dependents", "--locks"]).current_dir(from);
  for (root, base) in landed {
    command.arg("--checkout").arg(format!("{}@{base}", root.display()));
  }

  let (ran, kept) =
    run_step_kept(command, "the update of consumers' locks", &steps.clocks, &steps.running, steps.say);
  let mut lines: Vec<String> = kept.iter().filter(|line| line.starts_with(LOCKS_LINE)).cloned().collect();

  if let Err(end) = ran {
    let why = match end {
      StepEnd::Hung(why) => why,
      StepEnd::Cut => "the update of consumers' locks was cut short".to_owned(),
      StepEnd::Failed(why) => match kept.last() {
        Some(last) if lines.is_empty() => format!("{why}; its last line: {last}"),
        _ => why,
      },
    };

    lines.push(format!("job-close: {why}; what this close pushed stays on main"));
  }

  lines
}
