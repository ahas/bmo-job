//! What a call reaches (docs/api.md, "Access"): every call made for a person is let through only where the account
//! service says the person holds the relation the call needs on what it touches, and every call made under a unit's
//! key only where the account service says the unit holds it, or, acting for a person, acts for them and they hold
//! it. A call naming one item, or a question or lease of one, needs viewer on that item to read and editor to change
//! it; a call naming a goal, a tag or a queue needs the same on it; the item, ended item, goal, tag, question and queue
//! lists are narrowed by their routes to what the person views, a raise, a new goal, a new tag, a relabel and a move between goals are
//! judged by theirs, the unsorted items are narrowed as the lists are, and a
//! unit that names no person holds the relation on every item, goal, tag or queue for them; binding a scope's room needs editor on every item;
//! every other call needs viewer or editor on the service. A call made under a token of the settings that names no
//! person passes as it came.

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use bmo_job_client::Code;

use super::App;
use crate::access::Caller;
use crate::refusal::Refusal;
use crate::relations::{
  ACT_FOR, EDITOR, GOALS_OBJECT, HEALTH_OBJECT, ITEMS_OBJECT, MEMBER, QUEUES_OBJECT, SERVICE_OBJECT,
  SUPERVISOR_OBJECT, TAGS_OBJECT, VIEWER, goal_object, item_object, person_object, queue_object,
  tag_object,
};

/// What a call needs before its route runs: a relation on an object, the readiness of the service, or its route's
/// own judgement of a person, a unit holding the relation on every object of the kind its list stands for.
enum Need {
  Relation {
    object: String,
    what: String,
  },
  Health,
  Route {
    object: &'static str,
    what: &'static str,
  },
}

/// Lets a call made for a person through only where they hold what it needs.
pub(super) async fn reach(
  State(app): State<App>,
  request: Request,
  next: Next,
) -> Result<Response, Refusal> {
  let Some(account) = request
    .extensions()
    .get::<Caller>()
    .filter(|caller| !caller.keyed)
    .and_then(|caller| caller.acting)
  else {
    return Ok(next.run(request).await);
  };
  let reading = matches!(*request.method(), Method::GET | Method::HEAD);
  let relation = if reading { VIEWER } else { EDITOR };
  if let Need::Relation { object, what } = need(&app, request.method(), request.uri().path()).await? {
    app.relations.require(account, relation, object, &what).await?;
  }
  Ok(next.run(request).await)
}

/// The header an answer says in that the service took the key the call came under, so a refusal in it is not of the
/// key.
pub(super) const KEY_TAKEN: &str = "key-taken";

/// What a key's call comes to at the door: the caller it makes, or the refusal answered.
pub(super) enum Judged {
  In(Caller),
  Out(Response),
}

/// The caller a unit's key makes of a call, judged at the door by the account service: the unit the key belongs to,
/// where it holds what the call needs, or, for the person the call acts for, acts for them and they hold it. A key
/// the account service does not know, or one holding less, is refused as forbidden; where the unit does act for the
/// person, the refusal is the person's and says the key was taken.
pub(super) async fn keyed(
  app: &App,
  method: &Method,
  path: &str,
  key: &str,
  acting: Option<i64>,
) -> Result<Judged, Refusal> {
  let reading = matches!(*method, Method::GET | Method::HEAD);
  let relation = if reading { VIEWER } else { EDITOR };
  // A thing the call names that is not there is judged on the service, so a key that holds nothing learns nothing
  // of what exists; the route answers its own refusal to one that holds it.
  let need = match need(app, method, path).await {
    Ok(need) => need,
    Err(_) => service(),
  };
  let (verdict, what) = match (&need, acting) {
    (Need::Relation { object, what }, person) => {
      (app.relations.caller_holds(key, relation, object, person).await?, what.as_str())
    }
    (Need::Health, _) => {
      (app.relations.caller_holds(key, VIEWER, HEALTH_OBJECT, None).await?, "the health")
    }
    (Need::Route { what, .. }, Some(person)) => {
      (app.relations.caller_holds(key, ACT_FOR, &person_object(person), None).await?, *what)
    }
    (Need::Route { object, what }, None) => {
      (app.relations.caller_holds(key, relation, object, None).await?, *what)
    }
  };
  let known = verdict.caller.is_some();
  let Some(namespace) = verdict.caller.filter(|_| verdict.holds) else {
    let mut answer = refused(known, relation, what, acting).into_response();
    if known
      && let Some(person) = acting
      && (app.relations.caller_holds(key, ACT_FOR, &person_object(person), None).await)
        .is_ok_and(|verdict| verdict.holds)
    {
      key_taken(&mut answer);
    }
    return Ok(Judged::Out(answer));
  };
  let caller = Caller::keyed(&namespace).acting_for(acting);
  if reading {
    return Ok(Judged::In(caller));
  }
  // A change may be the supervisor's voice, which the unit's membership of the supervisors says.
  let supervises = app.relations.caller_holds(key, MEMBER, SUPERVISOR_OBJECT, None).await?.holds;
  Ok(Judged::In(if supervises { caller.supervising() } else { caller }))
}

