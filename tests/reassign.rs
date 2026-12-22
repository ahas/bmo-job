//! Labels set on many items, an item's work moved to another agent or model on the owner's word, and the records
//! the service keeps as written, through the real server (docs/tools.md, `bmo/todo_set` and `bmo/job_reassign`;
//! docs/cli.md, 「The item's verbs」; docs/api.md, Items, "Closed, never deleted"). The agency is a stand-in on
//! loopback that answers its jobs and its job stop.

use crate::support;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use bmo_job::todo_cli::{SetArgs, set};
use bmo_job_client::{
  Frozen, ItemChange, ItemState, JobClient, LeaseAsk, LeaseWait, NewReport, NewReview, ReportKind,
  ReviewKind, WaitQuery,
};
use serde_json::{Value, json};
use tool_call::Service as Reached;
use tool_call::labels;
use tool_call::reassign::{DEFAULT_REASON, Move, Reach, reassign};

use support::{Service, TOKEN};

const AGENT: &str = "the-supervisor";

fn reached(service: &Service) -> Reached {
  Reached::new(service.url.clone(), TOKEN)
}

fn labelled(pairs: &[(&str, &str)]) -> ItemChange {
  ItemChange {
    labels: Some(pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()),
    ..ItemChange::default()
  }
}

// A lease on the item holding its assignment labels fixed, as a running job's does.
async fn leased(client: &JobClient, queue: &str, item: i64) -> i64 {
  let ask = LeaseAsk {
    queue_name: queue.to_owned(),
    holder_name: "agency".to_owned(),
    ttl_ms: 60_000,
    assignee_name: None,
    item_id: Some(item),
    frozen: Some(Frozen {
      fields: vec![],
      labels: vec!["agent".to_owned(), "model".to_owned(), "role".to_owned()],
      reason: Some("job 5 runs on its launch's agent".to_owned()),
    }),
  };

  client
    .take_lease(&ask, &LeaseWait { wait_ms: None })
    .await
    .expect("answered")
    .expect("leased")
    .id
}

// What the stand-in agency holds: the job it answers as running, the stop it answers, the lease the stop gives back,
// and every stop asked of it.
#[derive(Clone)]
struct Agency {
  job: Option<i64>,
  stop: (StatusCode, Value),
  lease: Option<(JobClient, i64)>,
  asked: Arc<Mutex<Vec<Value>>>,
}

async fn agency(held: Agency) -> Reached {
  let jobs = get(|State(held): State<Agency>| async move {
    let items: Vec<Value> =
      held.job.into_iter().map(|id| json!({ "id": id, "state": "running" })).collect();

    Json(json!({ "items": items, "more": false }))
  });
  let stops = post(|State(held): State<Agency>, Json(ask): Json<Value>| async move {
    held.asked.lock().unwrap().push(ask);

    if held.stop.0 == StatusCode::OK
      && let Some((client, lease)) = &held.lease
    {
      client.release_lease(*lease).await.expect("the stopped job's lease is given back");
    }

    (held.stop.0, Json(held.stop.1.clone()))
  });
  let app = Router::new().route("/jobs", jobs).route("/job-stops", stops).with_state(held);
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  Reached::new(url, "agency-token")
}

fn stopping(stop: (StatusCode, Value)) -> Agency {
  Agency {
    job: None,
    stop,
    lease: None,
    asked: Arc::default(),
  }
}

fn to_model(model: &str) -> Move {
  Move {
    model: Some(model.to_owned()),
    ..Move::default()
  }
}

#[tokio::test]
async fn a_running_job_is_stopped_and_its_item_moved_and_left_open() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "moved work").await;
  client
    .change_item(item.id, &labelled(&[("agent", "first"), ("model", "old")]))
    .await
    .unwrap();
  let lease = leased(&client, "todo", item.id).await;
  let asked = Arc::default();
  let agency = agency(Agency {
    job: Some(5),
    stop: (StatusCode::OK, json!({ "id": 5, "state": "stopped" })),
    lease: Some((client.clone(), lease)),
    asked: Arc::clone(&asked),
  })
  .await;
  let job = reached(&service);
  let reach = Reach {
    job: &job,
    agency: &agency,
    agent: AGENT,
  };
  let read = tool_call::get(&job, &format!("/items/{}", item.id), &[]).await.unwrap();

  let lines = reassign(reach, &read, &to_model("new")).await.expect("moved");

  assert_eq!(lines[0], "Stopped job #5.");
  assert_eq!(
    lines[1],
    format!("Item #{} now carries model=new.", item.id),
    "the agent label is taken off"
  );
  assert_eq!(lines[2], "It is open for its next launch.");
  assert_eq!(
    asked.lock().unwrap().as_slice(),
    [json!({ "agentName": AGENT, "jobId": 5, "reason": DEFAULT_REASON })]
  );

  let moved = client.item(item.id).await.unwrap();
  let notes = client.notes(item.id, &WaitQuery::default()).await.unwrap();

  assert_eq!(moved.state, ItemState::Open);
  // The item stands in the queue again, and the lease given back kept its waiting reason on it.
  assert_eq!(
    moved.labels,
    BTreeMap::from([
      ("model".to_owned(), "new".to_owned()),
      ("wait-reason".to_owned(), "lease-released".to_owned())
    ])
  );
  assert_eq!(notes.items.last().map(|note| note.actor_name.as_str()), Some(AGENT));
  assert!(notes.items.last().unwrap().text.starts_with("Moved to model=new"));
}

