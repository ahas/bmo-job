//! What a hold waits for, through the real server (docs/api.md, Items, "What a hold waits for"): kept on the hold
//! as it is given, settled in the change of the item waited on, `live` only once nothing of that item is left to
//! go live, unreachable once it is dropped or merged, and `item.wait-ended` told once, the moment the last moment
//! ends; a wait that could never be met refused.

use crate::support;

use bmo_job_client::{
  ClientFailure, CloseMove, ClosePhase, ClosesMove, EventQuery, HoldUntil, HoldWait, HoldWaitGiven, Item,
  ItemChange, ItemState, JobClient, LeaseAsk, LeaseWait, NewReport, ReportKind, WaitOutcome,
};

use support::{START, Service};

fn held_until(reason: &str, waits: &[(i64, HoldUntil)]) -> ItemChange {
  ItemChange {
    state: Some(ItemState::Held),
    reason: Some(reason.to_owned()),
    waits_for: Some(
      waits
        .iter()
        .map(|(item, until)| HoldWaitGiven {
          item: *item,
          until: *until,
        })
        .collect(),
    ),
    ..ItemChange::default()
  }
}

fn moved(state: ItemState) -> ItemChange {
  ItemChange {
    state: Some(state),
    ..ItemChange::default()
  }
}

fn waiting(item: i64, until: HoldUntil) -> HoldWait {
  HoldWait {
    item,
    until,
    outcome: None,
    ended_at: None,
  }
}

fn ended(item: i64, until: HoldUntil, outcome: WaitOutcome, at: i64) -> HoldWait {
  HoldWait {
    item,
    until,
    outcome: Some(outcome),
    ended_at: Some(at),
  }
}

/// The moments `item`'s hold waits for, as the service reads them now.
async fn waits_of(client: &JobClient, item: i64) -> Vec<HoldWait> {
  client.item(item).await.expect("read").hold.expect("held").waits_for
}

/// The items `item.wait-ended` has been told of, in order.
async fn wait_ended(client: &JobClient) -> Vec<i64> {
  let query = EventQuery {
    kinds: Some("item.wait-ended".into()),
    ..EventQuery::default()
  };

  client
    .events_page(&query)
    .await
    .expect("read")
    .items
    .iter()
    .filter_map(|event| event.item_id())
    .collect()
}

/// The only open item of `queue` leased, its final report written and moved to done.
async fn finish(client: &JobClient, queue: &str, item: i64) -> Item {
  let ask = LeaseAsk {
    queue_name: queue.to_owned(),
    holder_name: "taker".to_owned(),
    ttl_ms: 60_000,
    ..LeaseAsk::default()
  };

  client.take_lease(&ask, &LeaseWait::default()).await.expect("taken").expect("a lease");
  client
    .add_report(
      item,
      &NewReport {
        kind: ReportKind::Final,
        body: "The work is done.".to_owned(),
        actor_name: "taker".to_owned(),
        labels: Default::default(),
      },
    )
    .await
    .expect("the report is written");

  client.change_item(item, &moved(ItemState::Done)).await.expect("done")
}

async fn close_moved(client: &JobClient, item: i64, phase: Option<ClosePhase>, commit: Option<&str>) {
  client
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![CloseMove {
          repository: Some("web".to_owned()),
          phase,
          commit: commit.map(str::to_owned),
        }],
      },
    )
    .await
    .expect("the move lands");
}

fn code_of(failure: &ClientFailure) -> (Option<u16>, Option<&str>) {
  (failure.status(), failure.code())
}

