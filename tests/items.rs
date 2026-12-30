//! Items through the real server: raised as drafts, opened by an approval, moved by the moves allowed, and
//! listed in queue order (docs/api.md, "Items").

use crate::support;
use crate::support::{build_item, moved, raised};

use std::collections::BTreeMap;

use bmo_job_client::{
  ApprovalGiven, ApprovalKind, EndedItems, EndedItemsQuery, EventQuery, Item, ItemChange, ItemEvent,
  ItemHold, ItemQuery, ItemState, JobClient, LeaseAsk, LeaseWait, NewItem, NewReport, NoticesOff,
  NoticesOffGiven, PageQuery, ReportKind,
};

use support::{APPROVER, CALLER, CALLER_TOKEN, START, Service};

fn held_for(reason: &str) -> ItemChange {
  ItemChange {
    reason: Some(reason.to_owned()),
    ..moved(ItemState::Held)
  }
}

fn notices_off(reason: &str) -> ItemChange {
  ItemChange {
    notices_off: Some(Some(NoticesOffGiven {
      reason: reason.to_owned(),
    })),
    ..ItemChange::default()
  }
}

#[tokio::test]
async fn an_item_is_raised_as_a_draft_and_opened_by_an_approval() {
  let service = Service::start().await;
  let client = service.client();
  let mut new = raised("build", "write the parser");
  new.requester_name = Some("asker".to_owned());
  new.scope = Some("project-7".to_owned());
  new.labels = BTreeMap::from([("area".to_owned(), "parsing".to_owned())]);
  let item = client.create_item(&new).await.expect("raised");
  assert_eq!(item.state, ItemState::Draft);
  assert_eq!((item.position, item.priority), (1, 0));
  assert_eq!(item.created_at, START);
  assert_eq!(item.requester_name.as_deref(), Some("asker"));

  let refused = client
    .change_item(item.id, &moved(ItemState::Open))
    .await
    .expect_err("a draft opens with an approval");
  assert_eq!((refused.status(), refused.code()), (Some(409), Some("conflict")));

  service.clock.advance(5);
  let approval = ItemChange {
    approval: Some(ApprovalGiven::default()),
    ..ItemChange::default()
  };
  let opened = service.approver().change_item(item.id, &approval).await.expect("approved");
  assert_eq!(opened.state, ItemState::Open);
  assert_eq!(opened.approvals.len(), 1);
  assert_eq!(opened.approvals[0].at, START + 5);
  assert_eq!(opened.approvals[0].kind, ApprovalKind::Approval);
  assert_eq!(opened.approvals[0].caller_name.as_deref(), Some(APPROVER));

  let again = service.approver().change_item(item.id, &approval).await.expect("approved again");
  assert_eq!((again.state, again.approvals.len()), (ItemState::Open, 2));
}

/// An item is raised with its own three texts, answered whole, and no brief: the conversation stands in the
/// order its pieces were given, each timed as it said or at the raise, and an item raised with none carries an
/// empty one (docs/api.md, Items, 「Its three texts」).
#[tokio::test]
async fn an_item_is_raised_with_its_conversation_background_and_goal() {
  let service = Service::start().await;
  let client = service.client();
  let new = NewItem {
    title: "let the queue read held items".to_owned(),
    goal: "The board lists held items under held: true.".to_owned(),
    background: Some("The owner found two rows missing from the filter.".to_owned()),
    conversation: vec![
      support::piece(Some(11), "owner", Some(START + 40), "the first lot, said earlier"),
      support::piece(None, "owner", None, "and one more just now"),
    ],
    queue_name: "build".to_owned(),
    ..NewItem::default()
  };
  let item = client.create_item(&new).await.expect("raised");

  assert_eq!(item.brief, "", "a raised item writes no brief");
  assert_eq!(item.goal.as_deref(), Some("The board lists held items under held: true."));
  assert_eq!(item.background.as_deref(), Some("The owner found two rows missing from the filter."));
  assert_eq!(
    item.conversation,
    [
      support::entry(Some(11), "owner", START + 40, "the first lot, said earlier"),
      support::entry(None, "owner", START, "and one more just now"),
    ]
  );

  let plain = service
    .raw(reqwest::Method::GET, &format!("/items/{}", item.id))
    .send()
    .await
    .expect("asked")
    .json::<serde_json::Value>()
    .await
    .expect("an item");

  assert_eq!(plain["goal"], "The board lists held items under held: true.");
  assert_eq!(plain["conversation"].as_array().expect("a list").len(), 2);
  assert!(
    plain.get("rewrites").is_none(),
    "the words a rewrite took out ride on no read of the item"
  );
}