#[tokio::test]
async fn a_stop_the_agency_refuses_changes_nothing_and_says_what_to_do() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "running work").await;
  client.change_item(item.id, &labelled(&[("agent", "first")])).await.unwrap();
  leased(&client, "todo", item.id).await;
  let agency = agency(Agency {
    job: Some(5),
    ..stopping((StatusCode::CONFLICT, json!({ "error": "job 5 is ending" })))
  })
  .await;
  let job = reached(&service);
  let read = tool_call::get(&job, &format!("/items/{}", item.id), &[]).await.unwrap();
  let reach = Reach {
    job: &job,
    agency: &agency,
    agent: AGENT,
  };

  let refused = reassign(reach, &read, &to_model("new")).await.expect_err("refused");

  assert!(
    refused.starts_with(&format!("job #5 of item #{} was not stopped", item.id)),
    "{refused}"
  );
  assert!(refused.contains("Read the room's jobs"), "{refused}");
  assert_eq!(client.item(item.id).await.unwrap().labels["agent"], "first");
}

#[tokio::test]
async fn a_finished_item_an_unnamed_target_and_a_lease_holding_the_labels_are_refused_with_the_next_step() {
  let service = Service::start().await;
  let client = service.client();
  let agency = agency(stopping((StatusCode::OK, json!({})))).await;
  let job = reached(&service);
  let reach = Reach {
    job: &job,
    agency: &agency,
    agent: AGENT,
  };
  let dropped = service.open_item("todo", "dropped work").await;
  client
    .change_item(
      dropped.id,
      &ItemChange {
        state: Some(ItemState::Dropped),
        ..ItemChange::default()
      },
    )
    .await
    .unwrap();
  let read = tool_call::get(&job, &format!("/items/{}", dropped.id), &[]).await.unwrap();

  let finished = reassign(reach, &read, &to_model("new")).await.expect_err("refused");
  let unnamed = reassign(reach, &read, &Move::default()).await.expect_err("refused");

  assert!(finished.contains("is dropped") && finished.contains("nobody moves it"), "{finished}");
  assert!(unnamed.starts_with("name where the work moves"), "{unnamed}");

  // A lease an ended job keeps for its item's close: no job runs, and the labels stay fixed until it ends.
  let kept = service.open_item("todo", "closing work").await;
  leased(&client, "todo", kept.id).await;
  let read = tool_call::get(&job, &format!("/items/{}", kept.id), &[]).await.unwrap();

  let frozen = reassign(reach, &read, &to_model("new")).await.expect_err("refused");

  assert!(frozen.contains("(item-frozen)"), "{frozen}");
  assert!(frozen.contains("Nobody changes them while that lease stands"), "{frozen}");
}

#[tokio::test]
async fn a_held_item_is_opened_again_on_its_new_agent() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "held work").await;
  client
    .change_item(
      item.id,
      &ItemChange {
        state: Some(ItemState::Held),
        reason: Some("waits for its agent".to_owned()),
        ..ItemChange::default()
      },
    )
    .await
    .unwrap();
  let agency = agency(stopping((StatusCode::OK, json!({})))).await;
  let job = reached(&service);
  let reach = Reach {
    job: &job,
    agency: &agency,
    agent: AGENT,
  };
  let read = tool_call::get(&job, &format!("/items/{}", item.id), &[]).await.unwrap();
  let moved = Move {
    agent: Some("second".to_owned()),
    role: Some("builder".to_owned()),
    reason: Some("The owner moved it.".to_owned()),
    ..Move::default()
  };

  let lines = reassign(reach, &read, &moved).await.expect("moved");

  assert_eq!(
    lines,
    [
      format!("Item #{} now carries agent=second, role=builder.", item.id),
      "It is open for its next launch.".to_owned()
    ]
  );
  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Open);
}

