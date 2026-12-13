//! A supervisor's approval through the hosted tools is given as the account its run acts as, the agent's owner
//! account the receiver answers (docs/tools.md, 「The todo tool」): it opens a draft of that account, and one of
//! another account it does not reach stays a draft with the approval kept as a recommendation.

use crate::support;

use std::collections::HashMap;

use axum::Router;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::routing::get;
use bmo_job_client::{ItemState, NewItem};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tool_call::Service as Reached;
use tool_call::Session;
use tool_call::acting::{account_of, agent_account, approve_as};

use support::{SUPERVISOR, SUPERVISOR_TOKEN, Service};

/// The account the supervisor's agent is registered under.
const SUPERVISED: i64 = 1;
/// Another account, whose draft the supervisor does not reach.
const ELSEWHERE: i64 = 2;

/// A receiver of the test's own answering `GET /acting-account` for the supervisor alone.
async fn receiver() -> (Reached, JoinHandle<()>) {
  async fn acting(Query(asked): Query<HashMap<String, String>>) -> (StatusCode, axum::Json<Value>) {
    match asked.get("supervisor").map(String::as_str) {
      Some(SUPERVISOR) => (
        StatusCode::OK,
        axum::Json(json!({ "supervisor": SUPERVISOR, "account": SUPERVISED, "administrator": false })),
      ),
      _ => (
        StatusCode::NOT_FOUND,
        axum::Json(json!({ "code": "unknown-supervisor", "error": "No such supervisor." })),
      ),
    }
  }

  let listener = TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
  let address = listener.local_addr().expect("the port's address");
  let app = Router::new().route("/acting-account", get(acting));
  let task = tokio::spawn(async move {
    let _ = axum::serve(listener, app).await;
  });
  (Reached::new(format!("http://{address}"), "receiver-token"), task)
}

async fn platform_draft(service: &Service, title: &str, account: i64) -> i64 {
  let item = service
    .client()
    .create_item(&NewItem {
      title: title.to_owned(),
      goal: format!("the goal of {title}"),
      queue_name: "build".to_owned(),
      account: Some(account),
      ..NewItem::default()
    })
    .await
    .expect("raised");
  assert_eq!(item.state, ItemState::Draft);
  item.id
}

#[tokio::test]
async fn the_supervisor_of_an_account_opens_that_account_s_draft() {
  let service = Service::start().await;
  let (receiver, answering) = receiver().await;
  let draft = platform_draft(&service, "own", SUPERVISED).await;
  let account = agent_account(&receiver, SUPERVISOR).await.expect("the run's account");
  assert_eq!(account, SUPERVISED);

  let job = Reached::new(&service.url, SUPERVISOR_TOKEN);
  let approved = approve_as(&job, Some(account), draft).await.expect("approved");

  assert!(approved.recommended.is_none(), "{:?}", approved.recommended);
  assert_eq!(approved.item["state"], "open");
  assert_eq!(approved.item["approvals"][0]["kind"], "approval");
  assert_eq!(approved.item["approvals"][0]["account"], SUPERVISED);
  answering.abort();
}

#[tokio::test]
async fn the_supervisor_of_an_account_only_recommends_another_account_s_draft() {
  let service = Service::start().await;
  let (receiver, answering) = receiver().await;
  let draft = platform_draft(&service, "other", ELSEWHERE).await;
  let account = agent_account(&receiver, SUPERVISOR).await.expect("the run's account");

  let job = Reached::new(&service.url, SUPERVISOR_TOKEN);
  let approved = approve_as(&job, Some(account), draft).await.expect("recommended");

  assert!(
    approved.recommended.as_ref().is_some_and(|why| why.is("forbidden")),
    "{:?}",
    approved.recommended
  );
  assert_eq!(approved.item["state"], "draft");
  assert_eq!(approved.item["approvals"][0]["kind"], "recommendation");
  assert_eq!(service.client().item(draft).await.expect("read").state, ItemState::Draft);
  answering.abort();
}

#[tokio::test]
async fn an_agent_the_receiver_does_not_know_acts_as_no_account() {
  let (receiver, answering) = receiver().await;
  let refused = agent_account(&receiver, "unknown").await.expect_err("no account");

  assert!(refused.is("unknown-supervisor"), "{refused}");
  answering.abort();
}

/// A receiver that does not name the run's account is told of, the account the session's record names standing in.
#[tokio::test]
async fn a_receiver_that_does_not_name_the_run_s_account_is_said() {
  let (receiver, answering) = receiver().await;
  let session = |agent: &str| -> Session {
    serde_json::from_value(json!({ "holderName": agent, "ownerAccount": "2" })).expect("a record")
  };

  let named = account_of(Some(&receiver), &session(SUPERVISOR)).await;
  assert_eq!(named.account, Some(SUPERVISED));
  assert!(named.unread.is_none(), "{:?}", named.unread);

  let refused = account_of(Some(&receiver), &session("unknown")).await;
  assert_eq!(refused.account, Some(ELSEWHERE));
  assert!(
    refused.unread.as_ref().is_some_and(|why| why.is("unknown-supervisor")),
    "{:?}",
    refused.unread
  );

  let none = account_of(None, &session(SUPERVISOR)).await;
  assert_eq!((none.account, none.unread.is_none()), (Some(ELSEWHERE), true));
  answering.abort();
}
