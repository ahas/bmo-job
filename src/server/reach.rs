//! What a call made for a person reaches (docs/api.md, "Access"): every such call is let through only where the
//! account service says the person holds the relation the call needs on what it touches. A call naming one item,
//! or a question or lease of one, needs viewer on that item to read and editor to change it; a call naming a queue
//! needs the same on that queue; the item, question and queue lists are narrowed by their routes to what the person
//! views, and a raise and a relabel are judged by theirs; every other call needs viewer or editor on the service. A
//! call made for the platform names no person and passes as it came.

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;

use super::App;
use crate::access::Caller;
use crate::refusal::Refusal;
use crate::relations::{EDITOR, SERVICE_OBJECT, VIEWER, item_object, queue_object};

/// What a call needs before its route runs: a relation on an object, nothing, or its route's own judgement.
enum Need {
  Relation { object: String, what: String },
  Free,
  Route,
}

/// Lets a call made for a person through only where they hold what it needs.
pub(super) async fn reach(
  State(app): State<App>,
  request: Request,
  next: Next,
) -> Result<Response, Refusal> {
  let Some(account) = request.extensions().get::<Caller>().and_then(|caller| caller.acting) else {
    return Ok(next.run(request).await);
  };
  let reading = matches!(*request.method(), Method::GET | Method::HEAD);
  let relation = if reading { VIEWER } else { EDITOR };
  if let Need::Relation { object, what } = need(&app, request.method(), request.uri().path()).await? {
    app.relations.require(account, relation, object, &what).await?;
  }
  Ok(next.run(request).await)
}

async fn need(app: &App, method: &Method, path: &str) -> Result<Need, Refusal> {
  let mut segments = path.trim_start_matches('/').split('/');
  let first = segments.next().unwrap_or_default();
  let second = segments.next();
  let numbered = second.and_then(|segment| segment.parse::<i64>().ok());
  let item = |id: i64| Need::Relation {
    object: item_object(id),
    what: format!("item {id}"),
  };
  Ok(match (first, second, numbered) {
    ("health", None, _) => Need::Free,
    ("items", None, _) if matches!(*method, Method::GET | Method::POST | Method::PATCH) => Need::Route,
    ("questions", None, _) if matches!(*method, Method::GET | Method::POST) => Need::Route,
    ("queues", None, _) if *method == Method::GET => Need::Route,
    ("items", _, Some(id)) => item(id),
    ("questions", _, Some(id)) => match app.store.question(id).await?.item_id {
      Some(item_id) => item(item_id),
      None => service(),
    },
    ("leases", _, Some(id)) => item(app.store.lease(id).await?.item_id),
    ("queues", Some(name), _) => Need::Relation {
      object: queue_object(name),
      what: format!("queue {name}"),
    },
    _ => service(),
  })
}

fn service() -> Need {
  Need::Relation {
    object: SERVICE_OBJECT.to_owned(),
    what: "the job service".to_owned(),
  }
}