#[tokio::test]
async fn a_hold_is_told_the_moment_the_last_moment_it_waits_for_comes_and_live_waits_for_the_deployment() {
  let service = Service::start().await;
  let client = service.client();
  let review = service.supervisor();
  let first = service.open_item("first", "the parser").await;
  let deployed = service.open_item("second", "the deploy").await;
  let held = service.open_item("build", "after both").await;

  let change = held_until(
    "waits on the parser and the deploy",
    &[(first.id, HoldUntil::Done), (deployed.id, HoldUntil::Live)],
  );
  let hold = client.change_item(held.id, &change).await.expect("held").hold.expect("a hold");

  assert_eq!(hold.reason, "waits on the parser and the deploy");
  assert_eq!(
    hold.waits_for,
    vec![waiting(first.id, HoldUntil::Done), waiting(deployed.id, HoldUntil::Live)]
  );

  service.clock.advance(10);
  finish(&client, "first", first.id).await;

  assert_eq!(
    waits_of(&client, held.id).await,
    vec![
      ended(first.id, HoldUntil::Done, WaitOutcome::Met, START + 10),
      waiting(deployed.id, HoldUntil::Live)
    ]
  );
  assert_eq!(wait_ended(&client).await, Vec::<i64>::new(), "one moment is still to come");

  // Done with its commit merged and waiting for the batch deployment is not live yet.
  close_moved(&review, deployed.id, Some(ClosePhase::Open), Some("aaa1")).await;
  close_moved(&client, deployed.id, Some(ClosePhase::WaitingBatch), Some("aaa1")).await;
  service.clock.advance(10);
  finish(&client, "second", deployed.id).await;

  assert_eq!(waits_of(&client, held.id).await[1], waiting(deployed.id, HoldUntil::Live));
  assert_eq!(wait_ended(&client).await, Vec::<i64>::new(), "its commit still waits to go live");

  // The deployment takes the waiting entry back: the last moment came, and the held item is told once.
  service.clock.advance(10);
  close_moved(&review, deployed.id, None, None).await;

  let read = client.item(held.id).await.expect("read");

  assert_eq!(read.state, ItemState::Held, "the hold stays until somebody takes it off");
  assert_eq!(
    read.hold.expect("held").waits_for[1],
    ended(deployed.id, HoldUntil::Live, WaitOutcome::Met, START + 30)
  );
  assert_eq!(wait_ended(&client).await, vec![held.id]);
}

#[tokio::test]
async fn a_moment_that_can_no_longer_come_ends_the_wait_as_unreachable() {
  let service = Service::start().await;
  let client = service.client();
  let waited = service.open_item("first", "the vendor's answer").await;
  let held = service.open_item("build", "after the answer").await;

  client
    .change_item(held.id, &held_until("waits on the answer", &[(waited.id, HoldUntil::Done)]))
    .await
    .expect("held");
  service.clock.advance(5);
  client.change_item(waited.id, &moved(ItemState::Dropped)).await.expect("dropped");

  assert_eq!(
    waits_of(&client, held.id).await,
    vec![ended(waited.id, HoldUntil::Done, WaitOutcome::Unreachable, START + 5)]
  );
  assert_eq!(wait_ended(&client).await, vec![held.id]);
}

#[tokio::test]
async fn a_wait_that_could_never_be_met_or_has_no_hold_to_stand_on_is_refused() {
  let service = Service::start().await;
  let client = service.client();
  let waited = service.open_item("first", "waited").await;
  let done = service.open_item("second", "already done").await;
  let held = service.open_item("build", "held").await;

  finish(&client, "second", done.id).await;

  let refusals = [
    (held_until("on itself", &[(held.id, HoldUntil::Done)]), (Some(400), Some("bad-request"))),
    (
      held_until("twice", &[(waited.id, HoldUntil::Done), (waited.id, HoldUntil::Live)]),
      (Some(400), Some("bad-request")),
    ),
    (held_until("on nothing", &[(99_999, HoldUntil::Done)]), (None, Some("unknown-item"))),
    (held_until("already come", &[(done.id, HoldUntil::Done)]), (Some(409), Some("conflict"))),
    (
      ItemChange {
        waits_for: Some(vec![HoldWaitGiven {
          item: waited.id,
          until: HoldUntil::Done,
        }]),
        ..ItemChange::default()
      },
      (Some(400), Some("bad-request")),
    ),
  ];

  for (change, (status, code)) in refusals {
    let refused = client.change_item(held.id, &change).await.expect_err("refused");

    assert_eq!(refused.code(), code, "{change:?}");
    if status.is_some() {
      assert_eq!(code_of(&refused), (status, code), "{change:?}");
    }
  }

  assert_eq!(client.item(held.id).await.expect("read").state, ItemState::Open, "nothing was held");

  // An item standing held takes a new set of waits, which replaces the old.
  client
    .change_item(held.id, &held_until("waits on the first", &[(waited.id, HoldUntil::Done)]))
    .await
    .expect("held");
  let other = service.open_item("third", "another").await;
  let replaced = ItemChange {
    waits_for: Some(vec![HoldWaitGiven {
      item: other.id,
      until: HoldUntil::Live,
    }]),
    ..ItemChange::default()
  };
  let read = client.change_item(held.id, &replaced).await.expect("replaced").hold.expect("held");

  assert_eq!(
    (read.reason.as_str(), read.waits_for),
    ("waits on the first", vec![waiting(other.id, HoldUntil::Live)])
  );
}
