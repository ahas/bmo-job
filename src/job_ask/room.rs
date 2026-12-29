//! Where an item's questions are told, and by whom.

use std::future::Future;

use bmo_job_client::{Item, JobClient, Question};

use super::receiver::{Receiver, ReceiverFailure};
use crate::again::{Halt, until_answered};
use crate::item_cli::ORDERED_BY;

// The most items the search for a question's room reads, the item asked about and those it was raised from.
const MOST_RAISERS: usize = 16;

/// The label naming the account whose supervisor filed an item, agency's own (docs/cli.md, 「`bmo-job job ask`」).
pub const ACCOUNT_LABEL: &str = "account";

// The label the filer sets on an item told somewhere other than its scope's room, agency's own.
const TOLD_IN_LABEL: &str = "told-in";

// A room's number as written: an integer other than zero.
fn room_number(written: &str) -> Option<i64> {
  written.trim().parse::<i64>().ok().filter(|room| *room != 0)
}

// The room an item names: its `told-in` label, else the room bound to its scope, else a scope that is a number.
fn room_of(item: &Item) -> Option<i64> {
  item
    .labels
    .get(TOLD_IN_LABEL)
    .and_then(|room| room_number(room))
    .or_else(|| item.room_id.filter(|room| *room != 0))
    .or_else(|| item.scope.as_deref().and_then(room_number))
}

// The supervisor an item's notices are told in, as its `ordered-by` label names it; none where it names none.
fn ordered_by(item: &Item) -> Option<String> {
  item
    .labels
    .get(ORDERED_BY)
    .map(String::as_str)
    .map(str::trim)
    .filter(|name| !name.is_empty())
    .map(str::to_owned)
}

/// Where an item's questions are told, and by whom: the room its notices are told in and the supervisor that
/// ordered it, and, for an item no room is found for, who asked for it.
#[derive(Clone, Debug, Default)]
pub(super) struct Orderer {
  pub(super) room: Option<i64>,
  pub(super) voice: Option<String>,
  pub(super) asker: Asker,
}

/// Who asked for an item: the account that owns it, else the account its `account` label names. The item's
/// `requesterName` is a caller's free string and names no account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asker {
  pub account: Option<i64>,
}

impl Asker {
  /// The asker an item names.
  pub fn of(item: &Item) -> Self {
    let labelled = item.labels.get(ACCOUNT_LABEL).and_then(|account| account.trim().parse().ok());

    Self {
      account: item.account.or(labelled),
    }
  }

  fn named(self) -> bool {
    self.account.is_some()
  }
}

/// Where a question no item's room takes goes: the private room of the person who asked for the item, the account
/// that owns it, else the account its `account` label names; nowhere else. The error says why it has nowhere to go.
pub async fn asker_room(
  receiver: &Receiver,
  asker: Asker,
  mut stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<i64, Halt<String>> {
  let failed = |halt: Halt<ReceiverFailure>| match halt {
    Halt::Answered(why) => Halt::Answered(why.to_string()),
    Halt::Stopped => Halt::Stopped,
  };

  if let Some(account) = asker.account {
    return until_answered("ask", stop.as_mut(), || receiver.private_room(account))
      .await
      .map_err(failed)?
      .ok_or_else(|| {
        Halt::Answered(format!(
          "the item stands in no room, and account {account}, who asked for it, keeps no private room"
        ))
      });
  }

  Err(Halt::Answered(
    "the item stands in no room and names no account that asked for it, so the question has nowhere to go"
      .to_owned(),
  ))
}

/// Where one order goes: the room it is handed in and the supervisor whose voice tells it, kept beside it because
/// a room several supervisors answer is told by the one that ordered the work (docs/cli.md, 「`bmo-job job ask`」).
#[derive(Clone, Copy, Debug)]
pub struct Destination<'a> {
  /// The room the order is queued in.
  pub room: i64,
  /// The supervisor it is told in, where one is known.
  pub voice: Option<&'a str>,
}

// Where an item's questions are told: the room it names, else the one the nearest item it was raised
// from names, following `raisedBy` through at most `MOST_RAISERS` items and stopping at one met twice or one the
// service refuses to read (docs/cli.md, 「`bmo-job job ask`」) — and the supervisor of that same item, the one its
// `ordered-by` names. Where no item of the chain names a room, the room is none, the supervisor the item asked
// about's own, and the asker the nearest item of the chain naming one. A failure where the run was told to stop.
pub(super) async fn orderer_of_item(
  client: &JobClient,
  item: i64,
  mut stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<Orderer, ()> {
  let mut met = Vec::new();
  let mut next = Some(item);
  let mut own = Orderer::default();

  while let Some(id) = next.filter(|id| met.len() < MOST_RAISERS && !met.contains(id)) {
    met.push(id);

    let read = match until_answered("ask", stop.as_mut(), || client.item(id)).await {
      Ok(read) => read,
      Err(Halt::Answered(_)) => break,
      Err(Halt::Stopped) => return Err(()),
    };
    let told = Orderer {
      room: room_of(&read),
      voice: ordered_by(&read),
      asker: Asker::of(&read),
    };

    if id == item {
      own = told.clone();
    } else if !own.asker.named() {
      own.asker = told.asker;
    }

    if told.room.is_some() {
      return Ok(told);
    }

    next = read.raised_by;
  }

  Ok(own)
}

// The room a question already opened is told in: the one its scope names.
pub(super) fn told_room(question: &Question) -> Option<i64> {
  question.scope.as_deref().and_then(|scope| scope.parse::<i64>().ok())
}

// The supervisor a question about `item` is told to again, none where the question names no item or the item no
// supervisor. A failure where the run was told to stop.
pub(super) async fn told_voice(
  client: &JobClient,
  item: i64,
  stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<Option<String>, ()> {
  if item <= 0 {
    return Ok(None);
  }

  orderer_of_item(client, item, stop).await.map(|orderer| orderer.voice)
}
