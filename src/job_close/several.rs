//! One close of several checkouts: one check for them all, and their pushes in the order of their base libraries.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::checks::{
  PassedCheck, PassedRun, SWEEP, checkout_against, checkout_state, failed_steps, stand_next, sweep,
  with_logs,
};
use super::declaration::declaration;
use super::git::{COMMAND_WITHIN, git, repository_of, short_of};
use super::refusals::reasons_refusal;
use super::standing::{Closing, Standing, Stands};
use super::{ALREADY_DEPLOYED, JobCloseArgs, Prepared, Reading, Steps, land, opening, read_checkout};
use crate::close_line::{HeldLines, hold_lines};
use crate::close_watch::{StepEnd, output_within, run_step_kept};
use crate::same_repository;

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
pub(super) fn in_lines(
  steps: &Steps,
  from: &Path,
  owes: &[&Prepared],
) -> Result<Option<HeldLines>, String> {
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
