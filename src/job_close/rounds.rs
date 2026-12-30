//! A close's rounds (docs/cli.md, 「`bmo-job job close`」): stood in its close lines, it rebases onto the closes
//! ahead and checks while they do, so their landing leaves its check as it was; the lines are answered held once a
//! check passed over what main then stands at.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::account::{
  CheckRound, CloseOutcome, ClosedRepository, Ended, RoundOnto, RoundOutcome, epoch_ms,
};
use super::checks::{CheckEnd, check};
use super::declaration::declaration;
use super::git::{fetch_commit, fetched_main, git, is_ancestor, repository_of};
use super::stacked::{Unmoved, forget, restore};
use super::{Landing, Owed, Prepared};
use crate::close_line::{CloseQueue, Onto};
use crate::same_repository;

// What one round stands on: in each checkout with commits to push, what the close was told there.
struct Round {
  ontos: Vec<(usize, Onto)>,
  // Whether any of them is a commit not on main yet.
  ahead: bool,
}

impl Round {
  // Whether the close is now told something else in any of its checkouts.
  fn told_anew(&self, queue: &CloseQueue, owes: &[Owed]) -> bool {
    self.ontos.iter().any(|(at, onto)| queue.onto(&owes[*at].1.root) != Some(onto))
  }

  // Whether what the close is now told leaves a checkout checked over something else than it would land on: another
  // commit ahead than its base, or none ahead and a main that is not its base. Each thing told is judged once.
  fn broke(&mut self, queue: &CloseQueue, owes: &[Owed]) -> bool {
    self.ontos.iter_mut().any(|(at, seen)| {
      let prepared = &owes[*at].1;
      let Some(now) = queue.onto(&prepared.root).filter(|now| *now != seen) else {
        return false;
      };

      seen.clone_from(now);
      match &now.commit {
        Some(commit) => *commit != prepared.base,
        // A main that cannot be fetched here is read again once the lines are held.
        None => fetched_main(&prepared.root).is_ok_and(|main| main.tip != prepared.base),
      }
    })
  }
}

/// The close's places in its lines, held for the pushes, and the checkouts that stood in them.
pub(super) struct Lines {
  queue: CloseQueue,
  pushing: Vec<usize>,
}

// What a round came to.
enum Outcome {
  Held,
  Again,
  // It failed over a commit of a close ahead, which may be why: the failure, and what the round stood on as it
  // began.
  StepAside(String, Vec<(usize, Onto)>),
}

