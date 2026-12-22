//! The call protocol and the shared access, held to the shapes the host hands and the tools read.

use std::path::PathBuf;

use serde_json::json;
use tool_call::{Answer, Handed, address, entry_name, turn_agent, turn_room, variable};

#[test]
fn a_full_name_answers_by_its_last_part() {
  assert_eq!(entry_name("worker/todo_list"), "todo_list");
  assert_eq!(entry_name("todo_list"), "todo_list");
}

#[test]
fn a_listen_setting_reads_as_an_address() {
  assert_eq!(address("127.0.0.1:13103"), "http://127.0.0.1:13103");
  assert_eq!(address("http://127.0.0.1:13103/"), "http://127.0.0.1:13103");
}

#[test]
fn a_record_ignores_the_fields_this_crate_does_not_read() {
  let handed: Handed = serde_json::from_value(json!({
    "protocol": 1,
    "kind": "call",
    "entry": "bmo/todo_list",
    "arguments": {},
    "session": {
      "holderName": "worker-a",
      "namespaces": ["bmo", "worker"],
      "capabilities": ["queue.read"],
      "grants": [{ "resource": "approve" }],
      "variables": { "BMO_RUN_CHAT": "42" },
      "labels": { "line": "chat" }
    },
    "callback": "/tmp/socket"
  }))
  .unwrap();

  assert_eq!(handed.session.holder_name, "worker-a");
  assert_eq!(turn_room(&handed.session), Some(42));
  assert_eq!(handed.callback, Some(PathBuf::from("/tmp/socket")));
}

#[test]
fn the_agent_and_room_are_read_from_the_run_the_record_s_place_names() {
  let place = tempfile::tempdir().unwrap();
  let session: tool_call::Session = serde_json::from_value(json!({
    "holderName": "holder-a",
    "variables": {},
    "labels": { "place": place.path() }
  }))
  .unwrap();
  let run =
    |body: serde_json::Value| std::fs::write(place.path().join("run.json"), body.to_string()).unwrap();
  let env = json!({ "BMO_RUN_AGENT": "agent-b", "BMO_RUN_CHAT": "-42" });

  run(json!({ "env": env }));
  assert_eq!(turn_agent(&session).as_deref(), Some("agent-b"));
  assert_eq!(turn_room(&session), Some(-42));

  run(json!({ "env": { "BMO_RUN_AGENT": "agent-b", "BMO_RUN_CHAT": "0" } }));
  assert_eq!(turn_room(&session), None, "0 is no room");

  run(json!({ "person": true, "env": env }));
  assert_eq!(turn_agent(&session).as_deref(), Some("holder-a"), "a person's line names no run");
  assert_eq!(turn_room(&session), None);
}

#[test]
fn an_env_file_is_read_by_its_key_value_lines() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("service.env");
  std::fs::write(&path, "# a note\nADDRESS=http://[::1]:1\nTOKEN=abc\n").unwrap();
  let file = tool_call::env_file(&path).unwrap();

  assert_eq!(variable("ADDRESS", &file).as_deref(), Some("http://[::1]:1"));
  assert_eq!(variable("TOKEN", &file).as_deref(), Some("abc"));
  assert_eq!(variable("NOTHING", &file), None);
}

#[test]
fn an_env_file_that_stands_and_does_not_read_is_refused_naming_it() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("service.env");
  std::fs::create_dir(&path).unwrap();

  let refused = tool_call::env_file(&path).unwrap_err();

  assert!(refused.starts_with(&format!("{} does not read", path.display())), "{refused}");
}

#[test]
fn an_env_file_that_does_not_stand_names_nothing() {
  let dir = tempfile::tempdir().unwrap();

  assert!(tool_call::env_file(&dir.path().join("absent.env")).unwrap().is_empty());
}

#[test]
fn a_reading_answers_as_lines_and_as_the_object_the_manifest_names() {
  let answer = Answer::lines(vec!["#1 [open] one".to_owned()]);

  assert!(!answer.is_error);
  assert_eq!(answer.structured.as_ref().unwrap()["lines"][0], "#1 [open] one");
  assert_eq!(answer.content[0]["text"], "#1 [open] one");
}

#[test]
fn the_gate_is_the_one_the_record_names_by_its_address_and_token_file() {
  let dir = tempfile::tempdir().unwrap();
  let token = dir.path().join("gate.token");
  let empty = dir.path().join("empty.token");
  std::fs::write(&token, "secret\n").unwrap();
  std::fs::write(&empty, "").unwrap();
  let record = |file: &std::path::Path| -> tool_call::Session {
    serde_json::from_value(json!({
      "variables": {
        tool_call::DATA_ROOT_VARIABLE: dir.path().display().to_string(),
        tool_call::GATE_URL_VARIABLE: "http://127.0.0.1:1/",
        tool_call::GATE_TOKEN_FILE_VARIABLE: file.display().to_string()
      }
    }))
    .unwrap()
  };

  assert_eq!(
    tool_call::gate_service(&record(&token)),
    Some(tool_call::Service::new("http://127.0.0.1:1", "secret"))
  );
  assert_eq!(
    tool_call::gate_service(&record(&empty)),
    None,
    "a token file holding nothing names no gate"
  );
}

#[test]
fn a_change_of_labels_names_its_items_one_way_and_at_least_one_key() {
  use tool_call::labels::{Named, merge_of};

  assert_eq!(Named::of(Some("12".to_owned()), None, None), Ok(Named::One("12".to_owned())));
  assert_eq!(Named::of(None, Some(vec![1, 2]), Some(" ".to_owned())), Ok(Named::Several(vec![1, 2])));
  assert!(Named::of(Some("12".to_owned()), Some(vec![1]), None).is_err());
  assert!(Named::of(None, Some(vec![]), None).is_err());
  assert!(merge_of(&json!({})).is_err());
  assert!(merge_of(&json!({ "model": 3 })).is_err());
  assert_eq!(merge_of(&json!({ "model": "m", "follows": null })).unwrap().len(), 2);
}

#[test]
fn an_owner_account_that_is_no_account_is_refused_rather_than_read_as_the_platform_s() {
  let record = |owner: serde_json::Value| -> tool_call::Session {
    serde_json::from_value(json!({ "ownerAccount": owner })).unwrap()
  };

  assert_eq!(tool_call::owner_account(&record(json!("7"))), Ok(Some(7)));
  assert_eq!(tool_call::owner_account(&record(json!(null))), Ok(None), "the deployment's own caller");
  assert_eq!(tool_call::owner_account(&record(json!(" "))), Ok(None), "a blank name names none");
  for named in ["seven", "0", "-3"] {
    assert!(tool_call::owner_account(&record(json!(named))).is_err(), "{named} is no account");
  }
}

#[test]
fn the_data_root_is_the_one_the_record_or_the_process_names_and_no_home_stands_in_for_it() {
  let named: tool_call::Session =
    serde_json::from_value(json!({ "variables": { tool_call::DATA_ROOT_VARIABLE: "/srv/data" } })).unwrap();
  let none = tool_call::Session::default();

  assert_eq!(
    tool_call::data_root_named(&named, Some("/other".to_owned())).unwrap(),
    PathBuf::from("/srv/data")
  );
  assert_eq!(
    tool_call::data_root_named(&none, Some("/other".to_owned())).unwrap(),
    PathBuf::from("/other")
  );

  let refused = tool_call::data_root_named(&none, None).unwrap_err();

  assert!(refused.contains(tool_call::DATA_ROOT_VARIABLE), "{refused}");
  assert!(!refused.contains("HOME"), "{refused}");
}
