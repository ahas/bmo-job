//! The routes: each reads its request into the contract's types and answers what the store answers.

use std::collections::HashSet;
use std::future::Future;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use bmo_job_client::{
  ClosesMove, EndedItemsQuery, Goal, GoalChange, GoalMoves, GoalQuery, GoalRead, GoalWhole, Health,
  ItemChange, ItemsRelabel, ItemsRelabeled, LabelValuesBody, LabelValuesQuery, LeaseAsk, LeaseQuery,
  LeaseRenewal, LeaseWait, NewEvent, NewGoal, NewHold, NewItem, NewNote, NewQuestion, NewReply, NewReport,
  NewReview, NewSubscription, NewTag, Page, PageQuery, QuestionChange, QuestionQuery, QueueChange,
  QueueQuery, ReviewQuery, ScopeDeletion, ScopeRoom, SubscriptionChange, SubscriptionQuery, TagChange,
  TagQuery, UnsortedQuery, WaitQuery,
};
use serde::Serialize;
use tokio::time::Instant;

use super::App;
use super::extract::{InBody, InItemsQuery, InPath, InQuery, ItemsQuery};
use super::port::{self, PortError};
use super::stream;
use crate::access::Caller;
use crate::refusal::Refusal;
use crate::relations::{
  EDITOR, ITEMS_OBJECT, SERVICE_OBJECT, Tuple, VIEWER, forbidden, goal_object, item_object, queue_object,
  tag_object,
};
use crate::store::{Store, refused, wait_span};
use bmo_job_client::Code;
use bmo_job_client::ItemRefused;
use bmo_job_client::ItemRewrite;

type Answer = Result<Response, Refusal>;

fn ok<T: Serialize>(value: T) -> Answer {
  Ok(Json(value).into_response())
}

fn created<T: Serialize>(value: T) -> Answer {
  Ok((StatusCode::CREATED, Json(value)).into_response())
}

fn none() -> Answer {
  Ok(StatusCode::NO_CONTENT.into_response())
}

pub(super) fn routes() -> Router<App> {
  Router::new()
    .route("/health", get(health))
    .route("/events", get(stream::events).post(publish))
    .route("/events/{eventId}", patch(keep_event).put(keep_event).delete(keep_event))
    .route("/items", get(items).post(create_item).patch(relabel_items))
    .route("/ended-items", get(ended_items))
    .route("/items/{itemId}", get(item).patch(change_item).delete(keep_item))
    .route("/tags", get(tags).post(create_tag))
    .route("/tags/{tagId}", patch(change_tag).delete(delete_tag))
    .route("/goals", get(goals).post(create_goal))
    .route("/goals/{goalId}", get(goal).patch(change_goal).put(put_goal).delete(delete_goal))
    .route("/items/{itemId}/closes", get(item_closes).post(move_closes))
    .route("/rooms/{chat}/holdings", get(port::holdings))
    .route(
      "/room-moves",
      post(port::move_room).layer(DefaultBodyLimit::max(port::ROOM_MOVE_BODY_LIMIT)),
    )
    .route("/questions/open", get(port::open_questions))
    .route("/question", post(port::settle))
    .route("/question-talk", post(port::talk))
    .route("/queue/moved", post(port::queue_moved))
    .route("/items/{itemId}/rewrites", get(rewrites).post(rewrite_item))
    .route("/items/{itemId}/notes", get(notes).post(add_note))
    .route("/items/{itemId}/notes/{noteId}", delete(delete_note))
    .route("/items/{itemId}/reports", get(reports).post(add_report))
    .route(
      "/items/{itemId}/reports/{reportId}",
      patch(keep_report).put(keep_report).delete(keep_report),
    )
    .route("/items/{itemId}/reviews", get(reviews).post(add_review))
    .route(
      "/items/{itemId}/reviews/{reviewId}",
      patch(keep_review).put(keep_review).delete(keep_review),
    )
    .route("/label-values", get(label_values_list))
    .route(
      "/label-values/{key}",
      get(label_values).put(put_label_values).delete(delete_label_values),
    )
    .route("/queues", get(queues))
    .route("/queues/{queueName}", get(queue).patch(change_queue))
    .route("/queues/{queueName}/holds", post(add_hold))
    .route("/queues/{queueName}/holds/{holdId}", delete(release_hold))
    .route("/leases", get(leases).post(take_lease))
    .route("/leases/{leaseId}", get(lease).patch(renew_lease).delete(release_lease))
    .route("/questions", get(questions).post(ask))
    .route("/questions/{questionId}", get(question).patch(change_question))
    .route("/questions/{questionId}/replies", get(replies).post(reply))
    .route("/subscriptions", get(subscriptions).post(subscribe))
    .route(
      "/subscriptions/{subscriptionId}",
      get(subscription).patch(change_subscription).delete(unsubscribe),
    )
    .route("/goal-moves", post(move_to_goal))
    .route("/unsorted-items", get(unsorted_items))
    .route("/scopes/{scope}", get(scope).delete(delete_scope))
    .route("/scopes/{scope}/room", put(set_scope_room))
}

