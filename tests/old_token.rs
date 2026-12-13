//! A call to another unit goes under the caller's key first, and once more under the old token only where the callee
//! refuses the key 401 or 403: the hosted tools' services and the ask's receiver.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use bmo_job::job_ask::Receiver;
use serde_json::{Value, json};
use tool_call::{Service, Session};

const KEY: &str = "unit-test-key";
const OLD: &str = "unit-test-token";

/// A callee taking the bearer `only` and refusing any other with `refusal`, and the bearers it was asked under.
async fn callee(only: &'static str, refusal: u16) -> (String, Arc<Mutex<Vec<String>>>) {
  let bearers = Arc::new(Mutex::new(Vec::new()));
  let heard = bearers.clone();
  let app = Router::new().fallback(move |headers: HeaderMap| async move {
    let bearer = headers
      .get("authorization")
      .and_then(|value| value.to_str().ok())
      .and_then(|value| value.strip_prefix("Bearer "))
      .unwrap_or_default()
      .to_owned();
    let taken = bearer == only;

    heard.lock().expect("the bearers").push(bearer);

    if taken {
      axum::Json(json!({ "id": 1, "room": 5, "state": "pending" })).into_response()
    } else {
      StatusCode::from_u16(refusal).expect("a status").into_response()
    }
  });
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
  let address = format!("http://{}", listener.local_addr().expect("the port's address"));

  tokio::spawn(async move {
    let _ = axum::serve(listener, app).await;
  });

  (address, bearers)
}

// What a callee is asked under: by the key alone where it takes it, else the key then the old token, per call.
const CASES: [(&str, u16, &[&str]); 3] =
  [(KEY, 401, &[KEY]), (OLD, 401, &[KEY, OLD]), (OLD, 403, &[KEY, OLD])];

#[tokio::test]
async fn every_verb_of_a_hosted_tools_service_asks_under_the_key_first() {
  for (only, refusal, calls) in CASES {
    let (address, bearers) = callee(only, refusal).await;
    let service = Service::keyed(address, Some(KEY.to_owned()), Some(OLD.to_owned())).expect("a service");

    tool_call::get(&service, "/items", &[]).await.expect("the read");
    tool_call::post(&service, "/items", &Value::Null).await.expect("the post");
    tool_call::patch(&service, "/items/1", &Value::Null).await.expect("the patch");
    tool_call::delete(&service, "/items/1").await.expect("the delete");

    assert_eq!(*bearers.lock().expect("the bearers"), calls.repeat(4), "{only} {refusal}");
  }
}

#[tokio::test]
async fn a_third_try_is_never_made_and_another_refusal_is_not_tried_again() {
  for (refusal, calls) in [(403, &[KEY, OLD][..]), (404, &[KEY][..])] {
    let (address, bearers) = callee("another-token", refusal).await;
    let service = Service::keyed(address, Some(KEY.to_owned()), Some(OLD.to_owned())).expect("a service");

    assert!(tool_call::get(&service, "/items", &[]).await.is_err());
    assert_eq!(*bearers.lock().expect("the bearers"), calls, "{refusal}");
  }
}

#[test]
fn a_hosted_tools_services_take_the_callers_key_from_the_data_root() {
  let root = tempfile::tempdir().expect("a data root");
  let env = root.path().join("env");
  let token_file = env.join("gate.token");

  std::fs::create_dir_all(env.join("identity")).expect("the identity folder");
  std::fs::write(env.join("identity/agency.token"), "agency-test-key\n").expect("the agency key");
  std::fs::write(env.join("identity/job.token"), "job-test-key\n").expect("the job key");
  std::fs::write(&token_file, "gate-test-token\n").expect("the gate token");
  std::fs::write(env.join("bmo-job.toml"), "[server]\nlisten = \"127.0.0.1:1\"\n").expect("job settings");
  std::fs::write(env.join("job-chat.token"), "chat-test-token\n").expect("the chat token");
  std::fs::write(
    env.join("agency.env"),
    "AGENCY_CONTROL_PORT=1\nAGENCY_CONTROL_TOKEN=control-test-token\n",
  )
  .expect("agency env");
  std::fs::write(
    env.join("receiver.env"),
    "RECEIVER_ADDRESS=http://127.0.0.1:1\nRECEIVER_TOKEN=room-test-token\n",
  )
  .expect("receiver env");

  let session: Session = serde_json::from_value(json!({
    "variables": {
      tool_call::DATA_ROOT_VARIABLE: root.path().display().to_string(),
      tool_call::GATE_URL_VARIABLE: "http://127.0.0.1:1",
      tool_call::GATE_TOKEN_FILE_VARIABLE: token_file.display().to_string()
    }
  }))
  .expect("a record");
  let services = [
    ("job", tool_call::job_service(&session).expect("the job service"), "agency-test-key"),
    ("agency", tool_call::agency_service(&session).expect("the agency"), "agency-test-key"),
    (
      "receiver",
      tool_call::receiver_service(&session).expect("the receiver"),
      "agency-test-key",
    ),
    ("gate", tool_call::gate_service(&session).expect("the gate"), "agency-test-key"),
    (
      "the agency as the job service's own verb",
      tool_call::agency_service_of_job(&session).expect("the agency"),
      "job-test-key",
    ),
  ];

  // No value is printed: an environment of the shell's own may name a token of the deployment.
  for (unit, service, key) in services {
    assert!(service.token == key, "{unit} is asked under the key first");
    assert!(service.old_token.is_some_and(|old| old != key), "{unit} keeps its token behind the key");
  }
}

#[tokio::test]
async fn the_receivers_every_call_asks_under_the_key_first() {
  for (only, refusal, calls) in CASES {
    let (address, bearers) = callee(only, refusal).await;
    let receiver = Receiver::new(&address, OLD).keyed(Some(KEY.to_owned()));
    let at = bmo_job::job_ask::Destination {
      room: 5,
      voice: Some("agent-a"),
    };

    receiver.private_room(7).await.expect("the private room");
    receiver.order(&at, "question", 1, "a summary", "an order").await.expect("the order");
    receiver.withdraw(1).await.expect("the withdrawal");
    receiver.notice(1).await.expect("the notice");

    assert_eq!(*bearers.lock().expect("the bearers"), calls.repeat(4), "{only} {refusal}");
  }
}

#[tokio::test]
async fn a_withdrawal_the_receiver_refuses_is_answered_as_refused() {
  let (address, _) = callee("another-token", 403).await;
  let receiver = Receiver::new(&address, OLD).keyed(Some(KEY.to_owned()));

  let why = receiver.withdraw(1).await.expect_err("refused");

  assert!(why.to_string().contains("403 to DELETE /instructions/{id}"), "{why}");
}
