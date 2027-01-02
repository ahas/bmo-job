//! The client: one call for every route the service serves.

use std::time::Duration;

use futures_util::{Stream, StreamExt};
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderValue};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use sse_stream::SseStream;
use url::Url;

use crate::codes::ErrorBody;
use crate::events::{Event, EventQuery, NewEvent};
use crate::goals::{
  Goal, GoalChange, GoalMoves, GoalQuery, GoalRead, GoalWhole, NewGoal, UnsortedItem, UnsortedQuery,
};
use crate::health::Health;
use crate::items::{
  Close, ClosesMove, EndedItems, EndedItemsQuery, Item, ItemChange, ItemQuery, ItemsRelabel,
  ItemsRelabeled, NewItem,
};
use crate::label_values::{LabelValues, LabelValuesBody, LabelValuesQuery};
use crate::leases::{Lease, LeaseAsk, LeaseQuery, LeaseRenewal, LeaseWait};
use crate::notes::{NewNote, Note, WaitQuery};
use crate::page::{Page, PageQuery};
use crate::questions::{NewQuestion, NewReply, Question, QuestionChange, QuestionQuery, Reply};
use crate::queues::{NewHold, Queue, QueueChange, QueueQuery};
use crate::reports::{NewReport, Report};
use crate::reviews::{NewReview, Review, ReviewQuery};
use crate::rewrites::{ItemRewrite, Rewrite};
use crate::scopes::{ScopeDeletion, ScopeHolding, ScopeRoom};
use crate::subscriptions::{NewSubscription, Subscription, SubscriptionChange, SubscriptionQuery};
use crate::tags::{NewTag, Tag, TagChange, TagQuery};

/// How often a quiet connection to the service is probed, so a service gone is told from one still answering.
const KEEP_ALIVE: Duration = Duration::from_secs(30);

/// What a call came to short of the route's answer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ClientFailure {
  /// Nothing answered at the service's address, or the connection broke before its answer was whole.
  #[error("the job service could not be reached: {0}")]
  Unreachable(String),
  /// The service answered with a status other than the route's, and the error body where it sent one.
  #[error("the job service answered {status}: {}", answer.as_ref().map_or(body.as_str(), |answer| answer.error.as_str()))]
  Answered {
    status: u16,
    answer: Option<Box<ErrorBody>>,
    body: String,
  },
  /// The answer was not of the route's shape.
  #[error("the job service's answer could not be read: {0}")]
  Unreadable(String),
}

impl ClientFailure {
  /// The refusal the service answered, where it answered one in the error shape.
  pub fn refusal(&self) -> Option<&ErrorBody> {
    match self {
      Self::Answered {
        answer: Some(answer),
        ..
      } => Some(answer),
      _ => None,
    }
  }

  /// The code the service refused with, where it answered one.
  pub fn code(&self) -> Option<&str> {
    self.refusal().map(|answer| answer.code.as_str())
  }

  /// The status the service answered with, where it answered.
  pub fn status(&self) -> Option<u16> {
    match self {
      Self::Answered { status, .. } => Some(*status),
      _ => None,
    }
  }

  /// Whether the service gave no answer: nothing at its address, a connection that broke, or a 5xx a restarting
  /// service or a proxy before it answers. A restart is no answer, so such a call may be made again; any other
  /// failure is the service's own answer.
  pub fn is_unanswered(&self) -> bool {
    match self {
      Self::Unreachable(_) => true,
      Self::Answered { status, .. } => *status >= 500,
      Self::Unreadable(_) => false,
    }
  }
}

/// The header naming the person a call acts for, by their account's id; a call naming none acts for the platform
/// (docs/api.md, "Access").
pub const ACTING_HEADER: &str = "Acting-Account";

/// A client of one job service, at its address and with its token, acting for the platform or for one person.
#[derive(Debug, Clone)]
pub struct JobClient {
  base: Url,
  token: String,
  second: Option<String>,
  acting: Option<i64>,
  http: reqwest::Client,
}

