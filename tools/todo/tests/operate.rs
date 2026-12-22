//! The entries that operate the queue leave the judgement to the job service, which weighs the relations of the
//! person the session acts for (docs/tools.md, 「Who may operate the queue」); `bmo/todo_set` judges only the shape of
//! the call. The service named is one nothing answers at, so a call that asked it says so.

use serde_json::{Value, json};
use tool_call::{Answer, Handed, Service, Session};

fn nowhere() -> Service {
  Service::new("http://127.0.0.1:9", "test-token")
}

fn handed(entry: &str, arguments: Value) -> Handed {
  Handed {
    protocol: tool_call::PROTOCOL,
    kind: "call".to_owned(),
    entry: format!("bmo/{entry}"),
    arguments,
    session: Session {
      holder_name: "a-supervisor".to_owned(),
      ..Session::default()
    },
    callback: None,
  }
}

fn said(answer: &Answer) -> String {
  tool_call::result_text(&serde_json::to_value(answer).unwrap())
}

#[tokio::test]
async fn every_change_is_asked_of_the_service_whatever_the_session_holds() {
  let calls = [
    ("queue_set", json!({ "queue": "todo", "state": "paused" })),
    ("queue_hold_add", json!({ "queue": "todo", "reason": "why" })),
    ("queue_hold_remove", json!({ "queue": "todo", "hold": 1 })),
    ("lease_remove", json!({ "lease": 1 })),
    ("todo_note_remove", json!({ "item": "1", "note": 1 })),
  ];

  for (entry, arguments) in calls {
    let answer = todo_tool::operate::answer(&nowhere(), entry, &handed(entry, arguments)).await;
    let text = said(&answer);

    assert!(answer.is_error, "{entry}");
    assert!(text.contains("could not be reached"), "{entry}: {text}");
  }
}

#[tokio::test]
async fn todo_set_judges_the_shape_of_a_change_and_asks_the_service_the_rest() {
  let change = json!({ "item": "1", "state": "held", "reason": "why" });
  let asked = todo_tool::changing::set(&nowhere(), &handed("todo_set", change)).await;
  assert!(said(&asked).contains("could not be reached"), "the change is asked: {}", said(&asked));

  let labels = todo_tool::changing::set(
    &nowhere(),
    &handed("todo_set", json!({ "item": "1", "labels": { "a": "b" } })),
  )
  .await;
  assert!(said(&labels).contains("could not be reached"), "labels are asked: {}", said(&labels));

  let several = json!({ "items": [1, 2], "state": "dropped" });
  let one = todo_tool::changing::set(&nowhere(), &handed("todo_set", several)).await;
  assert!(said(&one).contains("names one item"), "{}", said(&one));

  let nothing = todo_tool::changing::set(&nowhere(), &handed("todo_set", json!({ "item": "1" }))).await;
  assert!(said(&nothing).contains("names nothing to change"), "{}", said(&nothing));
}

#[test]
fn todo_set_carries_heldbyowner_into_the_change() {
  let named: todo_tool::operate::ItemArgs =
    serde_json::from_value(json!({ "state": "held", "reason": "why", "heldByOwner": true })).unwrap();
  assert_eq!(named.change().unwrap().held_by_owner, Some(true));

  let unnamed: todo_tool::operate::ItemArgs = serde_json::from_value(json!({ "state": "open" })).unwrap();
  assert_eq!(unnamed.change().unwrap().held_by_owner, None);
}

#[tokio::test]
async fn a_withdrawal_of_an_approval_is_asked_of_the_service() {
  let arguments = json!({ "item": "1", "unapprove": true });
  let answer = todo_tool::changing::approve(&nowhere(), Default::default(), &arguments).await;
  assert!(
    said(&answer).contains("could not be reached"),
    "the withdrawal is asked: {}",
    said(&answer)
  );
}

#[tokio::test]
async fn a_wait_carries_its_reason() {
  // A blank reason is refused before the job service is reached: a wait cannot be set without one.
  let blank = handed("todo_wait", json!({ "item": "1", "why": "   " }));
  let answer = todo_tool::changing::wait(&nowhere(), &blank.arguments, &blank).await;

  assert!(answer.is_error, "a blank reason is refused");
  assert!(said(&answer).contains("a wait carries its reason"), "{}", said(&answer));

  // A call naming no reason is refused too.
  let none = handed("todo_wait", json!({ "item": "1" }));
  let answer = todo_tool::changing::wait(&nowhere(), &none.arguments, &none).await;

  assert!(answer.is_error, "a call naming no reason is refused: {}", said(&answer));

  // A reason that names something passes the check and reaches the job service.
  let kept = handed("todo_wait", json!({ "item": "1", "why": "Waits for the database move." }));
  let answer = todo_tool::changing::wait(&nowhere(), &kept.arguments, &kept).await;

  assert!(said(&answer).contains("could not be reached"), "{}", said(&answer));
}

#[test]
fn a_row_filed_for_an_account_carries_it_as_its_account_label() {
  let labels = todo_tool::changing::filed_labels(Some("opus".to_owned()), Some(65));

  assert_eq!(labels.get("account"), Some(&json!("65")));
  assert_eq!(labels.get("model"), Some(&json!("opus")));
  assert!(!todo_tool::changing::filed_labels(None, None).contains_key("account"));
}
