//! What an item's events say of a change, the item an item was raised from, and the one act that rewrites an
//! item's own words, through the real server (docs/api.md, "Events", "Raised from an item" and Items,
//! "Its three texts").

use crate::support;
use crate::support::{AT_ONCE, moved, raised};

use bmo_job_client::{
  ApprovalGiven, ConversationRemoval, EventQuery, Item, ItemChange, ItemEvent, ItemQuery, ItemRewrite,
  ItemState, ItemsRelabel, JobClient, LeaseAsk, NewItem, NewReport, ReportKind, RunningWork, WaitQuery,
};

use support::{APPROVER, CALLER, CALLER_TOKEN, START, Service};

fn approval() -> ItemChange {
  ItemChange {
    approval: Some(ApprovalGiven::default()),
    ..ItemChange::default()
  }
}

/// A lease on the item `item_id` of `queue`, taken by `client`.
async fn leased(client: &JobClient, queue: &str, item_id: i64, ttl_ms: i64) -> bmo_job_client::Lease {
  let ask = LeaseAsk {
    queue_name: queue.to_owned(),
    holder_name: "taker".to_owned(),
    item_id: Some(item_id),
    ttl_ms,
    ..LeaseAsk::default()
  };
  client.take_lease(&ask, &AT_ONCE).await.expect("answered").expect("a lease")
}

/// Every event of `kind` about the item `item_id`, oldest first, as an item's event reads.
async fn told(service: &Service, kind: &str, item_id: i64) -> Vec<ItemEvent> {
  let query = EventQuery {
    kinds: Some(kind.to_owned()),
    limit: Some(500),
    ..EventQuery::default()
  };
  let events = service.client().events_page(&query).await.expect("read").items;
  events
    .into_iter()
    .filter(|event| event.item_id() == Some(item_id))
    .map(|event| serde_json::from_value(event.data.into()).expect("an item's event"))
    .collect()
}

/// The state each `item.changed` of the item left and who changed it, oldest first.
async fn changes(service: &Service, item_id: i64) -> Vec<(Option<ItemState>, ItemState, Option<String>)> {
  told(service, "item.changed", item_id)
    .await
    .into_iter()
    .map(|event| (event.previous_state, event.item.state, event.changed_by))
    .collect()
}

fn by(name: &str) -> Option<String> {
  Some(name.to_owned())
}

#[tokio::test]
async fn each_move_tells_the_state_it_left_and_the_caller_who_made_it() {
  let service = Service::start().await;
  let caller = service.client_with(CALLER_TOKEN);
  let shared = service.client();

  let item = caller.create_item(&raised("build", "parser")).await.expect("raised");
  let created = told(&service, "item.created", item.id).await;
  assert_eq!(created.len(), 1);
  assert_eq!((created[0].previous_state, created[0].changed_by.clone()), (None, by(CALLER)));
  assert_eq!(created[0].item, item);

  service.approver().change_item(item.id, &approval()).await.expect("opened");
  leased(&caller, "build", item.id, 60_000).await;
  let held = ItemChange {
    reason: Some("waits on a decision".to_owned()),
    ..moved(ItemState::Held)
  };
  caller.change_item(item.id, &held).await.expect("held");
  shared.change_item(item.id, &moved(ItemState::Open)).await.expect("open again");
  let retitled = ItemChange {
    title: Some("the parser".to_owned()),
    ..ItemChange::default()
  };
  caller.change_item(item.id, &retitled).await.expect("retitled");
  let lease = leased(&caller, "build", item.id, 60_000).await;
  service.approver().release_lease(lease.id).await.expect("given back");
  leased(&caller, "build", item.id, 60_000).await;
  let report = NewReport {
    kind: ReportKind::Final,
    body: "The work is done.".to_owned(),
    actor_name: "taker".to_owned(),
    labels: Default::default(),
  };
  caller.add_report(item.id, &report).await.expect("reported");
  caller.change_item(item.id, &moved(ItemState::Done)).await.expect("done");

  use ItemState::*;
  assert_eq!(
    changes(&service, item.id).await,
    [
      (Some(Draft), Open, by(APPROVER)),
      (Some(Open), Leased, by(CALLER)),
      (Some(Leased), Held, by(CALLER)),
      (Some(Held), Open, None),
      (None, Open, by(CALLER)),
      (Some(Open), Leased, by(CALLER)),
      (Some(Leased), Open, by(APPROVER)),
      (Some(Open), Leased, by(CALLER)),
      (Some(Leased), Done, by(CALLER)),
    ]
  );

  let dropped = service.open_item("build", "dropped").await;
  caller.change_item(dropped.id, &moved(Dropped)).await.expect("dropped");
  let merged = service.open_item("build", "merged").await;
  leased(&caller, "build", merged.id, 60_000).await;
  let merge = ItemChange {
    merged_into: Some(item.id),
    ..moved(Merged)
  };
  service.approver().change_item(merged.id, &merge).await.expect("merged");
  assert_eq!(changes(&service, dropped.id).await.last(), Some(&(Some(Open), Dropped, by(CALLER))));
  assert_eq!(changes(&service, merged.id).await.last(), Some(&(Some(Leased), Merged, by(APPROVER))));
}