impl JobClient {
  /// A client of the service whose routes stand at `base`, sending `token` as its bearer token.
  pub fn new(base: &str, token: impl Into<String>) -> Result<Self, ClientFailure> {
    let mut base =
      Url::parse(base).map_err(|error| ClientFailure::Unreachable(format!("{base}: {error}")))?;
    if base.cannot_be_a_base() {
      return Err(ClientFailure::Unreachable(format!("{base} cannot carry paths")));
    }
    if !base.path().ends_with('/') {
      let path = format!("{}/", base.path());
      base.set_path(&path);
    }
    // The road is the base's: the job's socket where one answers beside the port of its address on
    // this machine, the address itself everywhere else.
    let http =
      bmo_app_transport::apply(reqwest::Client::builder().tcp_keepalive(KEEP_ALIVE), base.as_str())
        .build()
        .map_err(|error| ClientFailure::Unreachable(error.to_string()))?;
    Ok(Self {
      base,
      token: token.into(),
      second: None,
      acting: None,
      http,
    })
  }

  /// The same client making a call once more under `token` where the service refuses its first bearer 401 or
  /// 403: a unit's key standing first, the token it was handed behind it.
  pub fn falling_back_to(self, token: impl Into<String>) -> Self {
    let token = token.into();

    Self {
      second: Some(token).filter(|second| *second != self.token),
      ..self
    }
  }

  /// The same client acting for the person of `account`, whose relations judge every call it makes.
  pub fn acting_for(self, account: i64) -> Self {
    Self {
      acting: Some(account),
      ..self
    }
  }

  /// The request with the bearer token and, where the client acts for a person, that person's account.
  fn authorized(&self, request: RequestBuilder) -> RequestBuilder {
    let request = request.header(AUTHORIZATION, format!("Bearer {}", self.token));
    match self.acting {
      Some(account) => request.header(ACTING_HEADER, account.to_string()),
      None => request,
    }
  }

  /// The address of the route whose path is `segments`, each written as one path segment.
  fn url(&self, segments: &[&str]) -> Url {
    let mut url = self.base.clone();
    {
      let mut path = url.path_segments_mut().expect("the base carries paths");
      path.pop_if_empty();
      path.extend(segments);
    }
    url
  }

  fn request(&self, method: reqwest::Method, segments: &[&str]) -> RequestBuilder {
    self.authorized(self.http.request(method, self.url(segments)))
  }

  fn get(&self, segments: &[&str]) -> RequestBuilder {
    self.request(reqwest::Method::GET, segments)
  }

  fn post(&self, segments: &[&str]) -> RequestBuilder {
    self.request(reqwest::Method::POST, segments)
  }

  fn patch(&self, segments: &[&str]) -> RequestBuilder {
    self.request(reqwest::Method::PATCH, segments)
  }

  fn delete(&self, segments: &[&str]) -> RequestBuilder {
    self.request(reqwest::Method::DELETE, segments)
  }

  /// Readiness and version.
  pub async fn health(&self) -> Result<Health, ClientFailure> {
    self.answer(self.get(&["health"])).await
  }

  /// A page of the event stream.
  pub async fn events_page(&self, query: &EventQuery) -> Result<Page<Event>, ClientFailure> {
    self.answer(self.get(&["events"]).query(query).header(ACCEPT, "application/json")).await
  }

