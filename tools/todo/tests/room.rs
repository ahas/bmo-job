//! The chat entries of an agent held to one room (docs/tools.md, 「The todo tool」), asked of the built tool with no
//! variable of this process, so it reaches the stand-ins alone: another room's item is neither read nor changed.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

// Item 2 of another room comes first and item 1 of the room on a second page.
fn item(id: i64) -> Value {
  let room = if id == 1 { -7 } else { -8 };

  json!({ "id": id, "state": "draft", "title": "Repair the queue", "scope": "project:3", "roomId": room })
}

struct Deployment {
  root: tempfile::TempDir,
  changes: Arc<Mutex<Vec<Value>>>,
}

async fn served(app: Router) -> String {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let address = listener.local_addr().unwrap().to_string();

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  address
}

async fn receiver(Query(query): Query<BTreeMap<String, String>>) -> (StatusCode, Json<Value>) {
  match query["supervisor"].as_str() {
    "of-the-room" => (StatusCode::OK, Json(json!({ "account": 7, "room": -7 }))),
    "a-worker" => (
      StatusCode::NOT_FOUND,
      Json(json!({ "code": "unknown-supervisor", "error": "no such supervisor" })),
    ),
    _ => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "not now" }))),
  }
}

async fn deployment() -> Deployment {
  let changes: Arc<Mutex<Vec<Value>>> = Arc::default();
  let heard = changes.clone();
  let changed = move |Json(body): Json<Value>| {
    let heard = heard.clone();

    async move {
      heard.lock().unwrap().push(body);
      Json(json!({ "changed": [], "refused": [] }))
    }
  };
  let pages = |Query(query): Query<BTreeMap<String, String>>| async move {
    let first = !query.contains_key("after");

    Json(json!({ "items": [item(if first { 2 } else { 1 })], "more": first }))
  };
  let none = || async { Json(json!({ "items": [], "more": false })) };
  let job = served(
    Router::new()
      .route("/items", get(pages).patch(changed.clone()))
      .route("/items/{id}", get(|Path(id): Path<i64>| async move { Json(item(id)) }).patch(changed))
      .route("/items/{id}/notes", get(none))
      .route("/items/{id}/reports", get(none))
      .route("/questions", get(none)),
  )
  .await;
  let receiver = served(Router::new().route("/acting-account", get(receiver))).await;
  let root = tempfile::tempdir().unwrap();
  let env = root.path().join("env");

  std::fs::create_dir(&env).unwrap();
  std::fs::write(env.join("bmo-job.toml"), format!("[server]\nlisten = \"{job}\"\n")).unwrap();
  std::fs::write(env.join("job.token"), "job-token").unwrap();
  std::fs::write(
    env.join("receiver.env"),
    format!("RECEIVER_ADDRESS=http://{receiver}\nRECEIVER_TOKEN=receiver-token\n"),
  )
  .unwrap();

  Deployment { root, changes }
}

impl Deployment {
  // Whether the entry was refused `agent`, and what it said.
  async fn ask(&self, agent: &str, entry: &str, arguments: Value) -> (bool, String) {
    let call = json!({
      "protocol": tool_call::PROTOCOL, "kind": "call", "entry": entry, "arguments": arguments,
      "session": { "holderName": agent, "variables": { "BMO_DATA_DIR": self.root.path() } },
    });
    let mut tool = tokio::process::Command::new(env!("CARGO_BIN_EXE_todo-tool"))
      .env_clear()
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .kill_on_drop(true)
      .spawn()
      .unwrap();

    tool.stdin.take().unwrap().write_all(call.to_string().as_bytes()).await.unwrap();

    let answer: Value = serde_json::from_slice(&tool.wait_with_output().await.unwrap().stdout).unwrap();

    (answer["isError"] == true, answer["content"][0]["text"].as_str().unwrap().to_owned())
  }
}

#[tokio::test]
async fn an_item_of_another_room_is_neither_read_nor_changed() {
  let deployment = deployment().await;
  let calls = [
    ("bmo/todo_show", json!({ "item": "2" })),
    ("bmo/todo_approve", json!({ "item": "2" })),
    ("bmo/todo_append", json!({ "item": "2", "text": "words" })),
    ("bmo/todo_set", json!({ "items": [1, 2], "labels": { "a": "b" } })),
    ("bmo/todo_set", json!({ "item": "1", "state": "merged", "mergedInto": 2 })),
    ("bmo/todo_list", json!({ "chat": -8 })),
  ];

  for (entry, arguments) in calls {
    let (refused, said) = deployment.ask("of-the-room", entry, arguments.clone()).await;

    assert!(refused && said.contains("its own room"), "{entry} {arguments}: {said}");
  }

  assert!(deployment.changes.lock().unwrap().is_empty(), "a refused call changes nothing");

  let (refused, said) = deployment.ask("of-the-room", "bmo/todo_show", json!({ "item": "1" })).await;

  assert!(!refused, "{said}");
}

#[tokio::test]
async fn the_room_s_items_alone_are_listed_and_found_by_title_or_label() {
  let deployment = deployment().await;
  let (_, listed) = deployment.ask("of-the-room", "bmo/todo_list", json!({})).await;

  assert!(listed.contains("#1 ") && !listed.contains("#2 "), "{listed}");

  let waiting = json!({ "waiting": "a", "labels": { "a": "b" } });

  deployment.ask("of-the-room", "bmo/todo_set", waiting).await;

  assert_eq!(deployment.changes.lock().unwrap()[0]["ids"], json!([1]));
}

#[tokio::test]
async fn an_agent_held_to_no_room_reads_any_item_and_one_the_receiver_does_not_say_for_reads_none() {
  let deployment = deployment().await;
  let (refused, said) = deployment.ask("a-worker", "bmo/todo_show", json!({ "item": "2" })).await;

  assert!(!refused, "{said}");

  let (refused, said) = deployment.ask("unread", "bmo/todo_show", json!({ "item": "1" })).await;

  assert!(refused && said.contains("was not read"), "{said}");
}