/// Reads until the page holds something or the wait runs out, woken by each change the store commits.
async fn waited<T, F, Fut>(store: &Store, wait: Duration, read: F) -> Result<Page<T>, Refusal>
where
  F: Fn() -> Fut,
  Fut: Future<Output = Result<Page<T>, Refusal>>,
{
  let deadline = Instant::now() + wait;
  let mut changes = store.changes();
  loop {
    changes.borrow_and_update();
    let page = read().await?;
    if !page.items.is_empty() || Instant::now() >= deadline {
      return Ok(page);
    }
    if tokio::time::timeout_at(deadline, changes.changed()).await.is_err() {
      return read().await;
    }
  }
}

async fn health() -> Answer {
  ok(Health {
    ready: true,
    reason: None,
    version: crate::VERSION.to_owned(),
  })
}

async fn publish(State(app): State<App>, InBody(event): InBody<NewEvent>) -> Answer {
  created(app.store.publish(&event.kind, event.data).await?)
}

/// Which of `asked`, each an item or none for the service as a whole, the person of `account` holds
/// `relation` on.
async fn held(
  app: &App,
  account: i64,
  relation: &'static str,
  asked: &[Option<i64>],
) -> Result<Vec<bool>, Refusal> {
  let tuples: Vec<Tuple> = asked
    .iter()
    .map(|item| {
      let object = item.map_or_else(|| SERVICE_OBJECT.to_owned(), item_object);
      Tuple::person(account, relation, object)
    })
    .collect();
  app.relations.checks(&tuples).await
}

/// The page narrowed to what the person the call acts for views, each entry judged by the item `item_of` names;
/// a call made for the platform sees the page whole.
async fn viewed<T>(
  app: &App,
  caller: &Caller,
  mut page: Page<T>,
  item_of: impl Fn(&T) -> Option<i64>,
) -> Result<Page<T>, Refusal> {
  let Some(account) = caller.acting else {
    return Ok(page);
  };
  let asked: Vec<Option<i64>> = page.items.iter().map(&item_of).collect();
  let mut views = held(app, account, VIEWER, &asked).await?.into_iter();
  page.items.retain(|_| views.next().unwrap_or(false));
  Ok(page)
}

async fn items(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InItemsQuery(query): InItemsQuery,
) -> Result<Response, PortError> {
  match query {
    ItemsQuery::List(query) => {
      let page = viewed(&app, &caller, app.store.items(&query).await?, |item| Some(item.id)).await?;
      Ok(Json(page).into_response())
    }
    ItemsQuery::Open => {
      if let Some(account) = caller.acting {
        app
          .relations
          .require(account, VIEWER, SERVICE_OBJECT.to_owned(), "the job service")
          .await?;
      }
      port::open_items(State(app)).await
    }
  }
}

// How many items one question to the account service asks about.
const CHECKED_AT_ONCE: usize = 500;

