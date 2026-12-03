//! What an item's events say of a change, the item an item was raised from, and the one act that rewrites an
//! item's own words, through the real server (docs/api.md, "Events", "Raised from an item" and Items,
//! "Its three texts").

use crate::support;

use bmo_job_client::{
  ApprovalGiven, EventQuery, GivenStep, Item, ItemChange, ItemEvent, ItemQuery, ItemRewrite, ItemState,
  JobClient, LeaseAsk, LeaseWait, NewItem, NewReport, ReportKind, RunningWork, TaskChange, TaskQuery,
  TaskState, WaitQuery, WorkOrderBody,
};

use support::{APPROVER, CALLER, CALLER_TOKEN, START, Service};

const AT_ONCE: LeaseWait = LeaseWait { wait_ms: None };

fn raised(queue: &str, title: &str) -> NewItem {
  NewItem {
    title: title.to_owned(),
    goal: format!("the goal of {title}"),
    queue_name: queue.to_owned(),
    ..NewItem::default()
  }
}

fn moved(state: ItemState) -> ItemChange {
  ItemChange {
    state: Some(state),
    ..ItemChange::default()
  }
}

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

/// The plan a work order is saved with: steps by their words alone, which change no repository.
fn plan(steps: &[&str]) -> WorkOrderBody {
  WorkOrderBody {
    purpose: "the work".to_owned(),
    directive: "the standing directive".to_owned(),
    steps: steps.iter().map(|step| GivenStep::from(*step)).collect(),
    open: false,
    live_stage: None,
    state: None,
  }
}

/// The item raised, opened and leased, with the task of `stage` stood at `state`.
async fn working(service: &Service, client: &JobClient, title: &str, steps: &[&str], stage: i64) -> Item {
  let item = client.create_item(&filed("build", title)).await.expect("raised");
  let opened = service.approver().change_item(item.id, &approval()).await.expect("opened");
  client.put_work_order(opened.id, &plan(steps)).await.expect("saved");
  leased(client, "build", opened.id, 60_000).await;
  let tasks = client.tasks(opened.id, &TaskQuery::default()).await.expect("read").items;
  let task = tasks.iter().find(|task| task.stage == stage).expect("the stage");

  client
    .change_task(
      opened.id,
      task.id,
      &TaskChange {
        state: Some(TaskState::Current),
        ..TaskChange::default()
      },
    )
    .await
    .expect("moved");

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
        conversation: vec![support::piece(Some(2), "owner", Some(START + 20), "one more condition")],
        ..ItemRewrite::default()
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

/// A rewrite saves the plan ahead of the work in the same act as its words, and a plan refused leaves the words
/// it carried unwritten too: no reader sees a goal rewritten over a plan that was not.
#[tokio::test]
async fn a_rewrite_writes_its_words_and_the_plan_ahead_of_the_work_in_one_act() {
  let service = Service::start().await;
  let client = service.client();
  let item = working(&service, &client, "a stage under way", &["investigate", "implement"], 1).await;

  let rewritten = service
    .supervisor()
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "lead".to_owned(),
        goal: Some("the goal as the instruction left it".to_owned()),
        steps: Some(
          ["investigate", "implement", "check the live screen"]
            .iter()
            .map(|step| GivenStep::from(*step))
            .collect(),
        ),
        open: Some(true),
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
  let order = client.work_order(item.id).await.expect("read");
  assert_eq!(order.steps, ["investigate", "implement", "check the live screen"]);
  assert!(order.open, "the mark goes in the same save");

  // The step the work reached stands where it stands, and the words this rewrite carried with it do not go in.
  let refused = service
    .supervisor()
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "lead".to_owned(),
        goal: Some("a goal no plan went with".to_owned()),
        steps: Some(
          ["investigate again", "implement", "check the live screen"]
            .iter()
            .map(|step| GivenStep::from(*step))
            .collect(),
        ),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect_err("step 1 is reached");

  assert_eq!((refused.status(), refused.code()), (Some(409), Some("conflict")));
  assert_eq!(
    client.item(item.id).await.expect("read").goal.as_deref(),
    Some("the goal as the instruction left it"),
    "a refused rewrite writes nothing of itself"
  );

  // A caller that does not supervise the work writes no plan of a leased item, and its words go with the refusal.
  let not_mine = client
    .rewrite_item(
      item.id,
      &ItemRewrite {
        actor_name: "tester".to_owned(),
        goal: Some("a goal a plain caller filed".to_owned()),
        steps: Some(vec![GivenStep::from("investigate")]),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect_err("the plan is the supervisor's");

  assert_eq!((not_mine.status(), not_mine.code()), (Some(403), Some("steps-supervisor")));
  assert_eq!(
    client.item(item.id).await.expect("read").goal.as_deref(),
    Some("the goal as the instruction left it"),
    "nothing of a refused rewrite stands"
  );
}

/// A rewrite needs a word of the item's own: steps alone are written by the plan's own routes.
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
        steps: Some(vec![GivenStep::from("do the work")]),
        ..ItemRewrite::default()
      },
    )
    .await
    .expect_err("a rewrite writes the item's words");

  assert_eq!((refused.status(), refused.code()), (Some(400), Some("bad-request")));
  let answer = refused.refusal().expect("a refusal");

  assert!(
    answer.next.as_deref().is_some_and(|next| next.contains("work order")),
    "the next step names the plan's road: {}",
    answer.error
  );
  assert!(client.work_order(item.id).await.expect_err("no plan was written").code() == Some("not-found"));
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