#[tokio::test]
async fn an_approval_that_opens_a_draft_names_the_approver_and_a_recommendation_moves_nothing() {
  let service = Service::start().await;
  let item = service.client().create_item(&raised("build", "draft")).await.expect("raised");
  assert_eq!(
    told(&service, "item.created", item.id).await[0].changed_by,
    None,
    "the shared token is no caller"
  );

  service
    .client_with(CALLER_TOKEN)
    .change_item(item.id, &approval())
    .await
    .expect("recommended");
  service.approver().change_item(item.id, &approval()).await.expect("approved");
  assert_eq!(
    changes(&service, item.id).await,
    [
      (None, ItemState::Draft, by(CALLER)),
      (Some(ItemState::Draft), ItemState::Open, by(APPROVER))
    ]
  );
}

#[tokio::test]
async fn the_sweep_that_reopens_an_item_names_the_service() {
  let service = Service::start().await;
  let item = service.open_item("build", "run out").await;
  leased(&service.client_with(CALLER_TOKEN), "build", item.id, 1_000).await;
  service.pass(1_001).await;
  assert_eq!(
    changes(&service, item.id).await.last(),
    Some(&(Some(ItemState::Leased), ItemState::Open, by("bmo-job")))
  );
}

#[tokio::test]
async fn raised_by_is_kept_returned_filtered_and_refused_for_no_item() {
  let service = Service::start().await;
  let client = service.client();
  let parent = client.create_item(&raised("build", "parent")).await.expect("raised");
  let child = client
    .create_item(&NewItem {
      raised_by: Some(parent.id),
      ..raised("build", "child")
    })
    .await
    .expect("raised");
  client.create_item(&raised("build", "unrelated")).await.expect("raised");
  assert_eq!(child.raised_by, Some(parent.id));
  assert_eq!(parent.raised_by, None);
  assert_eq!(client.item(child.id).await.expect("read").raised_by, Some(parent.id));
  assert_eq!(told(&service, "item.created", child.id).await[0].item.raised_by, Some(parent.id));

  let from_parent = ItemQuery {
    raised_by: Some(parent.id),
    ..ItemQuery::default()
  };
  let listed = client.items(&from_parent).await.expect("listed").items;
  assert_eq!(listed.iter().map(|item| item.id).collect::<Vec<_>>(), [child.id]);

  let refused = client
    .create_item(&NewItem {
      raised_by: Some(parent.id + 100),
      ..raised("build", "orphan")
    })
    .await
    .expect_err("no such item");
  assert_eq!((refused.status(), refused.code()), (Some(422), Some("unknown-item")));

  let changed = service
    .raw(reqwest::Method::PATCH, &format!("/items/{}", child.id))
    .json(&serde_json::json!({ "raisedBy": null }))
    .send()
    .await
    .expect("answered");
  assert_eq!(changed.status(), 400, "raisedBy is fixed when the item is raised");
  assert_eq!(client.item(child.id).await.expect("read").raised_by, Some(parent.id));
}