/// A raise naming a `brief` is refused with the goal's name, and nothing is filed: an item's own words are three
/// and nothing writes a fourth (docs/api.md, Items, 「Its three texts」).
#[tokio::test]
async fn a_raise_naming_a_brief_is_refused_with_the_goal_named() {
  let service = Service::start().await;
  let before = service.client().items(&ItemQuery::default()).await.expect("read").items.len();
  let answer = service
    .raw(reqwest::Method::POST, "/items")
    .json(&serde_json::json!({
      "title": "one long text",
      "brief": "what the work is, why it stands and what to do, glued into one",
      "queueName": "build"
    }))
    .send()
    .await
    .expect("asked");

  assert_eq!(answer.status(), 400);
  let refused: serde_json::Value = answer.json().await.expect("a refusal");

  assert_eq!(refused["code"], "bad-request");
  assert!(
    refused["error"].as_str().is_some_and(|error| error.contains("goal")),
    "the refusal names the field the words belong in: {refused}"
  );

  // A caller that has taken the goal and still sends the old field is told the same, with the step to take.
  let both = service
    .raw(reqwest::Method::POST, "/items")
    .json(&serde_json::json!({
      "title": "one long text",
      "goal": "what the work is to reach",
      "brief": "what the work is, why it stands and what to do, glued into one",
      "queueName": "build"
    }))
    .send()
    .await
    .expect("asked");

  assert_eq!(both.status(), 400);
  let refused: serde_json::Value = both.json().await.expect("a refusal");

  assert_eq!(refused["code"], "bad-request");
  assert!(
    refused["next"].as_str().is_some_and(|next| next.contains("goal")),
    "the refusal says where the words go: {refused}"
  );

  let after = service.client().items(&ItemQuery::default()).await.expect("read").items;

  assert_eq!(after.len(), before, "nothing is filed");
}

