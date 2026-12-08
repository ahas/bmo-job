//! The entries that operate the queue judge the session's record before the job service is asked: a record without
//! the operator's grant is refused with who may and the next step, and `bmo/todo_set` keeps its labels anyone's
//! (docs/tools.md, 「Who may operate the queue」). The service named is one nothing answers at, so a call that asked it
//! would say so instead.

use serde_json::{Value, json};
use tool_call::{Answer, Granted, Handed, Service, Session, operator};

fn nowhere() -> Service {
  Service {
    url: "http://127.0.0.1:9".to_owned(),
    token: "test-token".to_owned(),
  }
}

fn handed(entry: &str, arguments: Value, grants: &[&str]) -> Handed {
  Handed {
    protocol: tool_call::PROTOCOL,
    kind: "call".to_owned(),
    entry: format!("bmo/{entry}"),
    arguments,
    session: Session {
      holder_name: "a-supervisor".to_owned(),
      grants: grants
        .iter()
        .map(|resource| Granted {
          resource: (*resource).to_owned(),
        })
        .collect(),
      ..Session::default()
    },
    callback: None,
  }
}

fn said(answer: &Answer) -> String {
  tool_call::result_text(&serde_json::to_value(answer).unwrap())
}

#[tokio::test]
async fn every_change_is_refused_to_a_record_without_the_operator_s_grant() {
  let calls = [
    ("queue_set", json!({ "queue": "todo", "state": "paused" })),
    ("queue_hold_add", json!({ "queue": "todo", "reason": "why" })),
    ("queue_hold_remove", json!({ "queue": "todo", "hold": 1 })),
    ("lease_remove", json!({ "lease": 1 })),
    ("todo_note_remove", json!({ "item": "1", "note": 1 })),
  ];

  for (entry, arguments) in calls {
    let answer = todo_tool::operate::answer(&nowhere(), entry, &handed(entry, arguments, &[])).await;
    let text = said(&answer);

    assert!(answer.is_error, "{entry}");
    assert!(text.contains(operator::OPERATOR_GRANT) && text.contains("Who may:"), "{entry}: {text}");
    assert!(text.contains("Next: ask the platform's operator"), "{entry}: {text}");
  }
}

#[tokio::test]
async fn todo_set_judges_a_change_beyond_labels_and_reaches_the_service_for_the_operator() {
  let change = json!({ "item": "1", "state": "held", "reason": "why" });
  let refused = todo_tool::set(&nowhere(), &handed("todo_set", change.clone(), &[])).await;
  assert!(said(&refused).contains("holds no operator's grant"), "{}", said(&refused));

  let granted = todo_tool::set(&nowhere(), &handed("todo_set", change, &[operator::OPERATOR_GRANT])).await;
  assert!(
    said(&granted).contains("could not be reached"),
    "the operator's change is asked: {}",
    said(&granted)
  );

  let labels =
    todo_tool::set(&nowhere(), &handed("todo_set", json!({ "item": "1", "labels": { "a": "b" } }), &[]))
      .await;
  assert!(said(&labels).contains("could not be reached"), "labels are anyone's: {}", said(&labels));

  let several = json!({ "items": [1, 2], "state": "dropped" });
  let one = todo_tool::set(&nowhere(), &handed("todo_set", several, &[operator::OPERATOR_GRANT])).await;
  assert!(said(&one).contains("names one item"), "{}", said(&one));

  let nothing = todo_tool::set(&nowhere(), &handed("todo_set", json!({ "item": "1" }), &[])).await;
  assert!(said(&nothing).contains("names nothing to change"), "{}", said(&nothing));
}

#[tokio::test]
async fn a_withdrawal_of_an_approval_is_asked_of_the_service() {
  let arguments = json!({ "item": "1", "unapprove": true });
  let answer = todo_tool::approve(&nowhere(), &arguments).await;
  assert!(
    said(&answer).contains("could not be reached"),
    "the withdrawal is asked: {}",
    said(&answer)
  );
}

#[tokio::test]
async fn a_wait_carries_its_reason() {
  // A blank reason is refused before the job service is reached: a wait cannot be set without one.
  let blank = handed("todo_wait", json!({ "item": "1", "why": "   " }), &[]);
  let answer = todo_tool::wait(&nowhere(), &blank.arguments, &blank).await;

  assert!(answer.is_error, "a blank reason is refused");
  assert!(said(&answer).contains("a wait carries its reason"), "{}", said(&answer));

  // A call naming no reason is refused too.
  let none = handed("todo_wait", json!({ "item": "1" }), &[]);
  let answer = todo_tool::wait(&nowhere(), &none.arguments, &none).await;

  assert!(answer.is_error, "a call naming no reason is refused: {}", said(&answer));

  // A reason that names something passes the check and reaches the job service.
  let kept = handed("todo_wait", json!({ "item": "1", "why": "Waits for the database move." }), &[]);
  let answer = todo_tool::wait(&nowhere(), &kept.arguments, &kept).await;

  assert!(said(&answer).contains("could not be reached"), "{}", said(&answer));
}

#[test]
fn a_row_filed_for_an_account_carries_it_as_its_account_label() {
  let mine = Session {
    owner_account: Some("65".to_owned()),
    ..Session::default()
  };
  let labels = todo_tool::filed_labels(Some("opus".to_owned()), &mine);

  assert_eq!(labels.get("account"), Some(&json!("65")));
  assert_eq!(labels.get("model"), Some(&json!("opus")));
  assert!(!todo_tool::filed_labels(None, &Session::default()).contains_key("account"));
}