#[tokio::test]
async fn a_raise_with_no_raised_by_takes_the_item_of_the_callers_one_lease() {
  let service = Service::start().await;
  let caller = service.client_with(CALLER_TOKEN);

  let none = caller.create_item(&raised("build", "with no lease")).await.expect("raised");
  assert_eq!(none.raised_by, None, "a caller holding no lease");

  let held = service.open_item("build", "held").await;
  leased(&caller, "build", held.id, 60_000).await;
  let follow_up = caller.create_item(&raised("build", "follow-up")).await.expect("raised");
  assert_eq!(follow_up.raised_by, Some(held.id), "a caller holding one lease");
  let named = caller
    .create_item(&NewItem {
      raised_by: Some(none.id),
      ..raised("build", "named")
    })
    .await
    .expect("raised");
  assert_eq!(named.raised_by, Some(none.id), "a raisedBy given is kept over the lease");
  let shared = service.client().create_item(&raised("build", "shared")).await.expect("raised");
  assert_eq!(shared.raised_by, None, "the shared token is no caller and holds no lease");
  let other = service.approver().create_item(&raised("build", "other")).await.expect("raised");
  assert_eq!(other.raised_by, None, "another caller holds none of this caller's leases");

  let second = service.open_item("build", "second").await;
  leased(&caller, "build", second.id, 60_000).await;
  let two = caller.create_item(&raised("build", "with two leases")).await.expect("raised");
  assert_eq!(two.raised_by, None, "a caller holding two leases");
}

/// An item the tests raise with its own background and conversation, so a rewrite has standing words to take out.
fn filed(queue: &str, title: &str) -> NewItem {
  NewItem {
    background: Some("the grounds as first read".to_owned()),
    conversation: vec![support::piece(Some(1), "owner", None, "asked at the start")],
    ..raised(queue, title)
  }
}

/// The item raised, opened and leased.
async fn working(service: &Service, client: &JobClient, title: &str) -> Item {
  let item = client.create_item(&filed("build", title)).await.expect("raised");
  let opened = service.approver().change_item(item.id, &approval()).await.expect("opened");
  leased(client, "build", opened.id, 60_000).await;

  client.item(opened.id).await.expect("read")
}

/// A rewrite writes the item's new own words, adds the conversation an instruction brought, and keeps the
/// background and goal it took out as one row no job is launched from (docs/api.md, Items, 「Its three texts」).
#[tokio::test]
async fn a_rewrite_writes_the_new_words_and_keeps_the_old_as_one_row() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&filed("build", "the row")).await.expect("raised");

  service.clock.advance(7);
  let rewritten = service
    .client_with(CALLER_TOKEN)
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "chat-agent".to_owned(),
        background: Some("the grounds as they now stand".to_owned()),
        goal: Some("the goal the instruction rewrote".to_owned()),
        found: None,
        conversation: vec![support::piece(Some(2), "owner", Some(START + 20), "one more condition")],
        removing: Vec::new(),
      },
    )
    .await
    .expect("rewritten");

  assert_eq!(rewritten.goal.as_deref(), Some("the goal the instruction rewrote"));
  assert_eq!(rewritten.background.as_deref(), Some("the grounds as they now stand"));
  assert_eq!(rewritten.brief, "", "a rewrite writes no brief");
  assert_eq!(rewritten.changed_at, START + 7);
  assert_eq!(
    rewritten.conversation,
    [
      support::entry(Some(1), "owner", START, "asked at the start"),
      support::entry(Some(2), "owner", START + 20, "one more condition"),
    ],
    "the pieces an instruction brought stand behind those that stood"
  );
  assert_eq!(rewritten.running_work, None, "an unleased item tells nothing of running work");

  let stood = client.rewrites(item.id, &WaitQuery::default()).await.expect("read").items;

  assert_eq!(stood.len(), 1, "one lot of words superseded: {stood:?}");
  assert_eq!(
    (
      stood[0].item_id,
      stood[0].background.as_str(),
      stood[0].goal.as_str(),
      stood[0].actor_name.as_str()
    ),
    (item.id, "the grounds as first read", "the goal of the row", "chat-agent")
  );
  assert_eq!(stood[0].at, START + 7);

  let told = changes(&service, item.id).await;

  assert_eq!(told.len(), 1, "a rewrite tells one item.changed");
  assert_eq!(told[0], (None, ItemState::Draft, Some(CALLER.to_owned())));
}

