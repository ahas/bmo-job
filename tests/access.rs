//! Access and the error shape: the token on every route, in either shape it is made in, a bearer that is no token
//! the settings name asked of the account service as a key, a route that is not served, and a request not of a
//! route's shape (docs/api.md, "Access").

use crate::support;

use bmo_job::{Access, Caller};
use bmo_job_client::{ErrorBody, Health, JobClient};

use support::Service;

async fn refusal(answer: reqwest::Response) -> (u16, String) {
  let status = answer.status().as_u16();
  let body: ErrorBody = answer.json().await.expect("a refusal in the error shape");
  (status, body.code)
}

#[tokio::test]
async fn every_route_takes_the_token() {
  let service = Service::start().await;
  let wrong = JobClient::new(&service.url, "not-the-token").expect("a client");
  let refused = wrong.health().await.expect_err("the wrong token");
  assert_eq!((refused.status(), refused.code()), (Some(403), Some("forbidden")));
  let bare = reqwest::get(format!("{}/items", service.url)).await.expect("answered");
  assert_eq!(bare.status().as_u16(), 401);
  let body: ErrorBody = bare.json().await.expect("a refusal in the error shape");
  assert_eq!(body.code, "unauthorized");
  assert!(body.next.as_deref().is_some_and(|next| next.contains("Bearer")), "{body:?}");

  let health: Health = service.client().health().await.expect("ready");
  assert_eq!((health.ready, health.reason, health.version.as_str()), (true, None, bmo_job::VERSION));
}

#[tokio::test]
async fn a_token_is_taken_bare_as_before_or_with_the_installs_prefix_and_compared_whole() {
  let (bare, prefixed) = ("ab".repeat(32), format!("sk-bmo-{}", "cd".repeat(32)));
  let access = Access::shared(&bare)
    .with(&prefixed, Caller::named("tester"))
    .expect("the tokens differ");
  let service = Service::start_taking(access).await;

  for token in [&bare, &prefixed] {
    service.client_with(token).health().await.expect("the token is taken");
  }
  for near in [format!("sk-bmo-{bare}"), "cd".repeat(32)] {
    let refused = service.client_with(&near).health().await.expect_err("a near token");
    assert_eq!((refused.status(), refused.code()), (Some(403), Some("forbidden")));
  }
}

#[tokio::test]
async fn an_unserved_route_and_a_misshapen_request_are_refused_in_the_error_shape() {
  let service = Service::start().await;
  let nowhere = service.raw(reqwest::Method::GET, "/todos").send().await.expect("answered");
  assert_eq!(refusal(nowhere).await, (404, "no-route".to_owned()));
  let wrong_method = service.raw(reqwest::Method::PUT, "/items").send().await.expect("answered");
  assert_eq!(refusal(wrong_method).await, (404, "no-route".to_owned()));
  let not_a_key = service.raw(reqwest::Method::GET, "/items/seven").send().await.expect("answered");
  assert_eq!(refusal(not_a_key).await, (400, "bad-request".to_owned()));
  let no_body = service.raw(reqwest::Method::POST, "/items").send().await.expect("answered");
  assert_eq!(refusal(no_body).await, (400, "bad-request".to_owned()));
  let unknown_query =
    service.raw(reqwest::Method::GET, "/items?colour=red").send().await.expect("answered");
  assert_eq!(refusal(unknown_query).await, (400, "bad-request".to_owned()));
  let bad_limit = service.raw(reqwest::Method::GET, "/items?limit=0").send().await.expect("answered");
  assert_eq!(refusal(bad_limit).await, (400, "bad-request".to_owned()));
}

#[tokio::test]
async fn an_empty_token_matches_nothing_even_where_an_empty_one_is_taken() {
  let access = Access::shared("");
  assert!(access.caller("").is_none());
  let service = Service::start_taking(access).await;

  let empty = service.client_with("").health().await.expect_err("an empty bearer");
  assert_eq!((empty.status(), empty.code()), (Some(401), Some("unauthorized")));
  let bare = reqwest::get(format!("{}/health", service.url)).await.expect("answered");
  assert_eq!(bare.status().as_u16(), 401);
}