  /// The event stream, read as it comes, from past `last_event_id` where one is given. It ends when the
  /// service closes it.
  pub async fn event_stream(
    &self,
    query: &EventQuery,
    last_event_id: Option<i64>,
  ) -> Result<impl Stream<Item = Result<Event, ClientFailure>> + Send + 'static, ClientFailure> {
    let mut request = self
      .authorized(self.http.get(self.url(&["events"])))
      .header(ACCEPT, "text/event-stream")
      .query(query);
    if let Some(id) = last_event_id {
      request = request.header("Last-Event-ID", id.to_string());
    }
    let response = self.sent(request).await?;
    let response = expected(response, &[StatusCode::OK]).await?;
    let events = SseStream::from_bytes_stream(response.bytes_stream()).filter_map(|sse| async move {
      match sse {
        Err(error) => Some(Err(ClientFailure::Unreadable(error.to_string()))),
        // A comment line keeps the stream open and carries no event.
        Ok(sse) => sse.data.map(|data| {
          serde_json::from_str::<Event>(&data).map_err(|error| ClientFailure::Unreadable(error.to_string()))
        }),
      }
    });
    Ok(events)
  }

  /// Publishes an event of a process of the service's own.
  pub async fn publish_event(&self, event: &NewEvent) -> Result<Event, ClientFailure> {
    self.answer(self.post(&["events"]).json(event)).await
  }

  /// Items in queue order.
  pub async fn items(&self, query: &ItemQuery) -> Result<Page<Item>, ClientFailure> {
    self.answer(self.get(&["items"]).query(query)).await
  }

  /// The ended items, grouped and paged.
  pub async fn ended_items(&self, query: &EndedItemsQuery) -> Result<EndedItems, ClientFailure> {
    self.answer(self.get(&["ended-items"]).query(query)).await
  }

  /// Raises an item.
  pub async fn create_item(&self, item: &NewItem) -> Result<Item, ClientFailure> {
    self.answer(self.post(&["items"]).json(item)).await
  }

  /// One item.
  pub async fn item(&self, item_id: i64) -> Result<Item, ClientFailure> {
    self.answer(self.get(&["items", &item_id.to_string()])).await
  }

  /// Changes several items' labels at once.
  pub async fn relabel_items(&self, relabel: &ItemsRelabel) -> Result<ItemsRelabeled, ClientFailure> {
    self.answer(self.patch(&["items"]).json(relabel)).await
  }

  /// Changes an item.
  pub async fn change_item(&self, item_id: i64, change: &ItemChange) -> Result<Item, ClientFailure> {
    self.answer(self.patch(&["items", &item_id.to_string()]).json(change)).await
  }

  /// Where an item's closes stand.
  pub async fn closes(&self, item_id: i64) -> Result<Vec<Close>, ClientFailure> {
    self.answer(self.get(&["items", &item_id.to_string(), "closes"])).await
  }

  /// Moves an item's closes, each repository's in the order of the merge, and answers the record as it
  /// now stands (docs/api.md, "Where its closes stand").
  pub async fn move_closes(&self, item_id: i64, moves: &ClosesMove) -> Result<Vec<Close>, ClientFailure> {
    self.answer(self.post(&["items", &item_id.to_string(), "closes"]).json(moves)).await
  }

  /// Every label key's list of values, in key order.
  pub async fn label_values_list(
    &self,
    query: &LabelValuesQuery,
  ) -> Result<Page<LabelValues>, ClientFailure> {
    self.answer(self.get(&["label-values"]).query(query)).await
  }

  /// One label key's list of values.
  pub async fn label_values(&self, key: &str) -> Result<LabelValues, ClientFailure> {
    self.answer(self.get(&["label-values", key])).await
  }

  /// Publishes a label key's list of values whole, replacing the one that stood.
  pub async fn put_label_values(
    &self,
    key: &str,
    body: &LabelValuesBody,
  ) -> Result<LabelValues, ClientFailure> {
    self.answer(self.request(reqwest::Method::PUT, &["label-values", key]).json(body)).await
  }

  /// Removes a label key's list of values.
  pub async fn delete_label_values(&self, key: &str) -> Result<(), ClientFailure> {
    self.nothing(self.delete(&["label-values", key])).await
  }

  /// The words each rewrite of an item took out of it, past a cursor, waiting for one where `waitMs` asks.
  pub async fn rewrites(&self, item_id: i64, query: &WaitQuery) -> Result<Page<Rewrite>, ClientFailure> {
    self.answer(self.get(&["items", &item_id.to_string(), "rewrites"]).query(query)).await
  }

  /// Rewrites an item's own words. Answers the item as it stands.
  pub async fn rewrite_item(&self, item_id: i64, rewrite: &ItemRewrite) -> Result<Item, ClientFailure> {
    self.answer(self.post(&["items", &item_id.to_string(), "rewrites"]).json(rewrite)).await
  }

  /// An item's notes past a cursor, waiting for one where `waitMs` asks.
  pub async fn notes(&self, item_id: i64, query: &WaitQuery) -> Result<Page<Note>, ClientFailure> {
    let segments = ["items", &item_id.to_string(), "notes"];
    self.answer(self.request(reqwest::Method::GET, &segments).query(query)).await
  }

  /// Appends a note to an item.
  pub async fn add_note(&self, item_id: i64, note: &NewNote) -> Result<Note, ClientFailure> {
    self.answer(self.post(&["items", &item_id.to_string(), "notes"]).json(note)).await
  }

  /// Takes a note back.
  pub async fn delete_note(&self, item_id: i64, note_id: i64) -> Result<(), ClientFailure> {
    self
      .nothing(self.delete(&["items", &item_id.to_string(), "notes", &note_id.to_string()]))
      .await
  }

  /// An item's reports, oldest first.
  pub async fn reports(&self, item_id: i64, query: &PageQuery) -> Result<Page<Report>, ClientFailure> {
    self.answer(self.get(&["items", &item_id.to_string(), "reports"]).query(query)).await
  }

  /// Appends a report to an item.
  pub async fn add_report(&self, item_id: i64, report: &NewReport) -> Result<Report, ClientFailure> {
    self.answer(self.post(&["items", &item_id.to_string(), "reports"]).json(report)).await
  }

  /// An item's review, oldest first.
  pub async fn reviews(&self, item_id: i64, query: &ReviewQuery) -> Result<Page<Review>, ClientFailure> {
    self.answer(self.get(&["items", &item_id.to_string(), "reviews"]).query(query)).await
  }

  /// Appends an entry to an item's review.
  pub async fn add_review(&self, item_id: i64, review: &NewReview) -> Result<Review, ClientFailure> {
    self.answer(self.post(&["items", &item_id.to_string(), "reviews"]).json(review)).await
  }

  /// Every queue.
  pub async fn queues(&self, query: &QueueQuery) -> Result<Page<Queue>, ClientFailure> {
    self.answer(self.get(&["queues"]).query(query)).await
  }

  /// One queue.
  pub async fn queue(&self, queue_name: &str) -> Result<Queue, ClientFailure> {
    self.answer(self.get(&["queues", queue_name])).await
  }

  /// Pauses or opens a queue, or replaces its holds.
  pub async fn change_queue(&self, queue_name: &str, change: &QueueChange) -> Result<Queue, ClientFailure> {
    self.answer(self.patch(&["queues", queue_name]).json(change)).await
  }

  /// Adds one hold to a queue: the queue as it then stands, the new hold among its holds.
  pub async fn add_hold(&self, queue_name: &str, hold: &NewHold) -> Result<Queue, ClientFailure> {
    self.answer(self.post(&["queues", queue_name, "holds"]).json(hold)).await
  }

  /// Releases one hold of a queue: the queue as it then stands.
  pub async fn release_hold(&self, queue_name: &str, hold_id: i64) -> Result<Queue, ClientFailure> {
    self.answer(self.delete(&["queues", queue_name, "holds", &hold_id.to_string()])).await
  }

  /// Takes a lease: the item, or `None` where nothing waits once the wait has run out.
  pub async fn take_lease(&self, ask: &LeaseAsk, wait: &LeaseWait) -> Result<Option<Lease>, ClientFailure> {
    let request = self.request(reqwest::Method::POST, &["leases"]).query(wait).json(ask);
    let response = self.sent(request).await?;
    if response.status() == StatusCode::NO_CONTENT {
      return Ok(None);
    }
    read(expected(response, &[StatusCode::CREATED]).await?).await.map(Some)
  }

  /// The leases standing now.
  pub async fn leases(&self, query: &LeaseQuery) -> Result<Page<Lease>, ClientFailure> {
    self.answer(self.get(&["leases"]).query(query)).await
  }

  /// One lease.
  pub async fn lease(&self, lease_id: i64) -> Result<Lease, ClientFailure> {
    self.answer(self.get(&["leases", &lease_id.to_string()])).await
  }

  /// Renews a lease.
  pub async fn renew_lease(&self, lease_id: i64, renewal: &LeaseRenewal) -> Result<Lease, ClientFailure> {
    self.answer(self.patch(&["leases", &lease_id.to_string()]).json(renewal)).await
  }

  /// Gives a lease back.
  pub async fn release_lease(&self, lease_id: i64) -> Result<(), ClientFailure> {
    self.nothing(self.delete(&["leases", &lease_id.to_string()])).await
  }

  /// Questions.
  pub async fn questions(&self, query: &QuestionQuery) -> Result<Page<Question>, ClientFailure> {
    self.answer(self.get(&["questions"]).query(query)).await
  }

  /// Asks a question.
  pub async fn ask(&self, question: &NewQuestion) -> Result<Question, ClientFailure> {
    self.answer(self.post(&["questions"]).json(question)).await
  }

  /// One question.
  pub async fn question(&self, question_id: i64) -> Result<Question, ClientFailure> {
    self.answer(self.get(&["questions", &question_id.to_string()])).await
  }

  /// Pauses a question, opens it again or withdraws it.
  pub async fn change_question(
    &self,
    question_id: i64,
    change: &QuestionChange,
  ) -> Result<Question, ClientFailure> {
    self.answer(self.patch(&["questions", &question_id.to_string()]).json(change)).await
  }

  /// A question's replies past a cursor, waiting for one where `waitMs` asks.
  pub async fn replies(&self, question_id: i64, query: &WaitQuery) -> Result<Page<Reply>, ClientFailure> {
    let segments = ["questions", &question_id.to_string(), "replies"];
    self.answer(self.request(reqwest::Method::GET, &segments).query(query)).await
  }

  /// Replies to a question.
  pub async fn reply(&self, question_id: i64, reply: &NewReply) -> Result<Reply, ClientFailure> {
    self
      .answer(self.post(&["questions", &question_id.to_string(), "replies"]).json(reply))
      .await
  }

  /// Subscriptions.
  pub async fn subscriptions(
    &self,
    query: &SubscriptionQuery,
  ) -> Result<Page<Subscription>, ClientFailure> {
    self.answer(self.get(&["subscriptions"]).query(query)).await
  }

  /// Subscribes.
  pub async fn subscribe(&self, subscription: &NewSubscription) -> Result<Subscription, ClientFailure> {
    self.answer(self.post(&["subscriptions"]).json(subscription)).await
  }

  /// One subscription.
  pub async fn subscription(&self, subscription_id: i64) -> Result<Subscription, ClientFailure> {
    self.answer(self.get(&["subscriptions", &subscription_id.to_string()])).await
  }

  /// Renews or changes a subscription.
  pub async fn change_subscription(
    &self,
    subscription_id: i64,
    change: &SubscriptionChange,
  ) -> Result<Subscription, ClientFailure> {
    self
      .answer(self.patch(&["subscriptions", &subscription_id.to_string()]).json(change))
      .await
  }

  /// Ends a subscription.
  pub async fn unsubscribe(&self, subscription_id: i64) -> Result<(), ClientFailure> {
    self.nothing(self.delete(&["subscriptions", &subscription_id.to_string()])).await
  }

  /// The goals the filters pick out, in their lists' order.
  pub async fn goals(&self, query: &GoalQuery) -> Result<Page<Goal>, ClientFailure> {
    self.answer(self.get(&["goals"]).query(query)).await
  }

  /// Sets a new goal.
  pub async fn create_goal(&self, goal: &NewGoal) -> Result<Goal, ClientFailure> {
    self.answer(self.post(&["goals"]).json(goal)).await
  }

  /// One goal.
  pub async fn goal(&self, id: &str, read: &GoalRead) -> Result<Goal, ClientFailure> {
    self.answer(self.get(&["goals", id]).query(read)).await
  }

  /// Changes a goal.
  pub async fn change_goal(&self, id: &str, change: &GoalChange) -> Result<Goal, ClientFailure> {
    self.answer(self.patch(&["goals", id]).json(change)).await
  }

  /// Writes a goal whole under `id`; writing the same one again changes nothing.
  pub async fn put_goal(&self, id: &str, goal: &GoalWhole) -> Result<Goal, ClientFailure> {
    self.answer(self.request(reqwest::Method::PUT, &["goals", id]).json(goal)).await
  }

  /// Moves several items to one goal, answering those moved and those refused.
  pub async fn move_to_goal(&self, moves: &GoalMoves) -> Result<ItemsRelabeled, ClientFailure> {
    self.answer(self.post(&["goal-moves"]).json(moves)).await
  }

  /// The items of one list standing under no goal.
  pub async fn unsorted_items(&self, query: &UnsortedQuery) -> Result<Page<UnsortedItem>, ClientFailure> {
    self.answer(self.get(&["unsorted-items"]).query(query)).await
  }

  /// Deletes a goal; the items naming it stand on.
  pub async fn delete_goal(&self, id: &str) -> Result<(), ClientFailure> {
    self.nothing(self.delete(&["goals", id])).await
  }

  /// The tags the filter picks out, in their lists' order.
  pub async fn tags(&self, query: &TagQuery) -> Result<Page<Tag>, ClientFailure> {
    self.answer(self.get(&["tags"]).query(query)).await
  }

  /// Makes a new tag.
  pub async fn create_tag(&self, tag: &NewTag) -> Result<Tag, ClientFailure> {
    self.answer(self.post(&["tags"]).json(tag)).await
  }

  /// Changes a tag.
  pub async fn change_tag(&self, id: &str, change: &TagChange) -> Result<Tag, ClientFailure> {
    self.answer(self.patch(&["tags", id]).json(change)).await
  }

  /// Deletes a tag; the items naming it keep their label.
  pub async fn delete_tag(&self, id: &str) -> Result<(), ClientFailure> {
    self.nothing(self.delete(&["tags", id])).await
  }

  /// What the service holds under a scope.
  pub async fn scope(&self, scope: &str) -> Result<ScopeHolding, ClientFailure> {
    self.answer(self.get(&["scopes", scope])).await
  }

  /// Binds a scope to a room, or takes its binding off.
  pub async fn set_scope_room(&self, scope: &str, room: &ScopeRoom) -> Result<(), ClientFailure> {
    self
      .nothing(self.request(reqwest::Method::PUT, &["scopes", scope, "room"]).json(room))
      .await
  }

  /// Lets go of everything held under a scope, or previews it.
  pub async fn delete_scope(
    &self,
    scope: &str,
    deletion: &ScopeDeletion,
  ) -> Result<ScopeHolding, ClientFailure> {
    self.answer(self.delete(&["scopes", scope]).query(deletion)).await
  }
}