/// A rewrite that adds conversation pieces alone, or writes the same words again, supersedes nothing and leaves
/// no row behind: the rows are the words that went out of the item, not every write to it.
#[tokio::test]
async fn a_rewrite_that_supersedes_nothing_writes_no_row() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&filed("build", "the row")).await.expect("raised");

  client
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "chat-agent".to_owned(),
        conversation: vec![support::piece(None, "owner", None, "and again, later")],
        ..ItemRewrite::default()
      },
    )
    .await
    .expect("pieces added");
  let same = client
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "chat-agent".to_owned(),
        goal: Some("the goal of the row".to_owned()),
        background: Some("the grounds as first read".to_owned()),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect("the same words written again");

  assert_eq!(same.conversation.len(), 2, "the pieces stood behind the first");
  assert_eq!(same.goal.as_deref(), Some("the goal of the row"), "the goal says what it said");
  assert!(client.rewrites(item.id, &WaitQuery::default()).await.expect("read").items.is_empty());
}

fn removal(message_id: i64, at: Option<i64>) -> ConversationRemoval {
  ConversationRemoval { message_id, at }
}

/// An item whose conversation holds message 1 once and message 2 twice, as two rooms number their own.
fn mixed() -> NewItem {
  NewItem {
    conversation: vec![
      support::piece(Some(1), "owner", Some(START), "asked at the start"),
      support::piece(Some(2), "owner", Some(START + 10), "one more condition"),
      support::piece(Some(2), "passer-by", Some(START + 20), "hello"),
    ],
    ..raised("build", "the row")
  }
}

#[tokio::test]
async fn a_rewrite_takes_out_the_entries_named_and_keeps_them_nowhere() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&mixed()).await.expect("raised");
  let taken = |removing| ItemRewrite {
    actor_name: "chat-agent".to_owned(),
    removing,
    ..ItemRewrite::default()
  };

  let without_one = client
    .rewrite_item(item.id, &taken(vec![removal(2, Some(START + 20))]))
    .await
    .expect("taken out");

  assert_eq!(
    without_one.conversation,
    [
      support::entry(Some(1), "owner", START, "asked at the start"),
      support::entry(Some(2), "owner", START + 10, "one more condition"),
    ]
  );
  assert_eq!(without_one.goal, item.goal);
  assert!(client.rewrites(item.id, &WaitQuery::default()).await.expect("read").items.is_empty());

  let replaced = client
    .rewrite_item(
      item.id,
      &ItemRewrite {
        conversation: vec![support::piece(Some(2), "owner", Some(START + 30), "said again")],
        ..taken(vec![removal(2, None)])
      },
    )
    .await
    .expect("taken out and added");

  assert_eq!(
    replaced.conversation,
    [
      support::entry(Some(1), "owner", START, "asked at the start"),
      support::entry(Some(2), "owner", START + 30, "said again"),
    ]
  );
}

#[tokio::test]
async fn a_removal_that_names_no_one_entry_is_refused_and_changes_nothing() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&mixed()).await.expect("raised");

  for (named, says) in [
    (removal(9, None), "no message 9".to_owned()),
    (removal(1, Some(START + 10)), "no message 1".to_owned()),
    (removal(2, None), format!("owner at {}, passer-by at {}", START + 10, START + 20)),
  ] {
    let refused = client
      .rewrite_item(
        item.id,
        &ItemRewrite {
          actor_name: "chat-agent".to_owned(),
          goal: Some("words that must not land".to_owned()),
          removing: vec![removal(1, None), named],
          ..ItemRewrite::default()
        },
      )
      .await
      .expect_err("no one entry named");

    assert_eq!((refused.status(), refused.code()), (Some(400), Some("bad-request")));
    assert!(refused.to_string().contains(&says), "{refused}");
  }

  let stood = client.item(item.id).await.expect("read");

  assert_eq!(stood.conversation, item.conversation);
  assert_eq!(stood.goal, item.goal);
}

