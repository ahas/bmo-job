//! The queue tool's manifest and its two readings' shapes.

mod operate;
mod titles;

use std::path::Path;

use serde_json::json;
use todo_tool::titles::AsWritten;
use todo_tool::{
  ENTRIES, ListArgs, Reader, SHOWN_CHARS, SHOWN_NOTES, SHOWN_REPORTS, ShowArgs, answered, cut, is_final,
  item_line, note_line, states,
};

fn manifest() -> toml::Table {
  let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tool.toml")).unwrap();

  text.parse().unwrap()
}

#[test]
fn the_manifest_declares_every_entry_the_executable_answers() {
  let manifest = manifest();
  let entries = manifest["entry"].as_array().unwrap();

  for entry in entries {
    let namespace = entry["namespace"].as_str().unwrap();
    let name = entry["name"].as_str().unwrap();

    assert!(ENTRIES.contains(&name), "{namespace}/{name} is not answered");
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
fn the_default_reading_asks_for_what_is_open() {
  assert_eq!(states(&ListArgs::default()).as_deref(), Some("draft,open,leased"));
}

#[test]
fn each_filter_asks_for_its_own_state() {
  let list = |all, pending, held, merged| {
    states(&ListArgs {
      all,
      pending,
      held,
      merged,
      chat: None,
    })
  };

  assert_eq!(list(None, Some(true), None, None).as_deref(), Some("draft"));
  assert_eq!(list(None, None, Some(true), None).as_deref(), Some("held"));
  assert_eq!(list(None, None, None, Some(true)).as_deref(), Some("merged"));
  assert_eq!(list(Some(true), Some(true), Some(true), Some(true)), None);
}

#[test]
fn an_item_reads_as_one_line() {
  let item = json!({
    "id": 12,
    "state": "open",
    "title": "Repair the queue",
    "assigneeName": "bmo-job"
  });

  assert_eq!(item_line(&item, &AsWritten), "#12 [open] Repair the queue · bmo-job");
}

#[test]
fn a_merged_item_names_the_row_it_went_into() {
  let item = json!({ "id": 3, "state": "merged", "title": "Duplicate", "mergedInto": 2 });

  assert_eq!(item_line(&item, &AsWritten), "#3 [merged] Duplicate · merged into #2");
}

#[test]
fn the_worker_namespace_alone_reads_titles_in_the_worker_s_language() {
  assert_eq!(Reader::of("worker/todo_show"), Reader::Worker);
  assert_eq!(Reader::of("worker/todo_list"), Reader::Worker);
  assert_eq!(
    Reader::of("bmo/todo_show"),
    Reader::Chat,
    "the host hands the full name, its last part alike"
  );
  assert_eq!(Reader::of("bmo/todo_list"), Reader::Chat);
}

#[test]
fn a_long_record_folds_the_oldest_and_answers_whole_with_full() {
  let notes: Vec<serde_json::Value> = (1..=40).map(|id| json!({ "id": id, "text": "note" })).collect();
  let (kept, folded) = answered(&notes, SHOWN_NOTES, |_| false, false);

  assert_eq!(kept.len(), SHOWN_NOTES, "the answer holds the newest few, not the whole gathering");
  assert_eq!(kept[0]["id"], json!(35), "oldest of them first");
  assert_eq!(kept[SHOWN_NOTES - 1]["id"], json!(40));
  assert_eq!(folded, 40 - SHOWN_NOTES);

  let (every, folded) = answered(&notes, SHOWN_NOTES, |_| false, true);

  assert_eq!(every.len(), 40, "full answers every one");
  assert_eq!(folded, 0);
  assert_eq!(
    answered(&notes[..3], SHOWN_NOTES, |_| false, false).1,
    0,
    "a short record folds nothing"
  );
}

#[test]
fn a_final_report_and_an_open_question_are_never_folded_away() {
  let reports: Vec<serde_json::Value> = (1..=9)
    .map(|id| json!({ "id": id, "kind": if id == 3 { "final" } else { "held" }, "body": "an account" }))
    .collect();
  let (kept, folded) = answered(&reports, SHOWN_REPORTS, is_final, false);
  let ids: Vec<i64> = kept.iter().filter_map(|one| one["id"].as_i64()).collect();

  assert_eq!(ids, [3, 7, 8, 9], "the job's ending stands beside the newest three");
  assert_eq!(folded, 5);
  assert!(is_final(&reports[2]) && !is_final(&reports[3]));

  let questions: Vec<serde_json::Value> = (1..=12)
    .map(|id| json!({ "id": id, "state": if id == 2 { "open" } else { "answered" } }))
    .collect();
  let waiting = |question: &serde_json::Value| question["state"] == "open";
  let (kept, _folded) = answered(&questions, 8, waiting, false);

  assert_eq!(kept.len(), 9, "the question still waiting on its answer stands among the newest eight");
}

#[test]
fn a_folded_reading_answers_what_it_keeps_whole_and_a_full_one_cuts_as_it_always_did() {
  let long = "a".repeat(SHOWN_CHARS + 25);
  let note = json!({ "id": 7, "actorName": "tester", "text": long });

  assert!(note_line(&note, true).ends_with('a'), "whole: nothing is left out");
  assert!(note_line(&note, false).ends_with("(25 more characters not shown)"));
  assert!(cut(&long).ends_with("(25 more characters not shown)"));
  assert_eq!(cut("short"), "short");
}

#[test]
fn only_a_call_that_asks_for_the_whole_reading_gets_it() {
  let plain: ShowArgs = serde_json::from_value(json!({ "item": "7" })).expect("the item alone reads");
  let whole: ShowArgs =
    serde_json::from_value(json!({ "item": "7", "full": true })).expect("the item with the flag reads");

  assert!(!plain.full);
  assert!(whole.full);

  let schema: serde_json::Value = serde_json::from_str(
    &std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("todo_show.json")).unwrap(),
  )
  .expect("the schema reads");

  assert_eq!(schema["properties"]["full"]["type"], "boolean", "the entry offers the whole reading");
  assert_eq!(schema["required"], json!(["item"]), "and it is never required");
}
