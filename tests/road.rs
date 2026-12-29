//! The roads the service answers on and the road its published client takes: the machine's socket
//! beside the bound port, and the address itself, one router on each, the socket ended with the
//! serve (`docs/cli.md`).

use std::time::Duration;

use tokio::net::TcpListener;

use crate::support;

// The real clock, and no paused one: the store open waits for its connection as long as SQLite will allow,
// and a paused clock answers that wait the moment the runtime has nothing to run, which is where an open on a
// loaded machine leaves it. The wait for the socket ends as soon as it stands, bounded only to end a hung test.
#[tokio::test]
async fn serve_on_answers_the_socket_beside_its_port_the_address_too_and_ends_the_socket_on_the_stop() {
  // The App the shared harness builds, served a second time on a road-checked listener of this
  // test's own, ended by a stop this test tells.
  let service = support::Service::start().await;
  let listener = TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
  let url = format!("http://{}", listener.local_addr().expect("the port's address"));
  let app = service.app.clone();
  let (ending, ended) = tokio::sync::oneshot::channel::<()>();
  let served = tokio::spawn(async move {
    let _ = bmo_job::serve_on(listener, app, async {
      let _ = ended.await;
    })
    .await;
  });

  let path = bmo_app_transport::path_for(&url).expect("the machine has a socket folder");
  let stood = tokio::time::timeout(support::PATIENCE, async {
    while !tokio::fs::try_exists(&path).await.unwrap_or(false) {
      tokio::time::sleep(Duration::from_millis(1)).await;
    }
  })
  .await;
  assert!(stood.is_ok(), "serve_on stood the socket beside its port");

  // A client built through the transport takes the socket where one answers, and the same router
  // answers a plain client on the address all the same.
  let road = bmo_app_transport::client(&url).expect("a client for the address always builds");
  let answer = road
    .get(format!("{url}/health"))
    .bearer_auth(support::TOKEN)
    .send()
    .await
    .expect("the socket road answered");
  assert_eq!(answer.status(), reqwest::StatusCode::OK, "the socket road answered health");
  let answer = service.raw(reqwest::Method::GET, "/health").send().await.expect("the address answered");
  assert_eq!(answer.status(), reqwest::StatusCode::OK, "the address road answers beside the socket");

  // The published client is built on the same road: its calls travel the socket.
  let by_client = bmo_job_client::JobClient::new(&url, support::TOKEN)
    .expect("the client takes the address")
    .health()
    .await
    .expect("the client's road answered");
  assert!(by_client.ready, "the published client came back over the socket");

  drop(ending);
  served.await.expect("the served roads ended");
  assert!(!std::path::Path::new(&path).exists(), "the stop took the socket path away");
}