#[tokio::test]
async fn labels_are_set_on_every_waiting_item_and_a_fixed_one_is_refused_with_its_next_step() {
  let service = Service::start().await;
  let client = service.client();
  let waiting = service.open_item("todo", "waiting work").await;
  let running = service.open_item("todo", "running work").await;
  let other = service.open_item("todo", "other work").await;
  for item in [waiting.id, running.id] {
    client.change_item(item, &labelled(&[("model", "old"), ("lane", "a")])).await.unwrap();
  }
  client.change_item(other.id, &labelled(&[("model", "other")])).await.unwrap();
  leased(&client, "todo", running.id).await;
  let job = reached(&service);
  let by_label = SetArgs {
    waiting: Some("model=old".to_owned()),
    set: vec!["model=new".to_owned(), "repositories=bmo-job,bmo-chat".to_owned()],
    unset: vec!["lane".to_owned()],
    ..SetArgs::default()
  };

  let (lines, every) = set(&job, &by_label).await.expect("set");

  assert!(every, "the leased item is not waiting, so it is not named");
  assert_eq!(lines.len(), 1);
  assert_eq!(
    client.item(waiting.id).await.unwrap().labels,
    BTreeMap::from([
      ("model".to_owned(), "new".to_owned()),
      ("repositories".to_owned(), "bmo-job,bmo-chat".to_owned()),
      ("wait-reason".to_owned(), "approved".to_owned())
    ])
  );
  assert_eq!(client.item(other.id).await.unwrap().labels["model"], "other");

  let by_number = SetArgs {
    items: vec![running.id, other.id],
    set: vec!["model=new".to_owned()],
    ..SetArgs::default()
  };

  let (lines, every) = set(&job, &by_number).await.expect("set");
  let refused: Value = serde_json::from_str(&lines[1]).unwrap();

  assert!(!every);
  assert_eq!(refused["itemId"], running.id);
  assert_eq!(refused["code"], "item-frozen");
  assert!(refused["next"].as_str().unwrap().contains("bmo/job_reassign"), "{refused}");
  assert_eq!(client.item(other.id).await.unwrap().labels["model"], "new");
  assert_eq!(client.item(running.id).await.unwrap().labels["model"], "old");
}

#[tokio::test]
async fn an_item_is_never_deleted_and_a_kept_record_refuses_every_change() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "kept work").await;
  let report = client
    .add_report(
      item.id,
      &NewReport {
        kind: ReportKind::Progress,
        body: "halfway".to_owned(),
        actor_name: "runner".to_owned(),
        labels: BTreeMap::new(),
      },
    )
    .await
    .unwrap();
  let review = client
    .add_review(
      item.id,
      &NewReview {
        kind: ReviewKind::Report,
        body: "done".to_owned(),
        actor_name: "runner".to_owned(),
        r#ref: None,
        stage: None,
        round: None,
        labels: BTreeMap::new(),
      },
    )
    .await
    .unwrap();
  let asked = [
    (reqwest::Method::DELETE, format!("/items/{}", item.id), "is never deleted"),
    (
      reqwest::Method::DELETE,
      format!("/items/{}/reports/{}", item.id, report.id),
      "nobody may change",
    ),
    (
      reqwest::Method::PATCH,
      format!("/items/{}/reports/{}", item.id, report.id),
      "nobody may change",
    ),
    (
      reqwest::Method::PUT,
      format!("/items/{}/reviews/{}", item.id, review.id),
      "nobody may change",
    ),
    (reqwest::Method::DELETE, "/events/1".to_owned(), "nobody may change"),
  ];

  for (method, path, says) in asked {
    let answer = service.raw(method.clone(), &path).json(&json!({})).send().await.unwrap();
    let status = answer.status();
    let body: Value = answer.json().await.unwrap();

    assert_eq!((status.as_u16(), body["code"].as_str()), (422, Some("record-kept")), "{method} {path}");
    assert!(body["error"].as_str().unwrap().contains(says), "{method} {path}: {body}");
    assert_eq!(body["whoMay"], "nobody", "{method} {path}");
    assert!(
      body["next"]
        .as_str()
        .is_some_and(|next| next.contains("/items/") || next.contains("event")),
      "{body}"
    );
  }

  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Open, "the item stands");
}

#[tokio::test]
async fn an_item_leased_with_nothing_fixed_says_who_holds_it() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "held by a harness").await;
  let ask = LeaseAsk {
    queue_name: "todo".to_owned(),
    holder_name: "a-harness".to_owned(),
    ttl_ms: 60_000,
    assignee_name: None,
    item_id: Some(item.id),
    frozen: None,
  };
  client.take_lease(&ask, &LeaseWait { wait_ms: None }).await.unwrap().expect("leased");
  let agency = agency(stopping((StatusCode::OK, json!({})))).await;
  let job = reached(&service);
  let reach = Reach {
    job: &job,
    agency: &agency,
    agent: AGENT,
  };
  let read = tool_call::get(&job, &format!("/items/{}", item.id), &[]).await.unwrap();

  let lines = reassign(reach, &read, &to_model("new")).await.expect("moved");

  assert_eq!(
    lines.last().map(String::as_str),
    Some("It stays leased by a-harness until that lease ends.")
  );
}

