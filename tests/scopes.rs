//! What the service holds under a caller's scope, counted and let go (docs/api.md, "Scopes").

use crate::support;

use bmo_job_client::{
  EventQuery, GoalQuery, LeaseAsk, LeaseWait, NewGoal, NewItem, NewNote, NewQuestion, NewSubscription,
  ScopeCounts, ScopeDeletion, ScopeRoom,
};

use support::Service;

#[tokio::test]
async fn a_scope_is_counted_previewed_and_let_go() {
  let service = Service::start().await;
  let client = service.client();
  assert_eq!(client.scope("project-7").await.expect_err("nothing held").code(), Some("not-found"));

  let item = client
    .create_item(&NewItem {
      title: "scoped".into(),
      goal: "the scoped work".into(),
      queue_name: "build".into(),
      scope: Some("project-7".into()),
      ..NewItem::default()
    })
    .await
    .expect("raised");
  let approval = bmo_job_client::ItemChange {
    approval: Some(bmo_job_client::ApprovalGiven::default()),
    ..Default::default()
  };
  service.approver().change_item(item.id, &approval).await.expect("opened");
  client
    .add_note(
      item.id,
      &NewNote {
        text: "a word".into(),
        actor_name: "asker".into(),
        ..NewNote::default()
      },
    )
    .await
    .expect("noted");
  client
    .take_lease(
      &LeaseAsk {
        queue_name: "build".into(),
        holder_name: "taker".into(),
        ttl_ms: 60_000,
        ..Default::default()
      },
      &LeaseWait::default(),
    )
    .await
    .expect("answered")
    .expect("a lease");
  client
    .ask(&crate::support::recommended(NewQuestion {
      item_id: Some(item.id),
      asker_name: "taker".into(),
      text: "how?".into(),
      choices: vec!["this way".into(), "that way".into()],
      ..NewQuestion::default()
    }))
    .await
    .expect("asked");
  client
    .subscribe(&NewSubscription {
      holder_name: "taker".into(),
      scope: Some("project-7".into()),
      ..NewSubscription::default()
    })
    .await
    .expect("subscribed");
  let unscoped = service.open_item("build", "unscoped").await;

  let counts = ScopeCounts {
    items: 1,
    notes: 1,
    reports: 0,
    reviews: 0,
    work_orders: 0,
    tasks: 0,
    leases: 1,
    questions: 1,
    replies: 0,
    subscriptions: 1,
    goals: 0,
  };
  let held = client.scope("project-7").await.expect("held");
  assert_eq!((held.counts.clone(), held.state), (counts.clone(), None));
  let preview = client
    .delete_scope(
      "project-7",
      &ScopeDeletion {
        dry_run: Some(true),
      },
    )
    .await
    .expect("previewed");
  assert_eq!((preview.counts.clone(), preview.state.as_deref()), (counts.clone(), Some("preview")));
  assert!(client.item(item.id).await.is_ok(), "a preview lets nothing go");

  let deleted = client.delete_scope("project-7", &ScopeDeletion::default()).await.expect("let go");
  assert_eq!((deleted.counts, deleted.state.as_deref()), (counts, Some("deleted")));
  assert_eq!(client.item(item.id).await.expect_err("gone").code(), Some("not-found"));
  assert!(client.item(unscoped.id).await.is_ok(), "another scope's member stays");
  assert_eq!(client.scope("project-7").await.expect_err("nothing held").code(), Some("not-found"));

  let told = EventQuery {
    kinds: Some("item.deleted,question.deleted,subscription.deleted,lease.deleted".into()),
    ..EventQuery::default()
  };
  let kinds: Vec<String> = client
    .events_page(&told)
    .await
    .expect("read")
    .items
    .into_iter()
    .map(|event| event.kind)
    .collect();
  assert_eq!(kinds, ["question.deleted", "lease.deleted", "item.deleted", "subscription.deleted"]);
}

#[tokio::test]
async fn a_scopes_room_is_answered_on_its_items_and_follows_a_room_move() {
  let service = Service::start().await;
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      title: "scoped".into(),
      goal: "the scoped work".into(),
      queue_name: "build".into(),
      scope: Some("project:7".into()),
      ..NewItem::default()
    })
    .await
    .expect("raised");
  let other = client
    .create_item(&NewItem {
      title: "elsewhere".into(),
      goal: "work under a scope bound to nothing".into(),
      queue_name: "build".into(),
      scope: Some("project:8".into()),
      ..NewItem::default()
    })
    .await
    .expect("raised");
  let room = |room_id| ScopeRoom { room_id };

  client.set_scope_room("project:7", &room(Some(-1001))).await.expect("bound");
  assert_eq!(client.item(item.id).await.expect("read").room_id, Some(-1001));
  assert_eq!(client.item(other.id).await.expect("read").room_id, None);

  let moved = service
    .raw(reqwest::Method::POST, "/room-moves")
    .json(&serde_json::json!({ "fromRoomId": -1001, "toRoomId": -1002, "messages": [] }))
    .send()
    .await
    .expect("the service answers");
  let moved: serde_json::Value = moved.json().await.expect("the counts");
  assert_eq!(
    moved["moved"],
    serde_json::json!({ "items": 0, "questions": 0, "subscriptions": 0, "goals": 0 })
  );
  assert_eq!(client.item(item.id).await.expect("read").room_id, Some(-1002));

  client.set_scope_room("project:7", &room(None)).await.expect("taken off");
  assert_eq!(client.item(item.id).await.expect("read").room_id, None);
}

#[tokio::test]
async fn a_scopes_goals_go_with_it_and_other_lists_stay() {
  let service = Service::start().await;
  let client = service.client();
  let mut kept = Vec::new();
  for (scope, account) in [(Some("project:7"), None), (Some("project:8"), None), (None, Some(5))] {
    let goal = NewGoal {
      scope: scope.map(str::to_owned),
      account,
      title: "a goal".to_owned(),
      ..NewGoal::default()
    };
    kept.push(client.create_goal(&goal).await.expect("set").id);
  }
  assert_eq!(client.scope("project:7").await.expect("held").counts.goals, 1);

  let deleted = client.delete_scope("project:7", &ScopeDeletion::default()).await.expect("let go");
  assert_eq!(deleted.counts.goals, 1);

  let left = client.goals(&GoalQuery::default()).await.expect("listed").items;
  let mut left: Vec<String> = left.into_iter().map(|goal| goal.id).collect();
  left.sort();
  let mut others = kept.split_off(1);
  others.sort();
  assert_eq!(left, others);
}