// A person who views every item is answered as the query picks; any other is answered, and counted, what they view.
async fn ended_items(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InQuery(query): InQuery<EndedItemsQuery>,
) -> Answer {
  let mut ended = app.store.ended(&query).await?;
  if let Some(account) = caller.acting {
    let every = Tuple::person(account, VIEWER, ITEMS_OBJECT.to_owned());
    if app.relations.checks(&[every]).await? != [true] {
      let mut viewed = HashSet::new();
      for ids in ended.ids().chunks(CHECKED_AT_ONCE) {
        let asked: Vec<Option<i64>> = ids.iter().copied().map(Some).collect();
        let views = held(&app, account, VIEWER, &asked).await?;
        viewed.extend(ids.iter().zip(views).filter_map(|(id, views)| views.then_some(*id)));
      }
      ended.retain(&viewed);
    }
  }
  ok(app.store.ended_items(&ended).await?)
}

async fn create_item(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InBody(item): InBody<NewItem>,
) -> Answer {
  if let Some(account) = caller.acting {
    if item.account.is_some_and(|owner| owner != account) {
      app
        .relations
        .require(account, EDITOR, SERVICE_OBJECT.to_owned(), "the job service")
        .await?;
    }
    if let Some(from) = item.raised_by {
      app
        .relations
        .require(account, VIEWER, item_object(from), &format!("item {from}"))
        .await?;
    }
  }
  let unattended = app.unattended.matched(&item.labels).map(str::to_owned);
  let relations = &app.relations;
  // A person's owner is written before the raise is kept, since nobody else reaches the item without it. The
  // platform's own is written as the account service answers: no one loses a reach by its absence, and the owners
  // still unwritten are written again until each is (docs/api.md, "Access").
  let own = async |id: i64, owner: Option<i64>| {
    let written = relations.write(&Tuple::owner(owner, item_object(id))).await;
    match owner {
      Some(_) => written.map_err(Refusal::from),
      None => Ok(written.unwrap_or(false)),
    }
  };
  created(app.store.create_item(item, unattended.as_deref(), &caller, own).await?)
}

async fn item(State(app): State<App>, InPath(item_id): InPath<i64>) -> Answer {
  ok(app.store.item(item_id).await?)
}

/// Narrows the items each goal lists to those the person the call acts for views.
async fn viewed_goal_items(app: &App, caller: &Caller, goals: &mut [Goal]) -> Result<(), Refusal> {
  let Some(account) = caller.acting else {
    return Ok(());
  };
  let asked: Vec<Option<i64>> = goals
    .iter()
    .flat_map(|goal| goal.items.iter().flatten())
    .map(|item| Some(item.id))
    .collect();
  let mut views = held(app, account, VIEWER, &asked).await?.into_iter();
  for items in goals.iter_mut().filter_map(|goal| goal.items.as_mut()) {
    items.retain(|_| views.next().unwrap_or(false));
  }
  Ok(())
}

// The whole list is read before it is narrowed, so another account's goals never crowd out a person's own.
async fn goals(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InQuery(query): InQuery<GoalQuery>,
) -> Answer {
  let mut goals = app.store.goals(&query).await?;
  if let Some(account) = caller.acting {
    let asked: Vec<Tuple> =
      goals.iter().map(|goal| Tuple::person(account, VIEWER, goal_object(&goal.id))).collect();
    let mut views = app.relations.checks(&asked).await?.into_iter();
    goals.retain(|_| views.next().unwrap_or(false));
  }
  viewed_goal_items(&app, &caller, &mut goals).await?;
  ok(Page {
    items: goals,
    more: false,
  })
}

/// Writes the person of `account` as the owner of a goal, before the goal is kept: nobody else reaches it.
async fn own_goal(app: &App, id: &str, account: i64) -> Result<(), Refusal> {
  app.relations.write(&Tuple::owner(Some(account), goal_object(id))).await?;
  Ok(())
}

// A person sets a goal in their own list; in another account's or a scope's only with editor on the service.
async fn create_goal(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InBody(mut goal): InBody<NewGoal>,
) -> Answer {
  if let Some(account) = caller.acting {
    if goal.scope.is_none() && goal.account.is_none() {
      goal.account = Some(account);
    }
    if goal.scope.is_some() || goal.account != Some(account) {
      app
        .relations
        .require(account, EDITOR, SERVICE_OBJECT.to_owned(), "the job service")
        .await?;
    }
  }
  let own = async |id: &str, account: i64| own_goal(&app, id, account).await;
  created(app.store.create_goal(goal, &caller, own).await?)
}

