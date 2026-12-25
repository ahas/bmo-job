//! The launch tool's manifest and how it reads a reassignment's item.

use std::path::Path;

use launch_tool::{ENTRIES, ReassignArgs};

fn manifest() -> toml::Table {
  let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tool.toml")).unwrap();

  text.parse().unwrap()
}

#[test]
fn the_manifest_declares_every_entry_the_executable_answers() {
  let manifest = manifest();
  let entries = manifest["entry"].as_array().unwrap();

  for entry in entries {
    let name = entry["name"].as_str().unwrap();

    assert!(ENTRIES.contains(&name), "{name} is not answered");
  }

  assert_eq!(entries.len(), ENTRIES.len());
}

#[test]
fn every_schema_the_manifest_names_is_an_object() {
  let manifest = manifest();
  let dir = Path::new(env!("CARGO_MANIFEST_DIR"));

  for entry in manifest["entry"].as_array().unwrap() {
    for key in ["input", "output"] {
      let Some(file) = entry.get(key).and_then(|value| value.as_str()) else {
        continue;
      };
      let text = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|why| panic!("{file}: {why}"));
      let schema: serde_json::Value = serde_json::from_str(&text).unwrap();

      assert!(schema.is_object(), "{file} is no schema object");
    }
  }
}

#[test]
fn a_reassignment_names_its_item_by_its_number_and_never_by_a_title() {
  let args = |item: serde_json::Value| ReassignArgs {
    item,
    agent: None,
    model: Some("m".to_owned()),
    role: None,
    reason: None,
  };

  assert_eq!(args(serde_json::json!(12)).item_number(), Ok(12));
  assert_eq!(args(serde_json::json!("#12")).item_number(), Ok(12));

  let refused = args(serde_json::json!("repair the queue")).item_number().expect_err("a title");

  assert!(refused.contains("bmo/todo_list"), "{refused}");
  assert!(refused.contains("nothing was stopped or changed"), "{refused}");
}
