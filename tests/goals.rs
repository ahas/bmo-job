//! Goals: set, changed and deleted, written whole, and counted over the items of their own list (docs/api.md,
//! "Goals").

use crate::support;
use crate::support::build_item;

use std::collections::BTreeMap;

use bmo_job_client::{
  ApprovalGiven, EventQuery, Frozen, Goal, GoalChange, GoalMoves, GoalProgress, GoalQuery, GoalRead,
  GoalState, GoalWhole, ItemChange, ItemState, LeaseAsk, NewGoal, NewItem, UnsortedQuery,
};

use support::{AT_ONCE, Service};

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

const LIST: &str = "project:7";

fn labelled(labels: &[(&str, &str)]) -> BTreeMap<String, String> {
  labels.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

fn filed(labels: &[(&str, &str)]) -> NewItem {
  NewItem {
    scope: Some(LIST.to_owned()),
    labels: labelled(labels),
    ..build_item("a piece of the work")
  }
}

fn relabelled(labels: &[(&str, &str)]) -> ItemChange {
  ItemChange {
    labels: Some(labelled(labels)),
    ..ItemChange::default()
  }
}

async fn goal_of(service: &Service, item: i64) -> Option<String> {
  service.client().item(item).await.expect("read").labels.get("goal").cloned()
}

fn state(state: GoalState) -> GoalChange {
  GoalChange {
    state: Some(state),
    ..GoalChange::default()
  }
}

#[tokio::test]
async fn a_new_goal_label_is_refused_where_the_item_may_not_stand_under_it() {
  let service = Service::start().await;
  let client = service.client();
  client
    .create_item(&filed(&[("goal", "anything")]))
    .await
    .expect("a list with no goal judges nothing");

  let mut new = new_goal(LIST, "Mend the roof");
  new.repositories = vec!["house".into()];
  let goal = client.create_goal(&new).await.expect("set");
  let elsewhere = client.create_goal(&new_goal("project:8", "Another list's")).await.expect("set");

  let refused = client.create_item(&filed(&[("goal", &elsewhere.id)])).await.expect_err("not its list");
  assert_eq!(refused.code(), Some("unknown-goal"));
  let outside = NewItem {
    assignee_name: Some("garden".into()),
    ..filed(&[("goal", &goal.id)])
  };
  assert_eq!(
    client.create_item(&outside).await.expect_err("another repository").code(),
    Some("not-in-goal")
  );

  let item = client.create_item(&filed(&[("goal", &goal.id)])).await.expect("raised");
  let loose = client.create_item(&filed(&[("goal", "none")])).await.expect("none is not judged");
  client.change_goal(&goal.id, &state(GoalState::Done)).await.expect("done");
  client
    .change_item(item.id, &relabelled(&[("goal", &goal.id), ("note", "kept")]))
    .await
    .expect("an unchanged label is not judged");
  let late = client
    .change_item(loose.id, &relabelled(&[("goal", &goal.id)]))
    .await
    .expect_err("a done goal");
  assert_eq!(late.code(), Some("goal-done"));
}

#[tokio::test]
async fn a_follow_up_takes_the_goal_of_the_item_it_was_raised_from() {
  let service = Service::start().await;
  let client = service.client();
  let goal = client.create_goal(&new_goal(LIST, "Mend the roof")).await.expect("set");
  let next = client.create_goal(&new_goal(LIST, "Paint it")).await.expect("set");
  let raised = |from: i64, labels: &[(&str, &str)]| NewItem {
    raised_by: Some(from),
    ..filed(labels)
  };

  let source = client.create_item(&filed(&[("goal", &goal.id)])).await.expect("raised");
  let follow = client.create_item(&raised(source.id, &[])).await.expect("raised");
  assert_eq!(follow.labels.get("goal"), Some(&goal.id));

  let late = client.create_item(&filed(&[])).await.expect("raised");
  let child = client.create_item(&raised(late.id, &[])).await.expect("raised");
  let grandchild = client.create_item(&raised(child.id, &[])).await.expect("raised");
  let other = client.create_item(&raised(late.id, &[("goal", &next.id)])).await.expect("raised");
  let fits_none = client.create_item(&raised(late.id, &[("goal", "none")])).await.expect("raised");
  let taken_off = client.create_item(&raised(late.id, &[("goal-by", "person")])).await.expect("raised");
  client
    .change_item(late.id, &relabelled(&[("goal", &goal.id)]))
    .await
    .expect("put under");

  for (item, expected) in [
    (child.id, Some(goal.id.as_str())),
    (grandchild.id, Some(goal.id.as_str())),
    (other.id, Some(next.id.as_str())),
    (fits_none.id, Some("none")),
    (taken_off.id, None),
  ] {
    assert_eq!(goal_of(&service, item).await.as_deref(), expected);
  }
}

#[tokio::test]
async fn a_move_keeps_a_person_s_placing_and_one_refusal_holds_back_no_other() {
  let service = Service::start().await;
  let client = service.client();
  let goal = client.create_goal(&new_goal(LIST, "Mend the roof")).await.expect("set");
  let placed = client.create_item(&filed(&[("goal-by", "person")])).await.expect("raised");
  let free = client.create_item(&filed(&[])).await.expect("raised");
  let moves = |ids: Vec<i64>, goal: Option<&str>, by_person| GoalMoves {
    ids,
    goal: Some(goal.map(str::to_owned)),
    by_person,
  };

  let answered = client
    .move_to_goal(&moves(vec![placed.id, 999, free.id], Some(&goal.id), false))
    .await
    .expect("answered");
  assert_eq!(answered.changed.iter().map(|item| item.id).collect::<Vec<_>>(), [free.id]);
  assert_eq!(
    answered.refused.iter().map(|one| one.code.as_str()).collect::<Vec<_>>(),
    ["placed-by-person", "not-found"]
  );
  let unknown = client.move_to_goal(&moves(vec![free.id], Some("gone"), false)).await.expect("answered");
  assert_eq!(unknown.refused[0].code, "unknown-goal");

  let by_person = client.move_to_goal(&moves(vec![placed.id], Some(&goal.id), true)).await.expect("moved");
  assert_eq!(by_person.changed[0].labels.get("goal-by").map(String::as_str), Some("person"));
  let off = client.move_to_goal(&moves(vec![placed.id], None, true)).await.expect("moved");
  assert_eq!(off.changed[0].labels.get("goal"), None);
  let unnamed = GoalMoves {
    ids: vec![free.id],
    ..GoalMoves::default()
  };
  assert_eq!(client.move_to_goal(&unnamed).await.expect_err("no goal").code(), Some("bad-request"));
}

#[tokio::test]
async fn the_unsorted_items_of_a_list_are_those_that_should_stand_under_a_goal() {
  let service = Service::start().await;
  let client = service.client();
  let raise = async |labels: &[(&str, &str)]| client.create_item(&filed(labels)).await.expect("raised").id;
  let goal = client.create_goal(&new_goal(LIST, "Mend the roof")).await.expect("set");
  let gone = client.create_goal(&new_goal(LIST, "Dropped later")).await.expect("set");

  let unnamed = raise(&[]).await;
  let under = raise(&[("goal", &goal.id)]).await;
  let orphaned = raise(&[("goal", &gone.id), ("goal-by", "person")]).await;
  raise(&[("goal", "none")]).await;
  raise(&[("goal-by", "person")]).await;
  client.delete_goal(&gone.id).await.expect("deleted");
  client.change_goal(&goal.id, &state(GoalState::Done)).await.expect("done");
  service.clock.advance(1);
  let after = client.create_item(&filed(&[])).await.expect("raised").id;
  let query = UnsortedQuery {
    scope: Some(LIST.into()),
    ..UnsortedQuery::default()
  };
  let ids = async |query: &UnsortedQuery| {
    let page = client.unsorted_items(query).await.expect("listed");
    page.items.into_iter().map(|item| item.id).collect::<Vec<_>>()
  };
  assert_eq!(ids(&query).await, [unnamed, orphaned, after]);
  let done_before_it_was_raised = GoalWhole {
    scope: Some(LIST.into()),
    account: None,
    title: goal.title,
    why: goal.why,
    due_at: None,
    state: GoalState::Done,
    position: goal.position,
    repositories: Vec::new(),
    set_by: goal.set_by,
    set_at: goal.set_at,
    changed_at: goal.set_at - 1,
  };
  client.put_goal(&goal.id, &done_before_it_was_raised).await.expect("written");
  assert_eq!(ids(&query).await, [unnamed, under, orphaned, after]);
  let held = UnsortedQuery {
    state: Some(ItemState::Held.to_string()),
    ..query
  };
  assert!(ids(&held).await.is_empty());
}

#[tokio::test]
async fn a_person_s_move_of_an_item_and_its_follow_up_marks_both_as_placed() {
  let service = Service::start().await;
  let client = service.client();
  let goal = client.create_goal(&new_goal(LIST, "Mend the roof")).await.expect("set");
  let source = client.create_item(&filed(&[])).await.expect("raised");
  let follow = NewItem {
    raised_by: Some(source.id),
    ..filed(&[])
  };
  let follow = client.create_item(&follow).await.expect("raised");

  let moves = GoalMoves {
    ids: vec![source.id, follow.id],
    goal: Some(Some(goal.id)),
    by_person: true,
  };
  let moved = client.move_to_goal(&moves).await.expect("moved");
  let placed: Vec<_> = moved
    .changed
    .iter()
    .map(|item| item.labels.get("goal-by").map(String::as_str))
    .collect();
  assert_eq!(placed, [Some("person"), Some("person")]);
}

#[tokio::test]
async fn a_goal_label_a_lease_holds_fixed_is_neither_moved_nor_inherited() {
  let service = Service::start().await;
  let client = service.client();
  let goal = client.create_goal(&new_goal(LIST, "Mend the roof")).await.expect("set");
  let source = client.create_item(&filed(&[])).await.expect("raised");
  let follow = NewItem {
    raised_by: Some(source.id),
    queue_name: "fixed".into(),
    ..filed(&[])
  };
  let follow = client.create_item(&follow).await.expect("raised");
  let approval = ItemChange {
    approval: Some(ApprovalGiven::default()),
    ..ItemChange::default()
  };
  service.approver().change_item(follow.id, &approval).await.expect("opened");
  let ask = LeaseAsk {
    queue_name: "fixed".into(),
    holder_name: "taker".into(),
    ttl_ms: 60_000,
    frozen: Some(Frozen {
      labels: vec!["goal".into()],
      ..Frozen::default()
    }),
    ..LeaseAsk::default()
  };
  client.take_lease(&ask, &AT_ONCE).await.expect("answered").expect("a lease");

  let moves = GoalMoves {
    ids: vec![follow.id],
    goal: Some(Some(goal.id.clone())),
    by_person: true,
  };
  let answered = client.move_to_goal(&moves).await.expect("answered");
  assert_eq!(answered.refused[0].code, "item-frozen");
  client
    .change_item(source.id, &relabelled(&[("goal", &goal.id)]))
    .await
    .expect("the source moves");
  assert_eq!(goal_of(&service, follow.id).await, None);
}