async fn goal(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(goal_id): InPath<String>,
  InQuery(read): InQuery<GoalRead>,
) -> Answer {
  let mut goal = app.store.goal(&goal_id, read.items.unwrap_or(false)).await?;
  viewed_goal_items(&app, &caller, std::slice::from_mut(&mut goal)).await?;
  ok(goal)
}

async fn change_goal(
  State(app): State<App>,
  InPath(goal_id): InPath<String>,
  InBody(change): InBody<GoalChange>,
) -> Answer {
  ok(app.store.change_goal(&goal_id, change).await?)
}

async fn put_goal(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(goal_id): InPath<String>,
  InBody(goal): InBody<GoalWhole>,
) -> Answer {
  if caller.acting.is_some() {
    return Err(
      Refusal::new(Code::Forbidden, "A goal is not written whole for a person.")
        .who_may("A unit calling as itself.")
        .next("Set it with POST /goals, or change it with PATCH."),
    );
  }
  let own = async |id: &str, account: i64| own_goal(&app, id, account).await;
  ok(app.store.put_goal(&goal_id, goal, own).await?)
}

async fn delete_goal(State(app): State<App>, InPath(goal_id): InPath<String>) -> Answer {
  app.store.delete_goal(&goal_id).await?;
  none()
}

// The whole list is read before it is narrowed, as the goals are.
async fn tags(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InQuery(query): InQuery<TagQuery>,
) -> Answer {
  let mut tags = app.store.tags(&query).await?;
  if let Some(account) = caller.acting {
    let asked: Vec<Tuple> =
      tags.iter().map(|tag| Tuple::person(account, VIEWER, tag_object(&tag.id))).collect();
    let mut views = app.relations.checks(&asked).await?.into_iter();
    tags.retain(|_| views.next().unwrap_or(false));
  }
  ok(Page {
    items: tags,
    more: false,
  })
}

// A person makes a tag in their own list; in another account's only with editor on the service.
async fn create_tag(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InBody(mut tag): InBody<NewTag>,
) -> Answer {
  if let Some(account) = caller.acting
    && *tag.account.get_or_insert(account) != account
  {
    app
      .relations
      .require(account, EDITOR, SERVICE_OBJECT.to_owned(), "the job service")
      .await?;
  }
  let own = async |id: &str, account: i64| {
    app.relations.write(&Tuple::owner(Some(account), tag_object(id))).await?;
    Ok(())
  };
  created(app.store.create_tag(tag, own).await?)
}

async fn change_tag(
  State(app): State<App>,
  InPath(tag_id): InPath<String>,
  InBody(change): InBody<TagChange>,
) -> Answer {
  ok(app.store.change_tag(&tag_id, change).await?)
}

async fn delete_tag(State(app): State<App>, InPath(tag_id): InPath<String>) -> Answer {
  app.store.delete_tag(&tag_id).await?;
  none()
}

/// The items of `ids` the person of `account` may change, and each other one refused as forbidden.
async fn editable(app: &App, account: i64, ids: &[i64]) -> Result<(Vec<i64>, Vec<ItemRefused>), Refusal> {
  let asked: Vec<Option<i64>> = ids.iter().copied().map(Some).collect();
  let edits = held(app, account, EDITOR, &asked).await?;
  let mut allowed = Vec::new();
  let mut denied = Vec::new();
  for (id, edits) in ids.iter().copied().zip(edits) {
    if edits {
      allowed.push(id);
    } else {
      denied.push(refused(id, forbidden(account, EDITOR, &item_object(id), &format!("item {id}"))));
    }
  }
  Ok((allowed, denied))
}

// A person's relabel changes only the items they hold editor on; each other one is refused as forbidden.
async fn relabel_items(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InBody(mut relabel): InBody<ItemsRelabel>,
) -> Answer {
  let Some(account) = caller.acting else {
    return ok(app.store.relabel_items(relabel, &caller).await?);
  };
  let (allowed, denied) = editable(&app, account, &relabel.ids).await?;
  if allowed.is_empty() && !denied.is_empty() {
    return ok(ItemsRelabeled {
      changed: Vec::new(),
      refused: denied,
    });
  }
  relabel.ids = allowed;
  let mut answered = app.store.relabel_items(relabel, &caller).await?;
  answered.refused.extend(denied);
  ok(answered)
}