/// A rewrite of an item under way writes its words and stops nothing: the stage under way runs to its end.
#[tokio::test]
async fn a_rewrite_of_an_item_under_way_writes_its_words_and_stops_nothing() {
  let service = Service::start().await;
  let client = service.client();
  let item = working(&service, &client, "a stage under way").await;

  let rewritten = service
    .supervisor()
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "lead".to_owned(),
        goal: Some("the goal as the instruction left it".to_owned()),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect("rewritten");

  assert_eq!(rewritten.goal.as_deref(), Some("the goal as the instruction left it"));
  assert_eq!(
    rewritten.running_work,
    Some(RunningWork::RunToEnd),
    "the words reach the item, and the stage under way runs to its end"
  );
}

/// A rewrite needs a word of the item's own.
#[tokio::test]
async fn a_rewrite_without_its_own_words_is_refused() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&raised("build", "the row")).await.expect("raised");
  let refused = client
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "chat-agent".to_owned(),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect_err("a rewrite writes the item's words");

  assert_eq!((refused.status(), refused.code()), (Some(400), Some("bad-request")));
}

/// An ended item says what it says: no rewrite reaches it.
#[tokio::test]
async fn a_rewrite_of_an_ended_item_is_refused() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&raised("build", "the row")).await.expect("raised");

  client
    .change_item(
      item.id,
      &ItemChange {
        state: Some(ItemState::Dropped),
        ..ItemChange::default()
      },
    )
    .await
    .expect("dropped");

  let refused = client
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "chat-agent".to_owned(),
        goal: Some("words after the end".to_owned()),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect_err("an ended item is not rewritten");

  assert_eq!((refused.status(), refused.code()), (Some(409), Some("conflict")));
  assert_eq!(client.item(item.id).await.expect("read").goal.as_deref(), Some("the goal of the row"));
}

/// A change of an item names none of its own texts: they move only with a rewrite, whose refusal says so and
/// changes nothing.
#[tokio::test]
async fn a_change_of_an_item_names_no_text_of_its_own() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&filed("build", "the row")).await.expect("raised");

  for field in ["goal", "background", "conversation"] {
    let words = if field == "conversation" {
      serde_json::json!([{ "speakerName": "owner", "text": "one more condition" }])
    } else {
      serde_json::json!("new words")
    };
    let answer = service
      .raw(reqwest::Method::PATCH, &format!("/items/{}", item.id))
      .json(&serde_json::json!({ field: words }))
      .send()
      .await
      .expect("asked");

    assert_eq!(answer.status(), 400, "{field} is a rewrite's");
    let refused: serde_json::Value = answer.json().await.expect("a refusal");

    assert_eq!(refused["code"], "bad-request");
    assert!(
      refused["next"].as_str().is_some_and(|next| next.contains("rewrites")),
      "the refusal names the rewrite: {refused}"
    );
  }

  let stood = client.item(item.id).await.expect("read");

  assert_eq!(stood.goal.as_deref(), Some("the goal of the row"));
  assert_eq!(stood.background.as_deref(), Some("the grounds as first read"));
  assert_eq!(stood.conversation.len(), 1);
  assert!(client.rewrites(item.id, &WaitQuery::default()).await.expect("read").items.is_empty());
}