impl JobClient {
  /// The request sent, and once more under the second bearer where the first is refused. The second answer
  /// stands.
  async fn sent(&self, request: RequestBuilder) -> Result<Response, ClientFailure> {
    let unreachable = |error: reqwest::Error| ClientFailure::Unreachable(error.to_string());
    let (http, first) = request.build_split();
    let first = first.map_err(unreachable)?;
    let again = self.second.as_ref().and_then(|second| {
      let mut again = first.try_clone()?;
      let mut bearer = HeaderValue::try_from(format!("Bearer {second}")).ok()?;

      bearer.set_sensitive(true);
      again.headers_mut().insert(AUTHORIZATION, bearer);

      Some(again)
    });
    let response = http.execute(first).await.map_err(unreachable)?;

    match again {
      Some(again) if matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
        http.execute(again).await.map_err(unreachable)
      }
      _ => Ok(response),
    }
  }

  /// The answer of a route that answers a member or a page, at 200 or 201.
  async fn answer<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, ClientFailure> {
    let response = self.sent(request).await?;
    read(expected(response, &[StatusCode::OK, StatusCode::CREATED]).await?).await
  }

  /// The answer of a route that answers 204.
  async fn nothing(&self, request: RequestBuilder) -> Result<(), ClientFailure> {
    let response = self.sent(request).await?;
    expected(response, &[StatusCode::NO_CONTENT]).await.map(|_| ())
  }
}

/// The response where its status is one of `statuses`, the failure it answered otherwise.
async fn expected(response: Response, statuses: &[StatusCode]) -> Result<Response, ClientFailure> {
  if statuses.contains(&response.status()) {
    return Ok(response);
  }
  let status = response.status().as_u16();
  let body = response.text().await.unwrap_or_default();
  Err(ClientFailure::Answered {
    status,
    answer: serde_json::from_str(&body).ok().map(Box::new),
    body,
  })
}

async fn read<T: DeserializeOwned>(response: Response) -> Result<T, ClientFailure> {
  let bytes = response.bytes().await.map_err(|error| ClientFailure::Unreachable(error.to_string()))?;
  serde_json::from_slice(&bytes).map_err(|error| ClientFailure::Unreadable(error.to_string()))
}