// A person moves only the items they hold editor on, as with a relabel.
async fn move_to_goal(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InBody(mut moves): InBody<GoalMoves>,
) -> Answer {
  let Some(account) = caller.acting else {
    return ok(app.store.move_to_goal(moves, &caller).await?);
  };
  let (allowed, denied) = editable(&app, account, &moves.ids).await?;
  if allowed.is_empty() && !denied.is_empty() {
    return ok(ItemsRelabeled {
      changed: Vec::new(),
      refused: denied,
    });
  }
  moves.ids = allowed;
  let mut answered = app.store.move_to_goal(moves, &caller).await?;
  answered.refused.extend(denied);
  ok(answered)
}

// The whole list is read before it is narrowed to what the person views.
async fn unsorted_items(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InQuery(mut query): InQuery<UnsortedQuery>,
) -> Answer {
  if query.scope.is_none() && query.account.is_none() {
    query.account = caller.acting;
  }
  let page = Page {
    items: app.store.unsorted_items(&query).await?,
    more: false,
  };
  ok(viewed(&app, &caller, page, |item| Some(item.id)).await?)
}

async fn change_item(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(item_id): InPath<i64>,
  InBody(change): InBody<ItemChange>,
) -> Answer {
  ok(app.store.change_item(item_id, change, &caller).await?)
}

async fn item_closes(State(app): State<App>, InPath(item_id): InPath<i64>) -> Answer {
  ok(app.store.closes(item_id).await?)
}

// Where an item's closes stand is moved by this route alone, and what a caller may move is read from who its
// token names (docs/api.md, Items, "Where its closes stand").
async fn move_closes(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(item_id): InPath<i64>,
  InBody(moves): InBody<ClosesMove>,
) -> Answer {
  ok(app.store.move_closes(item_id, &moves.closes, &caller).await?)
}

// An item is closed, never deleted (docs/api.md, Items, "Closed, never deleted").
async fn keep_item(InPath(item_id): InPath<i64>) -> Refusal {
  Refusal::new(
    Code::RecordKept,
    format!("Item {item_id} is never deleted: an item is closed and stays readable."),
  )
  .who_may("nobody")
  .next(format!(
    "Whoever ordered the item closes it with PATCH /items/{item_id} and state dropped, or done or merged where \
     its work is."
  ))
}

// A report, a review entry and an event stay as they were written (docs/api.md, Items, "Closed, never deleted").
async fn keep_report(InPath((item_id, report_id)): InPath<(i64, i64)>) -> Refusal {
  Refusal::new(
    Code::RecordKept,
    format!(
      "Report {report_id} of item {item_id} is kept as it was written: nobody may change or delete it."
    ),
  )
  .who_may("nobody")
  .next(format!("Say what changed in a new report, POST /items/{item_id}/reports."))
}

async fn keep_review(InPath((item_id, review_id)): InPath<(i64, i64)>) -> Refusal {
  Refusal::new(
    Code::RecordKept,
    format!(
      "Review entry {review_id} of item {item_id} is kept as it was written: nobody may change or delete it."
    ),
  )
  .who_may("nobody")
  .next(format!("Say what changed in a new entry, POST /items/{item_id}/reviews."))
}

async fn keep_event(InPath(event_id): InPath<i64>) -> Refusal {
  Refusal::new(
    Code::RecordKept,
    format!("Event {event_id} is the service's own record of a change: nobody may change or delete it."),
  )
  .who_may("nobody")
  .next("Make the change itself; the event its own write makes tells it.")
}

async fn rewrites(
  State(app): State<App>,
  InPath(item_id): InPath<i64>,
  InQuery(query): InQuery<WaitQuery>,
) -> Answer {
  let wait = wait_span(query.wait_ms)?;
  let store = &app.store;
  ok(waited(store, wait, || store.rewrites(item_id, query.after, query.limit)).await?)
}

async fn rewrite_item(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(item_id): InPath<i64>,
  InBody(rewrite): InBody<ItemRewrite>,
) -> Answer {
  ok(app.store.rewrite_item(item_id, rewrite, &caller).await?)
}