/// No lease holds an item's own words fixed: a lease naming one of them is refused, and a rewrite of a leased
/// item goes in on the lease that stands.
#[tokio::test]
async fn no_lease_holds_an_item_s_own_words_fixed() {
  let service = Service::start().await;
  let item = service.open_item("build", "the row").await;
  let asked = |field: &str| {
    serde_json::json!({
      "queueName": "build",
      "holderName": "taker",
      "itemId": item.id,
      "ttlMs": 60_000,
      "frozen": { "fields": [field], "labels": [], "reason": "what the run read" }
    })
  };

  for field in ["goal", "background", "conversation"] {
    let answer = service
      .raw(reqwest::Method::POST, "/leases")
      .json(&asked(field))
      .send()
      .await
      .expect("asked");

    assert_eq!(answer.status(), 400, "a lease holds no {field}");
  }

  let stood = service
    .raw(reqwest::Method::POST, "/leases")
    .json(&asked("title"))
    .send()
    .await
    .expect("asked");

  assert_eq!(stood.status(), 201, "an ordinary field is still freezable");
}

// The waiting reason an item carries from the event that put it in the queue (docs/api.md, "Its waiting
// reason"): every road that opens an item keeps a reason on it in the same change, and a change of labels
// that would leave an item standing in the queue without one is refused.

#[tokio::test]
async fn an_approval_that_opens_a_draft_writes_approved_as_its_waiting_reason() {
  use std::collections::BTreeMap;

  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&raised("build", "the row")).await.expect("raised");

  assert_eq!(item.state, ItemState::Draft);
  assert_eq!(item.labels.get("wait-reason"), None, "a draft waits on no queue reason");

  let opened = service.approver().change_item(item.id, &approval()).await.expect("approved");

  assert_eq!(opened.state, ItemState::Open);
  assert_eq!(opened.labels.get("wait-reason").map(String::as_str), Some("approved"));

  // The approval writes over the reason an earlier event left: a custom reason gives way to it when the
  // approval opens the item again.
  let relabeled = client
    .relabel_items(&ItemsRelabel {
      ids: vec![opened.id],
      labels: BTreeMap::from([("wait-reason".to_owned(), Some("custom".to_owned()))]),
    })
    .await
    .expect("relabeled");

  assert_eq!(
    relabeled
      .changed
      .first()
      .and_then(|one| one.labels.get("wait-reason"))
      .map(String::as_str),
    Some("custom")
  );

  let withdrawn = client.change_item(opened.id, &moved(ItemState::Draft)).await.expect("withdrawn");

  assert_eq!(withdrawn.state, ItemState::Draft);

  let again = service.approver().change_item(opened.id, &approval()).await.expect("approved again");

  assert_eq!(
    again.labels.get("wait-reason").map(String::as_str),
    Some("approved"),
    "the approval that opened it writes its reason over the earlier one"
  );
}

#[tokio::test]
async fn a_hold_taken_off_writes_hold_released_as_its_waiting_reason() {
  use std::collections::BTreeMap;

  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "held then released").await;
  let held = client
    .change_item(
      item.id,
      &ItemChange {
        state: Some(ItemState::Held),
        reason: Some("not this week".to_owned()),
        ..ItemChange::default()
      },
    )
    .await
    .expect("held");

  assert_eq!(held.state, ItemState::Held);

  let released = client.change_item(item.id, &moved(ItemState::Open)).await.expect("opened again");

  assert_eq!(released.state, ItemState::Open);
  assert_eq!(
    released.labels.get("wait-reason").map(String::as_str),
    Some("hold-released"),
    "the taking off of the hold writes its reason on the item"
  );

  // A change carrying its own reason keeps the reason it carries.
  client
    .change_item(
      item.id,
      &ItemChange {
        state: Some(ItemState::Held),
        reason: Some("still not this week".to_owned()),
        ..ItemChange::default()
      },
    )
    .await
    .expect("held again");

  let told = client
    .change_item(
      item.id,
      &ItemChange {
        state: Some(ItemState::Open),
        labels: Some(BTreeMap::from([("wait-reason".to_owned(), "released by hand".to_owned())])),
        ..ItemChange::default()
      },
    )
    .await
    .expect("opened again");

  assert_eq!(told.labels.get("wait-reason").map(String::as_str), Some("released by hand"));
}

