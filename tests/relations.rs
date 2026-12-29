//! A call made for a person reaches only what the account service relates them to (docs/api.md, "Access"): the
//! owner relation an item is raised with, editor to change and approve it, viewer to read it, the lists narrowed to
//! what the person views, and a refusal where the account service cannot be asked.

use crate::support;
use crate::support::{OWNER, STRANGER, build_item};

use std::collections::BTreeMap;

use bmo_job_client::{
  ApprovalGiven, ApprovalKind, GoalChange, GoalMoves, GoalQuery, GoalRead, GoalState, GoalWhole,
  ItemChange, ItemQuery, ItemState, ItemsRelabel, NewGoal, NewItem, NewQuestion, QuestionQuery,
  QuestionRecommendation, QueueQuery, UnsortedQuery, WaitQuery,
};

use bmo_job::relations::Relations;
use support::Service;

fn owned_by(title: &str, account: i64) -> NewItem {
  NewItem {
    account: Some(account),
    ..build_item(title)
  }
}

fn approval() -> ItemChange {
  ItemChange {
    approval: Some(ApprovalGiven::default()),
    ..ItemChange::default()
  }
}

#[tokio::test]
async fn a_person_s_own_raise_opens_on_their_word_and_makes_them_its_owner() {
  let service = Service::start().await;
  let item = service.person(OWNER).create_item(&build_item("tidy the shelf")).await.expect("raised");

  assert_eq!((item.state, item.account), (ItemState::Open, Some(OWNER)));
  assert_eq!(item.approvals.len(), 1);
  assert_eq!(
    (item.approvals[0].kind, item.approvals[0].account),
    (ApprovalKind::Approval, Some(OWNER))
  );
  assert!(service.accounts.written(OWNER, "owner", &format!("job/item:{}", item.id)));

  let notes = service.client().notes(item.id, &WaitQuery::default()).await.expect("notes");
  let opened: Vec<_> = notes.items.iter().filter_map(|note| note.labels.get("opened")).collect();
  assert_eq!(opened, ["owner"], "the opening is told in a note");
}

#[tokio::test]
async fn a_platform_raise_for_an_owner_waits_on_a_person_who_holds_editor() {
  let service = Service::start().await;
  let item = service.client().create_item(&owned_by("mend the gate", OWNER)).await.expect("raised");
  assert_eq!((item.state, item.account), (ItemState::Draft, Some(OWNER)));
  assert!(service.accounts.written(OWNER, "owner", &format!("job/item:{}", item.id)));

  let refused = service
    .person(STRANGER)
    .change_item(item.id, &approval())
    .await
    .expect_err("not theirs");
  assert_eq!((refused.status(), refused.code()), (Some(403), Some("forbidden")));

  let recommended = service.client().change_item(item.id, &approval()).await.expect("recommended");
  assert_eq!(recommended.state, ItemState::Draft, "the platform's word is a recommendation");
  assert_eq!(recommended.approvals[0].kind, ApprovalKind::Recommendation);

  let opened = service.person(OWNER).change_item(item.id, &approval()).await.expect("approved");
  assert_eq!(opened.state, ItemState::Open);
  let given = opened.approvals.last().expect("the approval");
  assert_eq!((given.kind, given.account), (ApprovalKind::Approval, Some(OWNER)));
}

#[tokio::test]
async fn a_person_reads_and_changes_only_what_they_are_related_to() {
  let service = Service::start().await;
  let mine = service.person(OWNER).create_item(&build_item("sort the mail")).await.expect("raised");

  let read = service.person(STRANGER).item(mine.id).await.expect_err("not theirs to read");
  assert_eq!((read.status(), read.code()), (Some(403), Some("forbidden")));

  service.accounts.grant(STRANGER, "viewer", &format!("job/item:{}", mine.id));
  service.person(STRANGER).item(mine.id).await.expect("a viewer reads it");
  let held = ItemChange {
    state: Some(ItemState::Held),
    reason: Some("why".to_owned()),
    ..ItemChange::default()
  };
  let changed = service
    .person(STRANGER)
    .change_item(mine.id, &held)
    .await
    .expect_err("a viewer only reads");
  assert_eq!(changed.code(), Some("forbidden"));

  let queue = service.person(STRANGER).queue("build").await.expect_err("the queue is not theirs");
  assert_eq!(queue.code(), Some("forbidden"));
}