async fn notes(
  State(app): State<App>,
  InPath(item_id): InPath<i64>,
  InQuery(query): InQuery<WaitQuery>,
) -> Answer {
  let wait = wait_span(query.wait_ms)?;
  let store = &app.store;
  ok(waited(store, wait, || store.notes(item_id, query.after, query.limit)).await?)
}

async fn add_note(
  State(app): State<App>,
  InPath(item_id): InPath<i64>,
  InBody(note): InBody<NewNote>,
) -> Answer {
  created(app.store.add_note(item_id, note).await?)
}

async fn delete_note(State(app): State<App>, InPath((item_id, note_id)): InPath<(i64, i64)>) -> Answer {
  app.store.delete_note(item_id, note_id).await?;
  none()
}

async fn reports(
  State(app): State<App>,
  InPath(item_id): InPath<i64>,
  InQuery(query): InQuery<PageQuery>,
) -> Answer {
  ok(app.store.reports(item_id, query.after, query.limit).await?)
}

async fn add_report(
  State(app): State<App>,
  InPath(item_id): InPath<i64>,
  InBody(report): InBody<NewReport>,
) -> Answer {
  created(app.store.add_report(item_id, report).await?)
}

async fn reviews(
  State(app): State<App>,
  InPath(item_id): InPath<i64>,
  InQuery(query): InQuery<ReviewQuery>,
) -> Answer {
  ok(app.store.reviews(item_id, &query).await?)
}

async fn add_review(
  State(app): State<App>,
  InPath(item_id): InPath<i64>,
  InBody(review): InBody<NewReview>,
) -> Answer {
  created(app.store.add_review(item_id, review).await?)
}

async fn label_values_list(State(app): State<App>, InQuery(query): InQuery<LabelValuesQuery>) -> Answer {
  ok(app.store.label_values_list(&query).await?)
}

async fn label_values(State(app): State<App>, InPath(key): InPath<String>) -> Answer {
  ok(app.store.label_values(&key).await?)
}

async fn put_label_values(
  State(app): State<App>,
  InPath(key): InPath<String>,
  InBody(body): InBody<LabelValuesBody>,
) -> Answer {
  ok(app.store.put_label_values(&key, body).await?)
}

async fn delete_label_values(State(app): State<App>, InPath(key): InPath<String>) -> Answer {
  app.store.delete_label_values(&key).await?;
  none()
}

// A person's list holds the queues they view; the platform's holds every one.
async fn queues(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InQuery(query): InQuery<QueueQuery>,
) -> Answer {
  let mut page = app.store.queues(&query).await?;
  if let Some(account) = caller.acting {
    let asked: Vec<Tuple> = page
      .items
      .iter()
      .map(|queue| Tuple::person(account, VIEWER, queue_object(&queue.name)))
      .collect();
    let mut views = app.relations.checks(&asked).await?.into_iter();
    page.items.retain(|_| views.next().unwrap_or(false));
  }
  ok(page)
}

async fn queue(State(app): State<App>, InPath(name): InPath<String>) -> Answer {
  ok(app.store.queue(&name).await?)
}

async fn change_queue(
  State(app): State<App>,
  InPath(name): InPath<String>,
  InBody(change): InBody<QueueChange>,
) -> Answer {
  ok(app.store.change_queue(&name, change).await?)
}

async fn add_hold(
  State(app): State<App>,
  InPath(name): InPath<String>,
  InBody(hold): InBody<NewHold>,
) -> Answer {
  created(app.store.add_hold(&name, hold).await?)
}

async fn release_hold(State(app): State<App>, InPath((name, hold_id)): InPath<(String, i64)>) -> Answer {
  ok(app.store.release_hold(&name, hold_id).await?)
}

async fn take_lease(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InQuery(wait): InQuery<LeaseWait>,
  InBody(ask): InBody<LeaseAsk>,
) -> Answer {
  let deadline = Instant::now() + wait_span(wait.wait_ms)?;
  let mut changes = app.store.changes();
  loop {
    changes.borrow_and_update();
    if let Some(lease) = app.store.take_lease(&ask, &caller).await? {
      return created(lease);
    }
    if Instant::now() >= deadline || tokio::time::timeout_at(deadline, changes.changed()).await.is_err() {
      return none();
    }
  }
}