#[tokio::test]
async fn a_replacement_of_labels_keeps_the_reason_and_a_merge_taking_it_off_is_refused() {
  use std::collections::BTreeMap;

  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "the standing row").await;

  // A replacement of the item's labels that names no reason keeps the reason the item stands on.
  let replaced = client
    .change_item(
      item.id,
      &ItemChange {
        labels: Some(BTreeMap::from([("lane".to_owned(), "todo".to_owned())])),
        ..ItemChange::default()
      },
    )
    .await
    .expect("changed");

  assert_eq!(replaced.labels.get("lane").map(String::as_str), Some("todo"));
  assert_eq!(
    replaced.labels.get("wait-reason").map(String::as_str),
    Some("approved"),
    "the replacement names no reason, so the reason the item stands on is kept"
  );

  // A merge that takes the reason off an item standing in the queue is refused for that item, and it stands.
  let merged = client
    .relabel_items(&ItemsRelabel {
      ids: vec![item.id],
      labels: BTreeMap::from([("wait-reason".to_owned(), None)]),
    })
    .await
    .expect("answered");

  assert!(merged.changed.is_empty());

  let one = merged.refused.first().expect("a refused entry");

  assert_eq!((one.item_id, one.code.as_str()), (item.id, "reason_required"));

  let stood = client.item(item.id).await.expect("read");

  assert_eq!(
    stood.labels.get("wait-reason").map(String::as_str),
    Some("approved"),
    "the refused merge left the item as it stood"
  );
}

/// What was found of the work before it was raised is the item's own words too: raised with it, read back with it,
/// and rewritten as the background is, the words a rewrite takes out kept on its row (docs/api.md, Items,
/// 「Its texts」).
#[tokio::test]
async fn what_was_found_is_raised_read_and_rewritten_as_the_item_s_own_words() {
  let service = Service::start().await;
  let client = service.client();
  let raised = client
    .create_item(&NewItem {
      found: Some("the guard reads the old field at src/guard.rs:40".to_owned()),
      ..filed("build", "the found row")
    })
    .await
    .expect("raised");

  assert_eq!(raised.found.as_deref(), Some("the guard reads the old field at src/guard.rs:40"));
  assert_eq!(
    client.item(raised.id).await.expect("read").found.as_deref(),
    Some("the guard reads the old field at src/guard.rs:40")
  );

  let rewritten = service
    .client_with(CALLER_TOKEN)
    .rewrite_item(
      raised.id,
      &ItemRewrite {
        actor_name: "chat-agent".to_owned(),
        found: Some("the guard and its test both read the old field".to_owned()),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect("rewritten");

  assert_eq!(rewritten.found.as_deref(), Some("the guard and its test both read the old field"));
  assert_eq!(
    rewritten.background.as_deref(),
    Some("the grounds as first read"),
    "the background stands"
  );

  let stood = client.rewrites(raised.id, &WaitQuery::default()).await.expect("read").items;

  assert_eq!(stood.len(), 1, "{stood:?}");
  assert_eq!(
    stood[0].found, "the guard reads the old field at src/guard.rs:40",
    "the found it took out is kept"
  );

  let blank = service
    .client_with(CALLER_TOKEN)
    .rewrite_item(
      raised.id,
      &ItemRewrite {
        actor_name: "chat-agent".to_owned(),
        found: Some("  ".to_owned()),
        ..ItemRewrite::default()
      },
    )
    .await;

  assert!(blank.is_err(), "a blank found is refused as a blank background is");
}

fn held_by_owner(reason: &str, given: Option<bool>) -> ItemChange {
  ItemChange {
    state: Some(ItemState::Held),
    reason: Some(reason.to_owned()),
    held_by_owner: given,
    ..ItemChange::default()
  }
}

fn mark_of(item: &Item) -> Option<&str> {
  item.labels.get("held-by-owner").map(String::as_str)
}

#[tokio::test]
async fn a_hold_given_on_a_direct_instruction_keeps_its_moment_as_a_label_until_the_item_leaves_held() {
  use std::collections::BTreeMap;

  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "held on an instruction").await;
  let held = client.change_item(item.id, &held_by_owner("not now", Some(true))).await.expect("held");
  let at = held.hold.as_ref().expect("a hold").at;

  assert_eq!(
    mark_of(&held),
    Some(at.to_string().as_str()),
    "the label carries the moment of the hold"
  );

  // A replacement of the labels in a hold keeps the mark.
  let replaced = client
    .change_item(
      item.id,
      &ItemChange {
        labels: Some(BTreeMap::from([("lane".to_owned(), "todo".to_owned())])),
        ..ItemChange::default()
      },
    )
    .await
    .expect("replaced");

  assert_eq!(replaced.labels.get("lane").map(String::as_str), Some("todo"));
  assert_eq!(mark_of(&replaced), Some(at.to_string().as_str()), "the replacement leaves the mark");

  // Opening the item drops the mark, even where the change sends the old value back.
  let opened = client
    .change_item(
      item.id,
      &ItemChange {
        state: Some(ItemState::Open),
        labels: Some(BTreeMap::from([("held-by-owner".to_owned(), at.to_string())])),
        ..ItemChange::default()
      },
    )
    .await
    .expect("opened");

  assert_eq!(mark_of(&opened), None, "the mark falls off with the hold");

  // A hold that says nothing of it carries no mark.
  let again = client.change_item(item.id, &held_by_owner("again", None)).await.expect("held again");

  assert_eq!(mark_of(&again), None);

  // False on a new hold carries none either.
  client.change_item(item.id, &moved(ItemState::Open)).await.expect("opened");

  let falsely = client.change_item(item.id, &held_by_owner("third", Some(false))).await.expect("held");

  assert_eq!(mark_of(&falsely), None);
}

#[tokio::test]
async fn an_item_standing_held_is_marked_and_unmarked_without_a_new_hold() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "marked later").await;
  let held = client.change_item(item.id, &held_by_owner("waiting", None)).await.expect("held");
  let at = held.hold.as_ref().expect("a hold").at;
  let marked = client
    .change_item(
      item.id,
      &ItemChange {
        held_by_owner: Some(true),
        ..ItemChange::default()
      },
    )
    .await
    .expect("marked");

  assert_eq!(
    mark_of(&marked),
    Some(at.to_string().as_str()),
    "the mark takes the moment the hold has"
  );
  assert_eq!(marked.hold.as_ref().map(|hold| hold.at), Some(at), "the hold stays as it was");

  let unmarked = client
    .change_item(
      item.id,
      &ItemChange {
        held_by_owner: Some(false),
        ..ItemChange::default()
      },
    )
    .await
    .expect("unmarked");

  assert_eq!(mark_of(&unmarked), None);
}