#[tokio::test]
async fn the_lists_hold_what_the_person_views() {
  let service = Service::start().await;
  let mine = service
    .person(OWNER)
    .create_item(&build_item("water the plants"))
    .await
    .expect("raised");
  let theirs = service.person(STRANGER).create_item(&build_item("feed the cat")).await.expect("raised");
  for item in [mine.id, theirs.id] {
    let question = NewQuestion {
      item_id: Some(item),
      asker_name: "tester".to_owned(),
      text: format!("Which way for item {item}?"),
      choices: vec!["Take the left road.".to_owned(), "Take the right road.".to_owned()],
      recommendation: Some(QuestionRecommendation {
        answer: "Take the left road.".to_owned(),
        why: "It is the shorter one.".to_owned(),
      }),
      ..NewQuestion::default()
    };
    service.client().ask(&question).await.expect("asked");
  }

  let listed = service.person(OWNER).items(&ItemQuery::default()).await.expect("listed");
  assert_eq!(listed.items.iter().map(|item| item.id).collect::<Vec<_>>(), [mine.id]);
  let all = service.client().items(&ItemQuery::default()).await.expect("listed");
  assert_eq!(all.items.len(), 2, "the platform sees every item");

  let asked = service.person(OWNER).questions(&QuestionQuery::default()).await.expect("listed");
  assert_eq!(asked.items.iter().map(|question| question.item_id).collect::<Vec<_>>(), [Some(mine.id)]);
}

#[tokio::test]
async fn the_queue_list_holds_the_queues_the_person_views() {
  let service = Service::start().await;
  for queue in ["build", "ship"] {
    let item = NewItem {
      queue_name: queue.to_owned(),
      ..build_item(&format!("an item of {queue}"))
    };
    service.client().create_item(&item).await.expect("raised");
  }
  service.accounts.grant(OWNER, "viewer", "job/queue:build");

  let names = |page: bmo_job_client::Page<bmo_job_client::Queue>| {
    page.items.into_iter().map(|queue| queue.name).collect::<Vec<_>>()
  };
  let viewed = service.person(OWNER).queues(&QueueQuery::default()).await.expect("listed");
  assert_eq!(names(viewed), ["build"]);
  let all = service.client().queues(&QueueQuery::default()).await.expect("listed");
  assert_eq!(names(all), ["build", "ship"], "the platform sees every queue");
}

#[tokio::test]
async fn a_relabel_refuses_each_item_the_person_may_not_change() {
  let service = Service::start().await;
  let mine = service.person(OWNER).create_item(&build_item("paint the door")).await.expect("raised");
  let theirs = service.person(STRANGER).create_item(&build_item("fix the tap")).await.expect("raised");

  let relabel = ItemsRelabel {
    ids: vec![mine.id, theirs.id],
    labels: BTreeMap::from([("area".to_owned(), Some("home".to_owned()))]),
  };
  let answered = service.person(OWNER).relabel_items(&relabel).await.expect("answered");

  assert_eq!(answered.changed.iter().map(|item| item.id).collect::<Vec<_>>(), [mine.id]);
  assert_eq!(answered.refused.len(), 1);
  assert_eq!(
    (answered.refused[0].item_id, answered.refused[0].code.as_str()),
    (theirs.id, "forbidden")
  );
}

#[tokio::test]
async fn a_person_s_call_is_refused_while_the_account_service_cannot_be_asked() {
  let service = Service::start().await;
  let item = service.client().create_item(&owned_by("sweep the yard", OWNER)).await.expect("raised");
  service.accounts.set_down(true);

  let refused = service.person(OWNER).item(item.id).await.expect_err("nothing judges it");
  assert_eq!((refused.status(), refused.code()), (Some(503), Some("access-unchecked")));
  service.client().item(item.id).await.expect("the platform's call asks nobody");
}

#[tokio::test]
async fn a_person_files_for_another_account_only_with_editor_on_the_service() {
  let service = Service::start().await;
  let refused = service
    .person(OWNER)
    .create_item(&owned_by("call the plumber", STRANGER))
    .await
    .expect_err("not theirs");
  assert_eq!((refused.status(), refused.code()), (Some(403), Some("forbidden")));

  service.accounts.grant(OWNER, "editor", "job/service:root");
  let filed = service
    .person(OWNER)
    .create_item(&owned_by("call the plumber", STRANGER))
    .await
    .expect("filed");
  assert_eq!((filed.state, filed.account), (ItemState::Draft, Some(STRANGER)));
}