/// Says on the answer to a key's call that the key was taken.
pub(super) fn key_taken(answer: &mut Response) {
  answer.headers_mut().insert(KEY_TAKEN, HeaderValue::from_static("1"));
}

fn refused(known: bool, relation: &str, what: &str, acting: Option<i64>) -> Refusal {
  let sentence = match (known, acting) {
    (false, _) => {
      "The bearer is neither a token the settings name nor the key of a unit the account service knows."
        .to_owned()
    }
    (true, None) => format!("The unit does not hold {relation} on {what}."),
    (true, Some(account)) => format!(
      "The unit does not act for the person of account {account}, or the person does not hold {relation} on {what}."
    ),
  };
  Refusal::new(Code::Forbidden, sentence)
    .who_may(format!(
      "A unit the account service holds {relation} on {what} for, which the service's declared relations or \
       whoever governs this service give."
    ))
    .next("Ask whoever governs the service to give the relation in the account service.")
}

async fn need(app: &App, method: &Method, path: &str) -> Result<Need, Refusal> {
  let mut segments = path.trim_start_matches('/').split('/');
  let first = segments.next().unwrap_or_default();
  let second = segments.next();
  let third = segments.next();
  let numbered = second.and_then(|segment| segment.parse::<i64>().ok());
  let item = |id: i64| Need::Relation {
    object: item_object(id),
    what: format!("item {id}"),
  };
  Ok(match (first, second, numbered) {
    ("health", None, _) => Need::Health,
    ("items", None, _) if matches!(*method, Method::GET | Method::POST | Method::PATCH) => Need::Route {
      object: ITEMS_OBJECT,
      what: "the items",
    },
    ("ended-items", None, _) if *method == Method::GET => Need::Route {
      object: ITEMS_OBJECT,
      what: "the items",
    },
    ("questions", None, _) if matches!(*method, Method::GET | Method::POST) => Need::Route {
      object: ITEMS_OBJECT,
      what: "the items",
    },
    ("queues", None, _) if *method == Method::GET => Need::Route {
      object: QUEUES_OBJECT,
      what: "the queues",
    },
    ("goals", None, _) if matches!(*method, Method::GET | Method::POST) => Need::Route {
      object: GOALS_OBJECT,
      what: "the goals",
    },
    ("goal-moves", None, _) if *method == Method::POST => Need::Route {
      object: GOALS_OBJECT,
      what: "the goals",
    },
    ("unsorted-items", None, _) if *method == Method::GET => Need::Route {
      object: GOALS_OBJECT,
      what: "the goals",
    },
    ("goals", Some(id), _) => Need::Relation {
      object: goal_object(id),
      what: format!("goal {id}"),
    },
    ("tags", None, _) if matches!(*method, Method::GET | Method::POST) => Need::Route {
      object: TAGS_OBJECT,
      what: "the tags",
    },
    ("tags", Some(id), _) => Need::Relation {
      object: tag_object(id),
      what: format!("tag {id}"),
    },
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
    ("scopes", Some(_), _) if *method == Method::PUT && third == Some("room") => Need::Relation {
      object: ITEMS_OBJECT.to_owned(),
      what: "the items".to_owned(),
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