#[tokio::test]
async fn a_mark_on_a_change_that_holds_nothing_is_refused() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "not held").await;
  let marking = ItemChange {
    held_by_owner: Some(true),
    ..ItemChange::default()
  };
  let refused = client.change_item(item.id, &marking).await.expect_err("refused");

  assert_eq!(refused.code(), Some("bad-request"));

  let opening = ItemChange {
    state: Some(ItemState::Open),
    held_by_owner: Some(true),
    ..ItemChange::default()
  };
  let refused = client.change_item(item.id, &opening).await.expect_err("refused");

  assert_eq!(refused.code(), Some("bad-request"));
  assert_eq!(mark_of(&client.item(item.id).await.expect("read")), None);
}

#[tokio::test]
async fn a_dropped_or_merged_item_carries_no_mark() {
  let service = Service::start().await;
  let client = service.client();
  let dropped = service.open_item("build", "dropped while held").await;
  let merged = service.open_item("build", "merged while held").await;
  let into = service.open_item("build", "the one it goes into").await;

  for item in [&dropped, &merged] {
    let held = client.change_item(item.id, &held_by_owner("marked", Some(true))).await.expect("held");

    assert!(mark_of(&held).is_some());
  }

  let gone = client.change_item(dropped.id, &moved(ItemState::Dropped)).await.expect("dropped");
  let joined = client
    .change_item(
      merged.id,
      &ItemChange {
        state: Some(ItemState::Merged),
        merged_into: Some(into.id),
        ..ItemChange::default()
      },
    )
    .await
    .expect("merged");

  assert_eq!((mark_of(&gone), mark_of(&joined)), (None, None));
}