/// A raise with an empty goal is refused: the goal is the one text every item must carry.
#[tokio::test]
async fn a_raise_without_a_goal_is_refused() {
  let service = Service::start().await;
  let refused = service
    .client()
    .create_item(&NewItem {
      title: "no words to work to".to_owned(),
      goal: "   ".to_owned(),
      queue_name: "build".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect_err("an empty goal files nothing");

  assert_eq!((refused.status(), refused.code()), (Some(400), Some("bad-request")));
  let answer = refused.refusal().expect("a refusal");

  assert!(answer.error.contains("goal"), "the refusal names the field: {}", answer.error);
}

/// `q` finds an item by words of its goal, which is where an item raised now keeps its own words.
#[tokio::test]
async fn words_find_an_item_by_its_goal() {
  let service = Service::start().await;
  let client = service.client();
  client
    .create_item(&NewItem {
      title: "one row".to_owned(),
      goal: "The board shows the held lane plainly.".to_owned(),
      queue_name: "build".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect("raised");
  let other = client.create_item(&raised("build", "another row")).await.expect("raised");

  let found = client
    .items(&ItemQuery {
      q: Some("plainly".to_owned()),
      ..ItemQuery::default()
    })
    .await
    .expect("read")
    .items;

  assert_eq!(found.len(), 1, "the goal is searched: {found:?}");
  assert_eq!(found[0].title, "one row");
  assert_eq!(other.title, "another row", "the other row holds no such word");

  let bybrief = service
    .raw(reqwest::Method::GET, "/items?q=brief")
    .send()
    .await
    .expect("asked")
    .json::<serde_json::Value>()
    .await
    .expect("a page");

  assert_eq!(bybrief["items"].as_array().expect("a list").len(), 0, "no item here holds a brief");
}

#[tokio::test]
async fn a_callers_approval_that_is_no_approvers_is_a_recommendation_and_leaves_the_draft() {
  let service = Service::start().await;
  let item = service.client().create_item(&raised("build", "recommended")).await.expect("raised");
  let approval = ItemChange {
    approval: Some(ApprovalGiven::at(Some(START + 1))),
    ..ItemChange::default()
  };

  let caller = service.client_with(CALLER_TOKEN);
  let recommended = caller.change_item(item.id, &approval).await.expect("recorded");
  assert_eq!(recommended.state, ItemState::Draft);
  assert_eq!(recommended.approvals.len(), 1);
  assert_eq!(recommended.approvals[0].kind, ApprovalKind::Recommendation);
  assert_eq!(recommended.approvals[0].caller_name.as_deref(), Some(CALLER));
  assert_eq!(recommended.approvals[0].at, START + 1);

  let shared = service.client().change_item(item.id, &approval).await.expect("recorded");
  assert_eq!(shared.state, ItemState::Draft);
  assert_eq!(shared.approvals[1].kind, ApprovalKind::Recommendation);
  assert_eq!(shared.approvals[1].caller_name, None);

  let mut opening = approval.clone();
  opening.state = Some(ItemState::Open);
  let refused = caller.change_item(item.id, &opening).await.expect_err("a recommendation opens nothing");
  assert_eq!((refused.status(), refused.code()), (Some(409), Some("conflict")));
  let refused = caller
    .change_item(item.id, &moved(ItemState::Open))
    .await
    .expect_err("no approver's approval");
  assert_eq!((refused.status(), refused.code()), (Some(409), Some("conflict")));
  assert_eq!(service.client().item(item.id).await.expect("read").approvals.len(), 2);

  let opened = service.approver().change_item(item.id, &approval).await.expect("approved");
  assert_eq!(opened.state, ItemState::Open);
  let kinds: Vec<ApprovalKind> = opened.approvals.iter().map(|approval| approval.kind).collect();
  assert_eq!(
    kinds,
    [ApprovalKind::Recommendation, ApprovalKind::Recommendation, ApprovalKind::Approval]
  );
}

#[tokio::test]
async fn a_withdrawal_puts_an_approved_item_back_to_draft_and_is_refused_under_a_lease() {
  let service = Service::start().await;
  let client = service.client();
  let item = client.create_item(&raised("build", "withdrawn")).await.expect("raised");
  let approval = ItemChange {
    approval: Some(ApprovalGiven::default()),
    ..ItemChange::default()
  };
  let withdrawal = moved(ItemState::Draft);

  let refused = client.change_item(item.id, &withdrawal).await.expect_err("a draft holds no approval");
  assert_eq!((refused.status(), refused.code()), (Some(409), Some("conflict")));

  service
    .client_with(CALLER_TOKEN)
    .change_item(item.id, &approval)
    .await
    .expect("recommended");
  service.approver().change_item(item.id, &approval).await.expect("approved");
  let mut both = approval.clone();
  both.state = Some(ItemState::Draft);
  let refused = client
    .change_item(item.id, &both)
    .await
    .expect_err("an approval and its withdrawal at once");
  assert_eq!((refused.status(), refused.code()), (Some(400), Some("bad-request")));

  let drafted = client.change_item(item.id, &withdrawal).await.expect("withdrawn from open");
  assert_eq!(drafted.state, ItemState::Draft);
  let kinds: Vec<ApprovalKind> = drafted.approvals.iter().map(|approval| approval.kind).collect();
  assert_eq!(kinds, [ApprovalKind::Recommendation]);
  let refused = client
    .change_item(item.id, &moved(ItemState::Open))
    .await
    .expect_err("it waits for an approval");
  assert_eq!(refused.code(), Some("conflict"));

  service.approver().change_item(item.id, &approval).await.expect("approved again");
  client.change_item(item.id, &held_for("waits on a decision")).await.expect("held");
  let drafted = client.change_item(item.id, &withdrawal).await.expect("withdrawn from held");
  assert_eq!((drafted.state, drafted.hold.is_none()), (ItemState::Draft, true));

  service.approver().change_item(item.id, &approval).await.expect("approved for a lease");
  let ask = LeaseAsk {
    queue_name: "build".to_owned(),
    holder_name: "taker".to_owned(),
    ttl_ms: 60_000,
    ..LeaseAsk::default()
  };
  let lease = client.take_lease(&ask, &LeaseWait::default()).await.expect("taken").expect("a lease");
  let refused = client.change_item(item.id, &withdrawal).await.expect_err("the work is under way");
  let answer = refused.refusal().expect("a refusal");
  assert_eq!((refused.status(), answer.code.as_str()), (Some(409), "conflict"));
  assert!(answer.error.contains(&format!("lease {} held by taker", lease.id)), "{}", answer.error);
  assert!(answer.next.as_deref().is_some_and(|next| next.contains("hold the item")), "{answer:?}");
  let read = client.item(item.id).await.expect("read");
  assert_eq!((read.state, read.lease_id), (ItemState::Leased, Some(lease.id)));

  client.change_item(item.id, &moved(ItemState::Dropped)).await.expect("dropped");
  let refused = client.change_item(item.id, &withdrawal).await.expect_err("a finished item stays");
  assert_eq!(refused.code(), Some("conflict"));
}

#[tokio::test]
async fn a_typed_actor_name_has_no_effect() {
  let service = Service::start().await;
  let item = service.client().create_item(&raised("build", "typed")).await.expect("raised");
  let typed = serde_json::json!({ "approval": { "actorName": APPROVER } });

  let answer = service
    .raw(reqwest::Method::PATCH, &format!("/items/{}", item.id))
    .json(&typed)
    .send()
    .await
    .expect("answered");
  assert_eq!(answer.status(), 200);
  let recommended: serde_json::Value = answer.json().await.expect("the item");
  assert_eq!(recommended["state"], "draft");
  assert_eq!(
    recommended["approvals"],
    serde_json::json!([{ "kind": "recommendation", "callerName": null, "at": START }])
  );

  let answer = reqwest::Client::new()
    .patch(format!("{}/items/{}", service.url, item.id))
    .bearer_auth(support::APPROVER_TOKEN)
    .header(bmo_job_client::ACTING_HEADER, support::APPROVER_ACCOUNT.to_string())
    .json(&serde_json::json!({ "approval": { "actorName": "somebody-else" } }))
    .send()
    .await
    .expect("answered");
  let approved: serde_json::Value = answer.json().await.expect("the item");
  assert_eq!(approved["state"], "open");
  assert_eq!(approved["approvals"][1]["callerName"], APPROVER);
  assert_eq!(approved["approvals"][1]["kind"], "approval");
}

#[tokio::test]
async fn the_moves_follow_the_table() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "one").await;

  let refused = client
    .change_item(item.id, &moved(ItemState::Done))
    .await
    .expect_err("only a leased item is done");
  assert_eq!(refused.status(), Some(409));
  let refused = client
    .change_item(item.id, &moved(ItemState::Leased))
    .await
    .expect_err("a lease alone leases");
  assert_eq!(refused.status(), Some(409));

  let held = client.change_item(item.id, &held_for("waits on a decision")).await.expect("held");
  assert_eq!(held.state, ItemState::Held);
  let open = client.change_item(item.id, &moved(ItemState::Open)).await.expect("released");
  assert_eq!(open.state, ItemState::Open);

  let ask = LeaseAsk {
    queue_name: "build".to_owned(),
    holder_name: "taker".to_owned(),
    ttl_ms: 60_000,
    ..LeaseAsk::default()
  };
  let lease = client.take_lease(&ask, &LeaseWait::default()).await.expect("taken").expect("a lease");
  service.clock.advance(10);

  // An item closes only with the report of how it finished.
  let refused = client
    .change_item(item.id, &moved(ItemState::Done))
    .await
    .expect_err("an item without a final report does not close");
  assert_eq!(refused.status(), Some(409));

  client
    .add_report(
      item.id,
      &NewReport {
        kind: ReportKind::Final,
        body: "The work is done.".to_owned(),
        actor_name: "taker".to_owned(),
        labels: Default::default(),
      },
    )
    .await
    .expect("the report is written");

  let done = client.change_item(item.id, &moved(ItemState::Done)).await.expect("done");
  assert_eq!((done.state, done.lease_id, done.ended_at), (ItemState::Done, None, Some(START + 10)));
  let gone = client.lease(lease.id).await.expect_err("the lease ended with its item");
  assert_eq!(gone.code(), Some("gone"));

  let refused = client
    .change_item(item.id, &moved(ItemState::Dropped))
    .await
    .expect_err("done is final");
  assert_eq!(refused.status(), Some(409));
}

#[tokio::test]
async fn a_merge_names_a_standing_item_other_than_itself() {
  let service = Service::start().await;
  let client = service.client();
  let kept = service.open_item("build", "kept").await;
  let folded = service.open_item("build", "folded").await;
  let merge = |into: i64| ItemChange {
    state: Some(ItemState::Merged),
    merged_into: Some(into),
    ..ItemChange::default()
  };

  let unknown = client.change_item(folded.id, &merge(9_999)).await.expect_err("no such item");
  assert_eq!((unknown.status(), unknown.code()), (Some(422), Some("unknown-item")));
  let itself = client.change_item(folded.id, &merge(folded.id)).await.expect_err("not into itself");
  assert_eq!(itself.code(), Some("conflict"));
  let alone = ItemChange {
    merged_into: Some(kept.id),
    ..ItemChange::default()
  };
  assert_eq!(
    client.change_item(folded.id, &alone).await.expect_err("with its state").code(),
    Some("bad-request")
  );

  let merged = client.change_item(folded.id, &merge(kept.id)).await.expect("merged");
  assert_eq!((merged.state, merged.merged_into), (ItemState::Merged, Some(kept.id)));
  let into_merged = client
    .change_item(kept.id, &merge(folded.id))
    .await
    .expect_err("a merged item takes no merge");
  assert_eq!(into_merged.code(), Some("conflict"));
}

#[tokio::test]
async fn the_list_is_in_queue_order_and_pages_past_an_item() {
  let service = Service::start().await;
  let client = service.client();
  let first = client.create_item(&raised("build", "first")).await.expect("raised");
  let second = client.create_item(&raised("build", "second")).await.expect("raised");
  let mut urgent = raised("build", "urgent");
  urgent.priority = Some(-5);
  let urgent = client.create_item(&urgent).await.expect("raised");
  let mut later = raised("build", "later");
  later.priority = Some(3);
  let later = client.create_item(&later).await.expect("raised");
  let moved_up = ItemChange {
    position: Some(0),
    ..ItemChange::default()
  };
  client.change_item(second.id, &moved_up).await.expect("moved");

  let ids = |page: &bmo_job_client::Page<bmo_job_client::Item>| {
    page.items.iter().map(|item| item.id).collect::<Vec<_>>()
  };
  let all = client.items(&ItemQuery::default()).await.expect("listed");
  assert_eq!(ids(&all), [urgent.id, second.id, first.id, later.id]);

  let page = ItemQuery {
    limit: Some(1),
    ..ItemQuery::default()
  };
  let one = client.items(&page).await.expect("listed");
  assert_eq!((ids(&one), one.more), (vec![urgent.id], true));
  let next = ItemQuery {
    after: Some(urgent.id),
    limit: Some(1),
    ..ItemQuery::default()
  };
  assert_eq!(ids(&client.items(&next).await.expect("listed")), [second.id]);
  let last = ItemQuery {
    after: Some(second.id),
    ..ItemQuery::default()
  };
  let last = client.items(&last).await.expect("listed");
  assert_eq!((ids(&last), last.more), (vec![first.id, later.id], false));
  let past_first = ItemQuery {
    after: Some(first.id),
    ..ItemQuery::default()
  };
  assert_eq!(ids(&client.items(&past_first).await.expect("listed")), [later.id]);
}

#[tokio::test]
async fn the_list_filters_by_state_queue_scope_label_ids_and_words() {
  let service = Service::start().await;
  let client = service.client();
  let mut parser = raised("build", "Write the Parser");
  parser.scope = Some("project-7".to_owned());
  parser.labels = BTreeMap::from([("area".to_owned(), "parsing".to_owned())]);
  parser.assignee_name = Some("builder".to_owned());
  let parser = client.create_item(&parser).await.expect("raised");
  let docs = service.open_item("docs", "write the guide").await;

  let ids = |query: ItemQuery| {
    let client = client.clone();
    async move {
      client
        .items(&query)
        .await
        .expect("listed")
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>()
    }
  };
  assert_eq!(
    ids(ItemQuery {
      state: Some("open".into()),
      ..Default::default()
    })
    .await,
    [docs.id]
  );
  assert_eq!(
    ids(ItemQuery {
      state: Some("draft,open".into()),
      ..Default::default()
    })
    .await
    .len(),
    2
  );
  assert_eq!(
    ids(ItemQuery {
      queue_name: Some("docs".into()),
      ..Default::default()
    })
    .await,
    [docs.id]
  );
  assert_eq!(
    ids(ItemQuery {
      scope: Some("project-7".into()),
      ..Default::default()
    })
    .await,
    [parser.id]
  );
  assert_eq!(
    ids(ItemQuery {
      assignee_name: Some("builder".into()),
      ..Default::default()
    })
    .await,
    [parser.id]
  );
  assert_eq!(
    ids(ItemQuery {
      label: Some("area".into()),
      ..Default::default()
    })
    .await,
    [parser.id]
  );
  assert_eq!(
    ids(ItemQuery {
      label: Some("area=parsing".into()),
      ..Default::default()
    })
    .await,
    [parser.id]
  );
  assert!(
    ids(ItemQuery {
      label: Some("area=docs".into()),
      ..Default::default()
    })
    .await
    .is_empty()
  );
  assert_eq!(
    ids(ItemQuery {
      ids: Some(format!("{},999", docs.id)),
      ..Default::default()
    })
    .await,
    [docs.id]
  );
  assert_eq!(
    ids(ItemQuery {
      q: Some("parser WRITE".into()),
      ..Default::default()
    })
    .await,
    [parser.id]
  );
  assert_eq!(
    ids(ItemQuery {
      q: Some("guide".into()),
      ..Default::default()
    })
    .await,
    [docs.id]
  );

  let refused = client
    .items(&ItemQuery {
      state: Some("lost".into()),
      ..Default::default()
    })
    .await;
  assert_eq!(refused.expect_err("no such state").code(), Some("bad-request"));
}

#[tokio::test]
async fn a_change_is_a_merge_patch() {
  let service = Service::start().await;
  let client = service.client();
  let mut new = raised("build", "one");
  new.assignee_name = Some("builder".to_owned());
  let item = client.create_item(&new).await.expect("raised");

  let cleared: ItemChange =
    serde_json::from_value(serde_json::json!({ "assigneeName": null, "brief": "new words" }))
      .expect("a change reads");
  let changed = client.change_item(item.id, &cleared).await.expect("changed");
  assert_eq!(
    (changed.assignee_name, changed.brief.as_str(), changed.title.as_str()),
    (None, "new words", "one")
  );

  let unknown = service
    .raw(reqwest::Method::PATCH, &format!("/items/{}", item.id))
    .json(&serde_json::json!({ "colour": "red" }))
    .send()
    .await
    .expect("answered");
  assert_eq!(unknown.status(), 400);
  let missing = client.item(9_999).await.expect_err("no such item");
  assert_eq!((missing.status(), missing.code()), (Some(404), Some("not-found")));
}

#[tokio::test]
async fn an_item_raised_with_an_unattended_label_opens_at_once_with_a_note_saying_so() {
  use bmo_job_client::{EventQuery, WaitQuery};

  let review_labels = || {
    BTreeMap::from([
      ("lane".to_owned(), "pr-review".to_owned()),
      ("pr".to_owned(), "https://example.com/base/pull/2".to_owned()),
    ])
  };
  let service = Service::start_unattended(&["lane=pr-review"]).await;
  let client = service.client();
  let mut review = raised("base", "review the pull request");
  review.labels = review_labels();
  let opened = client.create_item(&review).await.expect("raised");
  assert_eq!(opened.state, ItemState::Open, "an unattended label opens it at once");
  assert!(opened.approvals.is_empty(), "no approval is recorded");
  assert_eq!(opened.labels.get("wait-reason").map(String::as_str), Some("raised"));

  let notes = client.notes(opened.id, &WaitQuery::default()).await.expect("its notes").items;
  assert_eq!(notes.len(), 1);
  assert_eq!(notes[0].actor_name, "bmo-job");
  assert_eq!(notes[0].labels, BTreeMap::from([("opened".to_owned(), "unattended".to_owned())]));
  assert!(
    notes[0].text.contains("opened by itself") && notes[0].text.contains("lane=pr-review"),
    "{}",
    notes[0].text
  );

  let kinds: Vec<String> = client
    .events_page(&EventQuery::default())
    .await
    .expect("the events")
    .items
    .into_iter()
    .map(|event| event.kind)
    .collect();
  assert_eq!(kinds, ["item.created", "note.created"].map(str::to_owned).to_vec());

  let mut told = raised("base", "told its own reason");
  told.labels = review_labels();
  told.labels.insert("wait-reason".to_owned(), "filed".to_owned());
  let told = client.create_item(&told).await.expect("raised");
  assert_eq!(
    told.labels.get("wait-reason").map(String::as_str),
    Some("filed"),
    "a raise keeps the reason it carries"
  );

  // The pair opens only the item holding that key at that value; the key alone, or another value, opens nothing.
  for labels in [
    BTreeMap::from([("lane".to_owned(), "fast".to_owned())]),
    BTreeMap::from([("pr-review".to_owned(), String::new())]),
  ] {
    let mut other = raised("base", "other");
    other.labels = labels;
    let other = client.create_item(&other).await.expect("raised");
    assert_eq!(other.state, ItemState::Draft);
    assert!(client.notes(other.id, &WaitQuery::default()).await.expect("its notes").items.is_empty());
  }

  // Only the raise reads them: a draft given the label later waits for an approval.
  let plain = client.create_item(&raised("base", "plain")).await.expect("raised");
  let labelled = ItemChange {
    labels: Some(review_labels()),
    ..ItemChange::default()
  };
  assert_eq!(client.change_item(plain.id, &labelled).await.expect("changed").state, ItemState::Draft);
}

#[tokio::test]
async fn with_no_unattended_labels_every_item_is_raised_a_draft() {
  let service = Service::start().await;
  let mut review = raised("base", "review the pull request");
  review.labels = BTreeMap::from([("lane".to_owned(), "pr-review".to_owned())]);
  assert_eq!(service.client().create_item(&review).await.expect("raised").state, ItemState::Draft);
}

#[tokio::test]
async fn a_hold_carries_its_reason_which_the_item_keeps_and_writes_as_its_held_report() {
  let service = Service::start().await;
  let caller = service.client_with(CALLER_TOKEN);
  let item = service.open_item("build", "parser").await;

  let refusals = [
    (moved(ItemState::Held), "reason_required"),
    (held_for("  "), "reason_required"),
    (
      ItemChange {
        reason: Some("no hold".to_owned()),
        title: Some("the parser".to_owned()),
        ..ItemChange::default()
      },
      "reason_without_hold",
    ),
  ];
  for (change, code) in refusals {
    let refused = caller.change_item(item.id, &change).await.expect_err(code);
    assert_eq!((refused.status(), refused.code()), (Some(400), Some(code)));
  }
  let untouched = caller.item(item.id).await.expect("read");
  assert_eq!(
    (untouched.state, untouched.title.as_str(), untouched.hold),
    (ItemState::Open, "parser", None)
  );

  service.clock.advance(5);
  let held = caller
    .change_item(item.id, &held_for("waits on the vendor's answer"))
    .await
    .expect("held");
  let hold = ItemHold {
    reason: "waits on the vendor's answer".to_owned(),
    caller_name: Some(CALLER.to_owned()),
    at: START + 5,
    waits_for: vec![],
  };
  assert_eq!((held.state, held.hold.as_ref()), (ItemState::Held, Some(&hold)));
  assert_eq!(caller.item(item.id).await.expect("read").hold.as_ref(), Some(&hold));

  let reports = caller.reports(item.id, &PageQuery::default()).await.expect("its reports").items;
  assert_eq!(reports.len(), 1, "only the hold wrote a report");
  assert_eq!(
    (
      reports[0].kind,
      reports[0].body.as_str(),
      reports[0].actor_name.as_str(),
      reports[0].created_at
    ),
    (ReportKind::Held, "waits on the vendor's answer", CALLER, START + 5)
  );

  // The report is told before the move, and the move's event carries the hold.
  let query = EventQuery {
    kinds: Some("report.created,item.changed".to_owned()),
    limit: Some(500),
    ..EventQuery::default()
  };
  let events = caller.events_page(&query).await.expect("the events").items;
  let kinds: Vec<&str> = events.iter().rev().take(2).map(|event| event.kind.as_str()).collect();
  assert_eq!(kinds, ["item.changed", "report.created"]);
  let told: ItemEvent =
    serde_json::from_value(events.last().expect("told").data.clone().into()).expect("an item");
  assert_eq!(told.item.hold.as_ref(), Some(&hold));

  let again = caller.change_item(item.id, &held_for("still waits")).await.expect_err("held already");
  assert_eq!(again.code(), Some("reason_without_hold"));

  let open = caller.change_item(item.id, &moved(ItemState::Open)).await.expect("released");
  assert_eq!((open.state, open.hold), (ItemState::Open, None));

  // The shared token names no caller: the report is the service's own, and the hold names nobody.
  let shared = service.client().change_item(item.id, &held_for("waits again")).await.expect("held");
  assert_eq!(shared.hold.as_ref().map(|hold| hold.caller_name.clone()), Some(None));
  let reports = caller.reports(item.id, &PageQuery::default()).await.expect("its reports").items;
  assert_eq!(reports.last().map(|report| report.actor_name.as_str()), Some("bmo-job"));
}

#[tokio::test]
async fn notices_are_switched_off_with_a_reason_and_on_again_with_null() {
  let service = Service::start().await;
  let caller = service.client_with(CALLER_TOKEN);
  let item = caller.create_item(&raised("build", "parser")).await.expect("raised");
  assert_eq!(item.notices_off, None);

  let blank = caller.change_item(item.id, &notices_off(" ")).await.expect_err("a blank reason");
  assert_eq!((blank.status(), blank.code()), (Some(400), Some("reason_required")));
  let unknown = service
    .raw(reqwest::Method::PATCH, &format!("/items/{}", item.id))
    .json(&serde_json::json!({ "noticesOff": { "reason": "quiet", "until": 5 } }))
    .send()
    .await
    .expect("answered");
  assert_eq!(unknown.status(), 400);

  service.clock.advance(7);
  let off = caller
    .change_item(item.id, &notices_off("the vendor answers by mail"))
    .await
    .expect("off");
  let kept = NoticesOff {
    reason: "the vendor answers by mail".to_owned(),
    caller_name: Some(CALLER.to_owned()),
    at: START + 7,
  };
  assert_eq!(off.notices_off.as_ref(), Some(&kept));
  let listed = caller.items(&ItemQuery::default()).await.expect("the list").items;
  assert_eq!(listed[0].notices_off.as_ref(), Some(&kept));
  assert_eq!(off.state, ItemState::Draft, "the switch moves nothing else");

  let on = ItemChange {
    notices_off: Some(None),
    ..ItemChange::default()
  };
  assert_eq!(caller.change_item(item.id, &on).await.expect("on").notices_off, None);
}

fn under_goal(title: &str, goal: &str) -> NewItem {
  let mut new = build_item(title);
  if !goal.is_empty() {
    new.labels = BTreeMap::from([("goal".to_owned(), goal.to_owned())]);
  }
  new
}

async fn dropped(client: &JobClient, new: &NewItem) -> Item {
  let item = client.create_item(new).await.expect("raised");
  client.change_item(item.id, &moved(ItemState::Dropped)).await.expect("dropped")
}

// Takes `item` to done; no other item of its queue may stand open, since the lease takes the first.
async fn finished(service: &Service, item: &Item) -> Item {
  let client = service.client();
  let approval = ItemChange {
    approval: Some(ApprovalGiven::default()),
    ..ItemChange::default()
  };
  service.approver().change_item(item.id, &approval).await.expect("approved");
  let ask = LeaseAsk {
    queue_name: item.queue_name.clone(),
    holder_name: "taker".to_owned(),
    ttl_ms: 60_000,
    ..LeaseAsk::default()
  };
  let lease = client.take_lease(&ask, &LeaseWait::default()).await.expect("taken").expect("a lease");
  assert_eq!(lease.item_id, item.id);
  let report = NewReport {
    kind: ReportKind::Final,
    body: "The work is done.".to_owned(),
    actor_name: "taker".to_owned(),
    labels: Default::default(),
  };
  client.add_report(item.id, &report).await.expect("reported");
  client.change_item(item.id, &moved(ItemState::Done)).await.expect("done")
}

async fn merged(client: &JobClient, item: &Item, into: &Item) {
  let change = ItemChange {
    merged_into: Some(into.id),
    ..moved(ItemState::Merged)
  };
  client.change_item(item.id, &change).await.expect("merged");
}

async fn ended(client: &JobClient, query: EndedItemsQuery) -> EndedItems {
  client.ended_items(&query).await.expect("answered")
}

fn keys(items: &[Item]) -> Vec<i64> {
  items.iter().map(|item| item.id).collect()
}

fn counts(under: &[(&str, i64)]) -> BTreeMap<String, i64> {
  under.iter().map(|(group, count)| ((*group).to_owned(), *count)).collect()
}

#[tokio::test]
async fn the_ended_items_are_paged_and_counted_under_their_groups() {
  let service = Service::start().await;
  let client = service.client();
  let mut done = Vec::new();
  for goal in ["g1", "g1", "g1", "", "gone"] {
    let item = client.create_item(&under_goal("finish it", goal)).await.expect("raised");
    done.push(finished(&service, &item).await.id);
  }
  let first = dropped(&client, &under_goal("leave it", "g1")).await.id;
  let second = dropped(&client, &under_goal("leave it too", "g2")).await.id;
  let grouped = || EndedItemsQuery {
    by: Some("goal".to_owned()),
    groups: Some("g1,g2".to_owned()),
    limit: Some(2),
    ..EndedItemsQuery::default()
  };

  let one = ended(
    &client,
    EndedItemsQuery {
      open: Some("g1".to_owned()),
      ..grouped()
    },
  )
  .await;
  assert_eq!(keys(&one.done.items), [done[2], done[1]]);
  assert_eq!(one.done.under, counts(&[("", 2), ("g1", 3), ("g2", 0)]));
  assert_eq!(keys(&one.dropped.items), [first]);
  assert_eq!(one.dropped.under, counts(&[("", 0), ("g1", 1), ("g2", 1)]));

  let folded = ended(&client, grouped()).await;
  assert!(folded.done.items.is_empty() && folded.dropped.items.is_empty());
  assert_eq!(folded.done.under, one.done.under);

  let keep = Some(format!("{},{},{second}", done[0], done[3]));
  let kept = ended(
    &client,
    EndedItemsQuery {
      open: Some("g1".to_owned()),
      keep,
      ..grouped()
    },
  )
  .await;
  assert_eq!(keys(&kept.done.items), [done[3], done[2], done[1], done[0]]);
  assert_eq!(keys(&kept.dropped.items), [first], "a dropped item is not kept");

  let unnamed = ended(
    &client,
    EndedItemsQuery {
      open: Some(",g2".to_owned()),
      ..grouped()
    },
  )
  .await;
  assert_eq!(keys(&unnamed.done.items), [done[4], done[3]]);
  assert_eq!(keys(&unnamed.dropped.items), [second]);
  let alone = ended(
    &client,
    EndedItemsQuery {
      open: Some(String::new()),
      ..grouped()
    },
  )
  .await;
  assert_eq!(keys(&alone.done.items), [done[4], done[3]]);

  let whole = ended(
    &client,
    EndedItemsQuery {
      limit: Some(2),
      ..EndedItemsQuery::default()
    },
  )
  .await;
  assert_eq!(keys(&whole.done.items), [done[4], done[3]]);
  assert_eq!(whole.done.under, counts(&[("", 5)]));
}

#[tokio::test]
async fn a_merged_item_stands_by_where_its_carrier_stands() {
  let service = Service::start().await;
  let client = service.client();
  let raise =
    async |title: &str, queue: &str| client.create_item(&raised(queue, title)).await.expect("raised");
  let carrier = raise("the carrier", "other").await;
  let step = raise("merged on the way", "build").await;
  let direct = raise("merged straight", "build").await;
  let chained = raise("merged twice", "build").await;
  let abandoned = raise("the abandoned carrier", "other").await;
  let orphaned = raise("merged into the abandoned", "build").await;
  let mut scoped = raised("other", "the deleted carrier");
  scoped.scope = Some("project-9".to_owned());
  let gone = client.create_item(&scoped).await.expect("raised");
  let lost = raise("merged into the deleted", "build").await;
  let mut roomed = build_item("kept by a service");
  roomed.scope = Some("room:7".to_owned());
  let roomed = dropped(&client, &roomed).await;

  merged(&client, &direct, &carrier).await;
  merged(&client, &chained, &step).await;
  merged(&client, &step, &carrier).await;
  merged(&client, &orphaned, &abandoned).await;
  client.change_item(abandoned.id, &moved(ItemState::Dropped)).await.expect("dropped");
  merged(&client, &lost, &gone).await;
  let gone = service.raw(reqwest::Method::DELETE, "/scopes/project-9").send().await.expect("asked");
  assert!(gone.status().is_success());

  let listed = client
    .items(&ItemQuery {
      merged_into: Some(format!("{},{}", carrier.id, step.id)),
      ..ItemQuery::default()
    })
    .await
    .expect("listed");
  assert_eq!(keys(&listed.items), [step.id, direct.id, chained.id]);

  let build = || EndedItemsQuery {
    queue_name: Some("build".to_owned()),
    ..EndedItemsQuery::default()
  };
  let carried = ended(&client, build()).await;
  assert_eq!(keys(&carried.carried), [step.id, direct.id, chained.id]);
  assert_eq!(keys(&carried.done.items), [lost.id, orphaned.id]);
  assert_eq!(keys(&carried.dropped.items), [roomed.id]);

  let boardless = ended(
    &client,
    EndedItemsQuery {
      service_scoped: Some(false),
      ..build()
    },
  )
  .await;
  assert!(boardless.dropped.items.is_empty());
  assert_eq!(boardless.dropped.under, counts(&[("", 0)]));

  finished(&service, &carrier).await;
  let settled = ended(&client, build()).await;
  assert!(settled.carried.is_empty());
  assert_eq!(keys(&settled.done.items), [lost.id, orphaned.id, chained.id, direct.id, step.id]);
}

#[tokio::test]
async fn a_person_is_answered_and_counted_only_the_ended_items_they_view() {
  const OWNER: i64 = 11;
  const STRANGER: i64 = 12;
  let service = Service::start().await;
  let owner = service.person(OWNER);
  let stranger = service.person(STRANGER);
  let mine = dropped(&owner, &build_item("weed the beds")).await;
  dropped(&stranger, &build_item("paint the door")).await;
  let hidden = stranger.create_item(&build_item("sand the door")).await.expect("raised");
  let carrier = stranger.create_item(&build_item("fix the gate")).await.expect("raised");
  merged(&stranger, &hidden, &carrier).await;

  let own = ended(&owner, EndedItemsQuery::default()).await;
  assert_eq!(keys(&own.dropped.items), [mine.id]);
  assert_eq!(own.dropped.under, counts(&[("", 1)]));
  assert!(own.carried.is_empty(), "a merged item of another account is not answered");

  service.accounts.grant(OWNER, "viewer", "job/item:*");
  let every = ended(&owner, EndedItemsQuery::default()).await;
  assert_eq!(every.dropped.under, counts(&[("", 2)]));
  assert_eq!(keys(&every.carried), [hidden.id]);
}