#[tokio::test]
async fn a_check_nobody_answers_says_the_cause_beneath_the_call() {
  let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
  let address = format!("http://{}", closed.local_addr().expect("its address"));
  drop(closed);

  let refused = Relations::at(&address, support::ACCOUNTS_TOKEN)
    .holds(OWNER, "viewer", "job/item:1".to_owned())
    .await
    .expect_err("nothing listens");

  assert!(refused.sentence.contains("Connection refused"), "{}", refused.sentence);
}

#[tokio::test]
async fn a_person_reaches_only_their_own_goals() {
  let service = Service::start().await;
  let new = NewGoal {
    title: "tidy the garden".to_owned(),
    ..NewGoal::default()
  };
  let mine = service.person(OWNER).create_goal(&new).await.expect("set");
  assert_eq!(mine.account, Some(OWNER));
  assert!(service.accounts.written(OWNER, "owner", &format!("job/goal:{}", mine.id)));

  let stranger = service.person(STRANGER);
  let read = stranger.goal(&mine.id, &GoalRead::default()).await.expect_err("not theirs");
  assert_eq!((read.status(), read.code()), (Some(403), Some("forbidden")));
  let change = GoalChange {
    title: Some("taken".to_owned()),
    ..GoalChange::default()
  };
  let changed = stranger.change_goal(&mine.id, &change).await.expect_err("not theirs");
  assert_eq!(changed.code(), Some("forbidden"));
  let deleted = stranger.delete_goal(&mine.id).await.expect_err("not theirs");
  assert_eq!(deleted.code(), Some("forbidden"));
  assert!(stranger.goals(&GoalQuery::default()).await.expect("listed").items.is_empty());
  assert_eq!(service.person(OWNER).goals(&GoalQuery::default()).await.expect("listed").items.len(), 1);

  for (scope, account) in [(Some("project:7".to_owned()), None), (None, Some(OWNER))] {
    let elsewhere = NewGoal {
      scope,
      account,
      ..new.clone()
    };
    let refused = stranger.create_goal(&elsewhere).await.expect_err("not their list");
    assert_eq!(refused.code(), Some("forbidden"));
  }
  let whole = GoalWhole {
    scope: None,
    account: Some(OWNER),
    title: "tidy the garden".to_owned(),
    why: String::new(),
    due_at: None,
    state: GoalState::Planned,
    position: 1.0,
    repositories: Vec::new(),
    set_by: "tester".to_owned(),
    set_at: 1,
    changed_at: 1,
  };
  let put = service.person(OWNER).put_goal(&mine.id, &whole).await.expect_err("never for a person");
  assert_eq!(put.code(), Some("forbidden"));

  service.accounts.set_down(true);
  let unwritten = NewGoal {
    account: Some(OWNER),
    ..new
  };
  service.client().create_goal(&unwritten).await.expect_err("its owner cannot be written");
  service.accounts.set_down(false);
  assert_eq!(service.client().goals(&GoalQuery::default()).await.expect("listed").items.len(), 1);
}

#[tokio::test]
async fn a_person_moves_only_items_they_edit_and_sees_only_unsorted_items_they_view() {
  let service = Service::start().await;
  let owner = service.person(OWNER);
  let mine = owner.create_item(&build_item("weed the beds")).await.expect("raised");
  let theirs = service
    .person(STRANGER)
    .create_item(&build_item("paint the door"))
    .await
    .expect("raised");

  let moves = GoalMoves {
    ids: vec![mine.id, theirs.id],
    goal: Some(Some("none".to_owned())),
    by_person: true,
  };
  let answered = owner.move_to_goal(&moves).await.expect("answered");
  assert_eq!(answered.changed.iter().map(|item| item.id).collect::<Vec<_>>(), [mine.id]);
  assert_eq!(
    answered.refused.iter().map(|one| (one.item_id, one.code.as_str())).collect::<Vec<_>>(),
    [(theirs.id, "forbidden")]
  );

  let list = UnsortedQuery {
    account: Some(STRANGER),
    ..UnsortedQuery::default()
  };
  assert!(owner.unsorted_items(&list).await.expect("listed").items.is_empty());
  let own = service
    .person(STRANGER)
    .unsorted_items(&UnsortedQuery::default())
    .await
    .expect("listed");
  assert_eq!(own.items.iter().map(|item| item.id).collect::<Vec<_>>(), [theirs.id]);
}
