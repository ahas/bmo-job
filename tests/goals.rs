//! Goals: set, changed and deleted, written whole, and counted over the items of their own list (docs/api.md,
//! "Goals").

use crate::support;
use crate::support::build_item;

use std::collections::BTreeMap;

use bmo_job_client::{
  EventQuery, Goal, GoalChange, GoalProgress, GoalQuery, GoalRead, GoalState, GoalWhole, NewGoal, NewItem,
};

use support::Service;

fn new_goal(scope: &str, title: &str) -> NewGoal {
  NewGoal {
    scope: Some(scope.to_owned()),
    title: title.to_owned(),
    ..NewGoal::default()
  }
}

fn under(goal: &Goal, scope: &str) -> NewItem {
  NewItem {
    scope: Some(scope.to_owned()),
    labels: BTreeMap::from([("goal".to_owned(), goal.id.clone())]),
    ..build_item("a piece of the work")
  }
}

async fn goal_events(service: &Service) -> Vec<String> {
  let query = EventQuery {
    kinds: Some("goal.created,goal.changed,goal.deleted".into()),
    ..EventQuery::default()
  };
  let page = service.client().events_page(&query).await.expect("read");
  page.items.into_iter().map(|event| event.kind).collect()
}

#[tokio::test]
async fn a_goal_is_set_changed_and_deleted_and_its_items_stand_on() {
  let service = Service::start().await;
  let client = service.client();
  let mut new = new_goal("project:7", "  Mend   the roof ");
  new.due_at = Some(5);
  let goal = client.create_goal(&new).await.expect("set");
  assert_eq!(
    (goal.title.as_str(), goal.state, goal.position),
    ("Mend the roof", GoalState::Planned, 1.0)
  );
  let next = client.create_goal(&new_goal("project:7", "Paint it")).await.expect("set");
  assert_eq!(next.position, 2.0);
  let refused = client.create_goal(&new_goal("project:7", " ")).await.expect_err("no title");
  assert_eq!(refused.code(), Some("bad-request"));
  let both = NewGoal {
    account: Some(1),
    ..new_goal("project:7", "Two lists")
  };
  assert_eq!(client.create_goal(&both).await.expect_err("one list").code(), Some("bad-request"));

  let item = client.create_item(&under(&goal, "project:7")).await.expect("raised");
  client.create_item(&under(&goal, "project:8")).await.expect("raised in another list");
  let read = GoalRead { items: Some(true) };
  let held = client.goal(&goal.id, &read).await.expect("read");
  assert_eq!(held.progress, GoalProgress { done: 0, total: 1 });
  let listed: Vec<i64> = held.items.expect("asked for").iter().map(|item| item.id).collect();
  assert_eq!(listed, [item.id]);

  let change = GoalChange {
    title: Some("Mend the whole roof".into()),
    due_at: Some(None),
    state: Some(GoalState::Active),
    repositories: Some(Some(vec!["house".into(), "house".into()])),
    ..GoalChange::default()
  };
  let changed = client.change_goal(&goal.id, &change).await.expect("changed");
  assert_eq!(
    (changed.title.as_str(), changed.due_at, changed.state, changed.repositories),
    ("Mend the whole roof", None, GoalState::Active, vec!["house".to_owned()])
  );
  let active = GoalQuery {
    scope: Some("project:7".into()),
    state: Some(GoalState::Active),
    ..GoalQuery::default()
  };
  let ids: Vec<String> = client
    .goals(&active)
    .await
    .expect("listed")
    .items
    .into_iter()
    .map(|goal| goal.id)
    .collect();
  assert_eq!(ids, std::slice::from_ref(&goal.id));

  client.delete_goal(&goal.id).await.expect("deleted");
  let gone = client.goal(&goal.id, &GoalRead::default()).await.expect_err("gone");
  assert_eq!(gone.code(), Some("not-found"));
  let kept = client.item(item.id).await.expect("the item stands");
  assert_eq!(kept.labels.get("goal"), Some(&goal.id));
  assert_eq!(
    goal_events(&service).await,
    ["goal.created", "goal.created", "goal.changed", "goal.deleted"]
  );
}

#[tokio::test]
async fn a_goal_written_whole_keeps_its_id_and_times_and_again_changes_nothing() {
  let service = Service::start().await;
  let client = service.client();
  let whole = GoalWhole {
    scope: Some("project:7".into()),
    account: None,
    title: "Carried over".into(),
    why: "it was set before".into(),
    due_at: Some(9),
    state: GoalState::Done,
    position: 3.5,
    repositories: vec!["house".into()],
    set_by: "tester".into(),
    set_at: 11,
    changed_at: 12,
  };

  let first = client.put_goal("0a1b2c", &whole).await.expect("written");
  let second = client.put_goal("0a1b2c", &whole).await.expect("written again");
  assert_eq!(first, second);
  assert_eq!(
    (first.id.as_str(), first.state, first.position, first.set_at, first.changed_at),
    ("0a1b2c", GoalState::Done, 3.5, 11, 12)
  );
  assert_eq!(client.goals(&GoalQuery::default()).await.expect("listed").items, [first]);
  assert_eq!(goal_events(&service).await, ["goal.created"]);

  let elsewhere = GoalWhole {
    scope: Some("project:8".into()),
    ..whole
  };
  let refused = client.put_goal("0a1b2c", &elsewhere).await.expect_err("another list's");
  assert_eq!(refused.code(), Some("conflict"));
}