impl Landing<'_> {
  // Every checkout with commits to push stood in its close lines, rebased onto what stands ahead of it there and
  // all of them checked, round after round, until a check passed over what every main stands at with the lines
  // held, which are answered for the pushes. Where the close ends here instead, each checkout is taken off the
  // commits of the closes ahead. `checking` is told once, before the first check.
  pub(super) fn checked_in_lines(
    &mut self,
    owes: &mut [Owed],
    order: &[usize],
    checking: &mut dyn FnMut(&[Owed]),
  ) -> Result<Option<Lines>, String> {
    let pushing: Vec<usize> = order.iter().copied().filter(|&at| owes[at].1.to_push).collect();

    if pushing.is_empty() {
      checking(owes);
      return match self.check(owes, RoundOnto::Main, &mut || false) {
        Err(CheckEnd::Failed(why)) => Err(why),
        _ => Ok(None),
      };
    }

    let roots: Vec<PathBuf> = pushing.iter().map(|&at| owes[at].1.root.clone()).collect();
    let mut queue = CloseQueue::start(self.steps.testbed, self.from, &roots, self.item)?;

    match self.rounds(&mut queue, owes, &pushing, checking) {
      Ok(()) => Ok(Some(Lines { queue, pushing })),
      Err(why) => {
        let left = self.give_back(owes, &pushing);

        self.end(Lines { queue, pushing }, owes, &[], true);

        Err(std::iter::once(why).chain(left.err()).collect::<Vec<_>>().join("; "))
      }
    }
  }

  // The close told its verb how it ended, the repositories in `landed` pushed, and its lines left.
  pub(super) fn end(&mut self, mut lines: Lines, owes: &[Owed], landed: &[&str], refused: bool) {
    let repositories = lines
      .pushing
      .iter()
      .map(|&at| {
        let (repository, prepared) = &owes[at];
        let pushed = prepared.to_push && landed.contains(&repository.as_str());

        ClosedRepository {
          name: repository,
          base: &prepared.base,
          landed: pushed.then_some(prepared.head.as_str()),
        }
      })
      .collect();

    lines.queue.ended(&Ended {
      outcome: if refused { CloseOutcome::Refused } else { CloseOutcome::Landed },
      repositories,
      rounds: &self.took.rounds,
      waited_ms: i64::try_from(self.took.waiting.as_millis()).unwrap_or(i64::MAX),
    });
    self.let_go(lines.queue);
  }

  fn rounds(
    &mut self,
    queue: &mut CloseQueue,
    owes: &mut [Owed],
    pushing: &[usize],
    checking: &mut dyn FnMut(&[Owed]),
  ) -> Result<(), String> {
    // Whether it has stood aside once: from then on it checks on main alone, and what that says decides.
    let mut alone = false;
    let mut told = false;

    loop {
      let outcome = self.round(queue, owes, pushing, alone, &mut |owes| {
        if !std::mem::replace(&mut told, true) {
          checking(owes);
        }
      })?;

      match outcome {
        Outcome::Held => return Ok(()),
        Outcome::Again => {}
        Outcome::StepAside(why, stood) => {
          self.step_aside(queue, owes, pushing, &stood, why)?;
          alone = true;
        }
      }
    }
  }

  fn round(
    &mut self,
    queue: &mut CloseQueue,
    owes: &mut [Owed],
    pushing: &[usize],
    alone: bool,
    checking: &mut dyn FnMut(&[Owed]),
  ) -> Result<Outcome, String> {
    let say = self.steps.say;

    self.wait(queue, |queue| pushing.iter().all(|&at| queue.onto(&owes[at].1.root).is_some()))?;

    let mut round = Round {
      ontos: pushing
        .iter()
        .filter_map(|&at| Some((at, queue.onto(&owes[at].1.root)?.clone())))
        .collect(),
      ahead: false,
    };
    // What is told anew during the round says nothing of what a failure of it was checked over.
    let stood = round.ontos.clone();

    for (at, onto) in &round.ontos {
      let (repository, prepared) = &mut owes[*at];
      let main = fetched_main(&prepared.root).map_err(|why| self.named(repository, why))?;
      let target = match &onto.commit {
        Some(commit) => {
          if let Err(why) = fetch_commit(&prepared.root, onto.from.as_deref(), commit) {
            // The close ahead may have left while its commit was asked for.
            queue.catch_up(say)?;
            return match queue.onto(&prepared.root) != Some(onto) {
              true => Ok(Outcome::Again),
              false => Err(self.named(repository, why)),
            };
          }
          commit.clone()
        }
        None => main.tip.clone(),
      };
      let ahead = !is_ancestor(&prepared.root, &target, &main.tip);
      let moved = {
        let _moving = self.steps.running.moving();

        match self.steps.running.stopped() {
          true => Err(Unmoved::Refused("the close was told to stop".to_owned())),
          false => prepared.stand_on(main, &target),
        }
      };

      round.ahead |= ahead;
      match moved {
        Ok(()) => queue.stands(&prepared.root, &prepared.head),
        Err(Unmoved::Conflict(why)) if ahead => {
          // The commit it conflicted over may have been given up while it was rebased.
          queue.catch_up(say)?;
          if queue.onto(&prepared.root) != Some(onto) {
            return Ok(Outcome::Again);
          }
          if !alone {
            return Ok(Outcome::StepAside(self.named(repository, why), stood));
          }
          self.wait(queue, |queue| queue.onto(&prepared.root) != Some(onto))?;
          return Ok(Outcome::Again);
        }
        Err(Unmoved::Conflict(why) | Unmoved::Refused(why)) => return Err(self.named(repository, why)),
      }
    }

    if alone && round.ontos.iter().any(|(_, onto)| onto.commit.is_some()) {
      self.wait(queue, |queue| round.told_anew(queue, owes))?;
      return Ok(Outcome::Again);
    }

    checking(owes);
    queue.catch_up(say)?;
    if round.broke(queue, owes) {
      return Ok(Outcome::Again);
    }

    let mut lost = None;
    let over = if round.ahead { RoundOnto::Ahead } else { RoundOnto::Main };
    let checked = self.check(owes, over, &mut || match queue.catch_up(say) {
      Ok(()) => round.broke(queue, owes),
      Err(why) => {
        lost = Some(why);
        true
      }
    });

    if let Some(why) = lost {
      return Err(why);
    }
    if matches!(checked, Err(CheckEnd::Cut)) {
      return Ok(Outcome::Again);
    }

    // A verdict over a base the close would no longer land on decides nothing.
    let stopped = self.steps.running.stopped();

    queue.catch_up(say)?;
    if !stopped && round.broke(queue, owes) {
      self.took.void_last();
      return Ok(Outcome::Again);
    }
    if let Err(CheckEnd::Failed(why)) = checked {
      return match round.ahead && !alone && !stopped {
        true => Ok(Outcome::StepAside(why, stood)),
        false => Err(why),
      };
    }

    queue.checked(say)?;

    let asked = self.now();

    while !queue.held() {
      queue.hear(say)?;
      if round.broke(queue, owes) {
        self.took.waiting += self.since(asked);
        self.took.void_last();
        return Ok(Outcome::Again);
      }
    }

    self.took.waiting += self.since(asked);
    self.took.holding = Some(self.now());

    for &at in pushing {
      let (repository, prepared) = &owes[at];
      let main = fetched_main(&prepared.root).map_err(|why| self.named(repository, why))?;

      // A push that stood in no line moved main.
      if main.tip != prepared.base {
        self.count_held();
        self.took.void_last();
        return Ok(Outcome::Again);
      }
    }

    // A stop puts checkouts back only while their notes stand: one that came first ends the close here, and one that
    // comes later finds nothing to take back from under the pushes.
    let _moving = self.steps.running.moving();

    if self.steps.running.stopped() {
      return Err("the close was told to stop".to_owned());
    }

    // Everything under each `HEAD` is on main now, or the job's own.
    for &at in pushing {
      forget(&owes[at].1.root)?;
    }

    Ok(Outcome::Held)
  }

  // The close stepped aside from what it stood on, until the verb answers. It is refused with `why` where all of
  // that has landed and the closes ahead held no repository but its own, since the failure is then its own; else it
  // says what it stands on again, to be decided on main.
  fn step_aside(
    &mut self,
    queue: &mut CloseQueue,
    owes: &mut [Owed],
    pushing: &[usize],
    stood: &[(usize, Onto)],
    why: String,
  ) -> Result<(), String> {
    let mine: Vec<String> = pushing.iter().map(|&at| line_name(&owes[at].1.root)).collect();
    let held: BTreeSet<&String> = stood.iter().flat_map(|(_, onto)| &onto.also_holds).collect();
    let only_mine = held.iter().all(|held| mine.iter().any(|mine| same_repository(mine, held)));

    self.give_back(owes, pushing)?;
    queue.aside();
    self.wait(queue, CloseQueue::clear)?;

    let mut landed = true;

    for (at, onto) in stood {
      let root = &owes[*at].1.root;

      if let Some(commit) = &onto.commit {
        landed &= is_ancestor(root, commit, &fetched_main(root)?.tip);
      }
    }

    if landed && only_mine {
      return Err(why);
    }

    (self.steps.say)(
      "job-close: the failure may be a close ahead's; checking again on main alone to decide",
    );
    for &at in pushing {
      queue.stands(&owes[at].1.root, &owes[at].1.head);
    }

    Ok(())
  }

  // Every checkout taken off the commits of the closes ahead, its `HEAD` read again.
  fn give_back(&mut self, owes: &mut [Owed], pushing: &[usize]) -> Result<(), String> {
    let _moving = self.steps.running.moving();
    let mut left = Vec::new();

    for &at in pushing {
      let prepared = &mut owes[at].1;
      // A `HEAD` the close did not leave stays unknown to it, so the next move still refuses it.
      let ours = git(&prepared.root, &["rev-parse", "HEAD"]).is_ok_and(|head| head == prepared.head);

      match restore(&prepared.root) {
        Ok(()) if ours => prepared.head = git(&prepared.root, &["rev-parse", "HEAD"])?,
        Ok(()) => {}
        Err(why) => left.push(why),
      }
    }

    match left.is_empty() {
      true => Ok(()),
      false => Err(left.join("; ")),
    }
  }

  // Waits until what the verb has told makes `until` hold, the wait counted.
  fn wait(
    &mut self,
    queue: &mut CloseQueue,
    mut until: impl FnMut(&CloseQueue) -> bool,
  ) -> Result<(), String> {
    let asked = self.now();

    queue.catch_up(self.steps.say)?;
    while !until(queue) {
      queue.hear(self.steps.say)?;
    }
    self.took.waiting += self.since(asked);
    Ok(())
  }

  // One run of the check, counted with how it ended however it did.
  fn check(
    &mut self,
    owes: &[Owed],
    onto: RoundOnto,
    cut: &mut dyn FnMut() -> bool,
  ) -> Result<(), CheckEnd> {
    // The check reads the checkouts as they were given; their lines are asked for in push order.
    let checked: Vec<(&str, &Prepared)> =
      owes.iter().map(|(repository, prepared)| (repository.as_str(), prepared)).collect();
    let time = self.steps.clocks.time.as_ref();
    let started_at = epoch_ms(time.wall());
    let began = self.now();
    let (ended, answered) = check(self.from, self.data_root, self.steps, &checked, self.several, cut);

    self.took.checking += self.since(began);
    self.took.rounds.push(CheckRound {
      onto,
      started_at,
      ended_at: epoch_ms(time.wall()),
      outcome: match &ended {
        Ok(()) => RoundOutcome::Passed,
        Err(CheckEnd::Cut) => RoundOutcome::Voided,
        Err(CheckEnd::Failed(_)) => RoundOutcome::Failed,
      },
      answered,
    });
    ended
  }

  fn named(&self, repository: &str, why: String) -> String {
    match self.several {
      true => format!("{repository}: {why}"),
      false => why,
    }
  }
}

// The name the testbed gives a checkout's close line: its declaration's, else its common git directory.
fn line_name(root: &Path) -> String {
  declaration(root)
    .and_then(|declaration| declaration.name)
    .or_else(|| git(root, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok())
    .unwrap_or_else(|| repository_of(root))
}
