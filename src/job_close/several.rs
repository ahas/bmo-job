//! One close of several checkouts: one check for them all, and their pushes in the order their declarations ask.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::declaration::declaration;
use super::git::{git, repository_of, short_of};
use super::locks::{Landed, bring_up_locks};
use super::refusals::reasons_refusal;
use super::standing::{Closing, Standing, Stands};
use super::{
  ALREADY_DEPLOYED, JobCloseArgs, Landing, Prepared, Reading, Steps, Took, opening, read_checkout,
};
use crate::close_line::HeldLines;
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
/// as left unclosed, those with commits to push rebased and one check run over those that owe one outside their
/// close lines, then, the lines held together and every main still where it was checked, each pushed in the order
/// their declarations ask, after which the consumers' locks are brought up for those pushed. `tell` is handed
/// each repository's standing as it moves, several at once where they move together. What comes back is what the
/// close says of every checkout, each line opening with its repository, and what the locks' update said.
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

  let mut held = None;
  let mut landing = Landing {
    steps,
    data_root,
    from: checkouts.from,
    several: true,
    took: Took::default(),
  };

  if !owes.is_empty() {
    let mut testing = false;
    let checked = landing.checked_in_lines(&mut owes, &order, &mut |owes| {
      testing = true;
      tell(&standing_all(owes, &order, &Standing::Testing));
    });

    held = match checked {
      Ok(held) => held,
      Err(why) => {
        // A close refused before its first check wrote nothing on the item.
        if testing {
          tell(&standing_all(&owes, &order, &Standing::GivenUp));
        }

        return Err(why);
      }
    };

    for (repository, prepared) in &owes {
      if let Some((_, lines_of)) = said.iter_mut().find(|(named, _)| named == repository) {
        lines_of.clone_from(&prepared.notes);
      }
    }
  }

  let mut pushed: Vec<&str> = Vec::new();
  let mut landed: Vec<Landed> = Vec::new();
  let mut refused = None;

  // Where each repository of the change stands, kept whole in the order the change goes live. Every standing the
  // close writes names them all: the record takes its order from the last call that named the repositories it
  // wrote, so a landing that named its repository alone would leave the ones already pushed behind it out of
  // their place (docs/api.md, 「Where its closes stand」).
  let mut stands = standing_all(&owes, &order, &Standing::Testing);

  for (at, &index) in order.iter().enumerate() {
    let (repository, prepared) = &owes[index];

    match landing.land(prepared) {
      Ok((lines, standing)) => {
        set_standing(&mut stands, repository, standing);
        tell(&stands);
        if let Some((_, lines_of)) = said.iter_mut().find(|(named, _)| named == repository) {
          lines_of.extend(lines);
        }
        pushed.push(repository);
        if prepared.to_push {
          landed.push((&prepared.root, &prepared.base));
        }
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
        refused = Some(format!(
          "{repository}: {why}; {stay}run the close again with the same --checkout list, and only what is not yet on main is checked and pushed"
        ));
        break;
      }
    }
  }

  if let Some(held) = held {
    // A close stopped at a push keeps its places in the lines.
    landing.let_go(held, if refused.is_some() { drop } else { HeldLines::landed });
  }

  let locks = bring_up_locks(steps, checkouts.from, &landed);

  if let Some(refusal) = refused {
    return Err([vec![refusal], locks].concat().join("\n"));
  }

  let mut lines = opening(args);

  for (repository, lines_of) in said {
    lines.extend(lines_of.into_iter().map(|line| format!("{repository}: {line}")));
  }

  lines.extend(locks);

  if !owes.is_empty() {
    lines.push(landing.times());
  }

  Ok(lines)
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
// another's declaration names as a base library or as its shared versions' holder before that one, the rest in the
// order given. Declarations naming one another in a ring are refused.
fn push_order(owes: &[(String, Prepared)]) -> Result<Vec<usize>, String> {
  let ahead: Vec<Vec<String>> = owes.iter().map(|(_, prepared)| pushed_ahead(&prepared.root)).collect();
  let ready = |at: usize, placed: &[usize]| {
    owes
      .iter()
      .enumerate()
      .filter(|(other, (repository, _))| *other != at && ahead[at].contains(repository))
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
          "{} name one another in [check] base_libraries or [check.shared_versions] repository, so no one of them can be pushed first; mend their testbed.toml and close again",
          ring.join(", ")
        ));
      }
    }
  }

  Ok(order)
}

// The repositories the checkout's declaration names in `[check] base_libraries` and
// `[check.shared_versions] repository`; none where it names none or does not read.
fn pushed_ahead(root: &Path) -> Vec<String> {
  let Some(check) = declaration(root).and_then(|declaration| declaration.check) else {
    return Vec::new();
  };
  let holder = check.shared_versions.map(|shared| shared.repository);

  check.base_libraries.into_iter().chain(holder).collect()
}

/// The line bmo-testbed's check over several checkouts opens each failed repository's line with.
pub const FAILED_REPOSITORY_LINE: &str = "check FAILED: ";