async fn leases(State(app): State<App>, InQuery(query): InQuery<LeaseQuery>) -> Answer {
  ok(app.store.leases(&query).await?)
}

async fn lease(State(app): State<App>, InPath(lease_id): InPath<i64>) -> Answer {
  ok(app.store.lease(lease_id).await?)
}

async fn renew_lease(
  State(app): State<App>,
  InPath(lease_id): InPath<i64>,
  InBody(renewal): InBody<LeaseRenewal>,
) -> Answer {
  ok(app.store.renew_lease(lease_id, renewal).await?)
}

async fn release_lease(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(lease_id): InPath<i64>,
) -> Answer {
  app.store.release_lease(lease_id, &caller).await?;
  none()
}

async fn questions(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InQuery(query): InQuery<QuestionQuery>,
) -> Answer {
  ok(viewed(&app, &caller, app.store.questions(&query).await?, |question| question.item_id).await?)
}

// A person asks about an item they hold editor on, or, of no item, on the service.
async fn ask(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InBody(question): InBody<NewQuestion>,
) -> Answer {
  if let Some(account) = caller.acting {
    let edits = held(&app, account, EDITOR, &[question.item_id]).await?;
    if !edits.first().copied().unwrap_or(false) {
      let (object, what) = match question.item_id {
        Some(id) => (item_object(id), format!("item {id}")),
        None => (SERVICE_OBJECT.to_owned(), "the job service".to_owned()),
      };
      return Err(forbidden(account, EDITOR, &object, &what));
    }
  }
  created(app.store.ask(question, &caller).await?)
}

async fn question(State(app): State<App>, InPath(question_id): InPath<i64>) -> Answer {
  ok(app.store.question(question_id).await?)
}

async fn change_question(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(question_id): InPath<i64>,
  InBody(change): InBody<QuestionChange>,
) -> Answer {
  ok(app.store.change_question(question_id, change, &caller).await?)
}

async fn replies(
  State(app): State<App>,
  InPath(question_id): InPath<i64>,
  InQuery(query): InQuery<WaitQuery>,
) -> Answer {
  let wait = wait_span(query.wait_ms)?;
  let store = &app.store;
  ok(waited(store, wait, || store.replies(question_id, query.after, query.limit)).await?)
}

async fn reply(
  State(app): State<App>,
  Extension(caller): Extension<Caller>,
  InPath(question_id): InPath<i64>,
  InBody(reply): InBody<NewReply>,
) -> Answer {
  created(app.store.reply(question_id, reply, &caller).await?)
}

async fn subscriptions(State(app): State<App>, InQuery(query): InQuery<SubscriptionQuery>) -> Answer {
  ok(app.store.subscriptions(&query).await?)
}

async fn subscribe(State(app): State<App>, InBody(subscription): InBody<NewSubscription>) -> Answer {
  created(app.store.subscribe(subscription).await?)
}

async fn subscription(State(app): State<App>, InPath(subscription_id): InPath<i64>) -> Answer {
  ok(app.store.subscription(subscription_id).await?)
}

async fn change_subscription(
  State(app): State<App>,
  InPath(subscription_id): InPath<i64>,
  InBody(change): InBody<SubscriptionChange>,
) -> Answer {
  ok(app.store.change_subscription(subscription_id, change).await?)
}

async fn unsubscribe(State(app): State<App>, InPath(subscription_id): InPath<i64>) -> Answer {
  app.store.unsubscribe(subscription_id).await?;
  none()
}

async fn scope(State(app): State<App>, InPath(scope): InPath<String>) -> Answer {
  ok(app.store.scope(&scope).await?)
}

async fn set_scope_room(
  State(app): State<App>,
  InPath(scope): InPath<String>,
  InBody(room): InBody<ScopeRoom>,
) -> Answer {
  app.store.set_scope_room(&scope, room.room_id).await?;
  none()
}

async fn delete_scope(
  State(app): State<App>,
  InPath(scope): InPath<String>,
  InQuery(deletion): InQuery<ScopeDeletion>,
) -> Answer {
  ok(app.store.delete_scope(&scope, deletion.dry_run.unwrap_or(false)).await?)
}
