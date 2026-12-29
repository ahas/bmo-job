//! What a landing took (docs/cli.md, 「`bmo-job job close`」): every run of its check, voided and failed ones
//! among them, its waits and pushes, said in one line and handed to the close line's verb as the close ends
//! (bmo-testbed's `docs/boundary.md`, 「`close-queue`」).

use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

/// One run of the close's check.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CheckRound {
  pub(super) onto: RoundOnto,
  pub(super) started_at: i64,
  pub(super) ended_at: i64,
  pub(super) outcome: RoundOutcome,
  #[serde(flatten)]
  pub(super) answered: Answered,
}

/// Whether a round's checkouts all stood on main, or one on a commit not on it yet.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum RoundOnto {
  Main,
  Ahead,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum RoundOutcome {
  Passed,
  Failed,
  /// What it checked stopped being what would land.
  Voided,
}

/// The check's own account of its time and of its wait inside it; none where it did not answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub(super) struct Answered {
  pub(super) spent_ms: Option<i64>,
  pub(super) waited_ms: Option<i64>,
}

/// The close as it ended, the shape the verb records.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Ended<'a> {
  pub(super) outcome: CloseOutcome,
  pub(super) repositories: Vec<ClosedRepository<'a>>,
  pub(super) rounds: &'a [CheckRound],
  pub(super) waited_ms: i64,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum CloseOutcome {
  Landed,
  Refused,
}

#[derive(Serialize)]
pub(super) struct ClosedRepository<'a> {
  pub(super) name: &'a str,
  pub(super) base: &'a str,
  pub(super) landed: Option<&'a str>,
}

// What a landing has taken so far, on the close's clock: its check rounds and their time, its waits for the close
// lines, the time they were held, since `holding` while they are, and its pushes.
#[derive(Default)]
pub(super) struct Took {
  pub(super) checking: Duration,
  pub(super) rounds: Vec<CheckRound>,
  pub(super) waiting: Duration,
  pub(super) held: Duration,
  pub(super) holding: Option<Instant>,
  pub(super) pushing: Duration,
}

impl Took {
  // The last round's verdict set aside, as what it was over will not land.
  pub(super) fn void_last(&mut self) {
    if let Some(round) = self.rounds.last_mut() {
      round.outcome = RoundOutcome::Voided;
    }
  }

  // The one line saying where the merge's time went.
  pub(super) fn times(&self) -> String {
    format!(
      "times: {} check(s) {}s, waiting for the close line {}s, holding it {}s, pushing {}s",
      self.rounds.len(),
      self.checking.as_secs(),
      self.waiting.as_secs(),
      self.held.as_secs(),
      self.pushing.as_secs()
    )
  }
}

pub(super) fn epoch_ms(at: SystemTime) -> i64 {
  at.duration_since(SystemTime::UNIX_EPOCH)
    .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}