#[tokio::test]
async fn a_label_more_waiting_items_carry_than_one_change_takes_is_refused_with_their_count() {
  let changes = Arc::new(Mutex::new(0));
  let changed = changes.clone();
  let pages = get(|Query(asked): Query<HashMap<String, String>>| async move {
    let most = labels::MOST as i64;
    let after = asked.get("after").map_or(0, |after| after.parse::<i64>().unwrap());
    let last = if after == 0 { most } else { most + 1 };
    let items: Vec<Value> = (after + 1..=last).map(|id| json!({ "id": id })).collect();

    Json(json!({ "items": items, "more": last == most }))
  });
  let app = Router::new().route(
    "/items",
    pages.patch(move || async move {
      *changed.lock().unwrap() += 1;

      Json(json!({ "changed": [], "refused": [] }))
    }),
  );
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let job = Reached::new(format!("http://{}", listener.local_addr().unwrap()), TOKEN);
  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
  let wide = SetArgs {
    waiting: Some("lane=wide".to_owned()),
    set: vec!["model=new".to_owned()],
    ..SetArgs::default()
  };

  let refused = set(&job, &wide).await.expect_err("refused");

  assert_eq!(refused, labels::too_many("lane=wide", labels::MOST + 1));
  assert_eq!(*changes.lock().unwrap(), 0, "nothing changed");
}

#[test]
fn the_shell_verb_refuses_a_harness_s_shell_and_a_job_s_run_before_anything_is_asked() {
  for variable in ["CLAUDE_PID", "BMO_RUN_NAME"] {
    let ran = std::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"))
      .args(["job", "reassign", "12", "--model", "m"])
      .env_remove("CLAUDE_PID")
      .env_remove("BMO_RUN_NAME")
      .env(variable, "4242")
      .env("BMO_JOB_URL", "http://127.0.0.1:9")
      .env("BMO_JOB_TOKEN", TOKEN)
      .stdin(std::process::Stdio::null())
      .output()
      .expect("the command runs");
    let said = String::from_utf8_lossy(&ran.stderr);

    assert_eq!(ran.status.code(), Some(1), "{variable}: {said}");
    assert!(said.contains(variable) && said.contains("bmo/job_reassign"), "{variable}: {said}");
  }
}

/// The shell verb is the job service's own, so it asks the agency under that service's key.
#[tokio::test]
async fn the_shell_verb_asks_the_agency_under_the_job_service_s_key() {
  let service = Service::start().await;
  let item = service.open_item("todo", "moved from a shell").await;
  let heard: Arc<Mutex<Vec<String>>> = Arc::default();
  let bearers = heard.clone();
  let app = Router::new().fallback(move |headers: axum::http::HeaderMap| async move {
    let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).unwrap_or_default();

    bearers.lock().unwrap().push(bearer.to_owned());

    Json(json!({ "items": [], "more": false }))
  });
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let agency = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  let root = tempfile::tempdir().expect("a data root");

  std::fs::create_dir_all(root.path().join("env/identity")).expect("the identity folder");
  std::fs::write(root.path().join("env/identity/job.token"), "job-test-key\n").expect("the job key");
  std::fs::write(root.path().join("env/identity/agency.token"), "agency-test-key\n")
    .expect("the other key");

  let ran = tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .args(["job", "reassign", &item.id.to_string(), "--model", "m"])
    .env_remove("CLAUDE_PID")
    .env_remove("BMO_RUN_NAME")
    .env("BMO_DATA_DIR", root.path())
    .env("BMO_AGENCY_URL", &agency)
    .env("AGENCY_CONTROL_TOKEN", "control-test-token")
    .env("BMO_TURN_AGENT", AGENT)
    .env("BMO_JOB_URL", &service.url)
    .env("BMO_JOB_TOKEN", TOKEN)
    .stdin(std::process::Stdio::null())
    .kill_on_drop(true)
    .output()
    .await
    .expect("the command runs");
  let said = String::from_utf8_lossy(&ran.stderr);
  let heard = heard.lock().unwrap();

  assert!(ran.status.success(), "{said}");
  assert!(!heard.is_empty());
  assert!(heard.iter().all(|bearer| bearer == "Bearer job-test-key"), "{heard:?}");
}
