//! The HTTP server: every route of docs/api.md over the store, behind a bearer, a token of the settings or a
//! unit's key, each request carrying the caller it names and the person it acts for, whose reach the account
//! service judges.

mod extract;
mod port;
mod reach;
mod routes;
mod stream;

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::{self, Next};
use axum::response::Response;
use bmo_job_client::Code;
use tokio::sync::watch;

use bmo_job_client::ACTING_HEADER;

use crate::access::Access;
use crate::refusal::{Refusal, Refused};
use crate::relations::Relations;
use crate::settings::Unattended;
use crate::store::Store;
use crate::unanswered::Unanswered;

/// What every route stands on: the store, the tokens a request may carry and the callers they name, the account
/// service's relations, the labels whose raised items open by themselves, the unchecked refusals the log has
/// said, and the signal that the service is stopping, on which every open stream ends.
#[derive(Debug, Clone)]
pub struct App {
  pub store: Store,
  access: Arc<Access>,
  relations: Arc<Relations>,
  unattended: Arc<Unattended>,
  unanswered: Arc<Unanswered>,
  stopping: Arc<watch::Sender<bool>>,
}

impl App {
  pub fn new(store: Store, access: Access) -> Self {
    Self {
      store,
      access: Arc::new(access),
      relations: Arc::new(Relations::none()),
      unattended: Arc::new(Unattended::default()),
      unanswered: Arc::default(),
      stopping: Arc::new(watch::channel(false).0),
    }
  }

  /// The app whose raised items open by themselves where they carry one of `unattended`'s labels.
  pub fn unattended(self, unattended: Unattended) -> Self {
    Self {
      unattended: Arc::new(unattended),
      ..self
    }
  }

  /// The app whose calls made for a person are judged by `relations`.
  pub fn relations(self, relations: Relations) -> Self {
    Self {
      relations: Arc::new(relations),
      ..self
    }
  }

  /// Ends every open stream, so the server's graceful stop is not held by them.
  pub fn stop(&self) {
    self.stopping.send_replace(true);
  }

  fn stopping(&self) -> watch::Receiver<bool> {
    self.stopping.subscribe()
  }
}

/// The server's routes, each behind a bearer.
pub fn router(app: App) -> Router {
  routes::routes()
    .fallback(no_route)
    .method_not_allowed_fallback(no_route)
    .layer(middleware::from_fn_with_state(app.clone(), reach::reach))
    .layer(middleware::from_fn_with_state(app.clone(), bearer))
    .layer(middleware::from_fn_with_state(app.clone(), say_unchecked))
    .with_state(app)
}

/// Says in the log each request refused because the account service did not answer, a continuing cause once.
async fn say_unchecked(State(app): State<App>, request: Request, next: Next) -> Response {
  let method = request.method().clone();
  let path = request.uri().path().to_owned();
  let response = next.run(request).await;
  if let Some(refused) = response.extensions().get::<Refused>()
    && refused.code == Code::AccessUnchecked.as_str()
    && app.unanswered.takes(&refused.sentence, app.store.now())
  {
    eprintln!("bmo-job: {method} {path} was refused as {}: {}", refused.code, refused.sentence);
  }
  response
}

async fn no_route() -> Refusal {
  Refusal::new(Code::NoRoute, "No route answers this method and path.")
}

fn refuses_unsupervising(answer: &Response) -> bool {
  let supervisors = [Code::CloseSupervisor, Code::NotTheAddressee].map(Code::as_str);
  answer
    .extensions()
    .get::<Refused>()
    .is_some_and(|refused| supervisors.contains(&refused.code.as_str()))
}

/// Lets a request through only with one of the service's tokens, or with the key of a unit the account service
/// names (docs/api.md, "Access"), carrying the caller that names and the person its `Acting-Account` header names,
/// if any.
async fn bearer(State(app): State<App>, mut request: Request, next: Next) -> Result<Response, Refusal> {
  let given = request
    .headers()
    .get(AUTHORIZATION)
    .and_then(|value| value.to_str().ok())
    .and_then(|value| value.strip_prefix("Bearer "))
    .unwrap_or_default()
    .to_owned();
  let known = app.access.caller(&given).cloned();
  if known.is_none() && (given.is_empty() || !app.relations.names_accounts()) {
    return Err(Refusal::new(Code::Unauthorized, "The bearer token is missing or wrong.").next(
      "Send the service's shared token, or the caller's own token the settings name, or the key of your unit, as \
       Authorization: Bearer <token>.",
    ));
  }
  let acting = match request.headers().get(ACTING_HEADER) {
    None => None,
    Some(value) => match value.to_str().ok().and_then(|text| text.trim().parse::<i64>().ok()) {
      Some(account) if account > 0 => Some(account),
      _ => {
        return Err(Refusal::bad_request(format!(
          "The {ACTING_HEADER} header names no account: it is the positive id of the person the call acts for."
        )));
      }
    },
  };
  let caller = match known {
    Some(caller) => caller.acting_for(acting),
    None => match reach::keyed(&app, request.method(), request.uri().path(), &given, acting).await? {
      reach::Judged::In(caller) => caller,
      reach::Judged::Out(refused) => return Ok(refused),
    },
  };
  // A change only a supervising caller makes is the key's own lack where the unit supervises nothing.
  let (keyed, supervises) = (caller.keyed, caller.supervises);
  request.extensions_mut().insert(caller);
  let mut answer = next.run(request).await;
  if keyed && (supervises || !refuses_unsupervising(&answer)) {
    reach::key_taken(&mut answer);
  }
  Ok(answer)
}
