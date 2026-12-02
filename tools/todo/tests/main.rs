//! The queue tool's manifest and its two readings' shapes.

mod operate;
mod titles;

use std::path::Path;

use serde_json::{Value, json};
use todo_tool::titles::AsWritten;
use todo_tool::{
  ENTRIES, ListArgs, Reader, SHOWN_CHARS, SHOWN_NOTE_CHARS, ShowArgs, answered, characters, cut,
  folded_line, is_final, item_line, note_line, states,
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

fn words(count: usize) -> String {
  "n".repeat(count)
}

fn note_chars(note: &Value) -> usize {
  characters(note, "text")
}

#[test]
fn a_long_record_is_answered_within_its_characters_and_whole_with_full() {
  let notes: Vec<Value> = (1..=40).map(|id| json!({ "id": id, "text": words(500) })).collect();
  let (kept, folded) = answered(&notes, SHOWN_NOTE_CHARS, note_chars, |_| false, false);
  let ids: Vec<i64> = kept.iter().filter_map(|one| one["id"].as_i64()).collect();

  assert_eq!(
    ids,
    (33..=40).collect::<Vec<i64>>(),
    "the newest of them whole, within the characters read"
  );
  assert_eq!(folded.len(), 32);

  let (every, folded) = answered(&notes, SHOWN_NOTE_CHARS, note_chars, |_| false, true);

  assert_eq!(every.len(), 40, "full answers every one");
  assert!(folded.is_empty());

  let gathered = vec![json!({ "id": 1, "text": "short" }), json!({ "id": 2, "text": words(9_000) })];
  let (kept, folded) = answered(&gathered, 100, note_chars, |_| false, false);

  assert_eq!(
    kept.len(),
    1,
    "the newest is answered whatever its length, so a section is never left unanswered"
  );
  assert_eq!(kept[0]["id"], json!(2));
  assert_eq!(folded.len(), 1);

  let three: Vec<Value> = (1..=3).map(|id| json!({ "id": id, "text": words(30) })).collect();
  assert_eq!(
    answered(&three, SHOWN_NOTE_CHARS, note_chars, |_| false, false).1.len(),
    0,
    "a short record folds nothing"
  );
}

#[test]
fn a_final_report_and_an_open_question_are_never_folded_away() {
  let reports: Vec<Value> = (1..=9)
    .map(|id| json!({ "id": id, "kind": if id == 3 { "final" } else { "held" }, "body": words(400) }))
    .collect();
  let (kept, folded) = answered(&reports, 800, |report| characters(report, "body"), is_final, false);
  let ids: Vec<i64> = kept.iter().filter_map(|one| one["id"].as_i64()).collect();

  assert_eq!(ids, [3, 8, 9], "the job's ending stands among the newest two the budget reaches");
  assert_eq!(
    folded_line("reports", &folded).as_deref(),
    Some("(6 older reports folded: 1-2, 4-7)"),
    "the line names which were left out"
  );
  assert!(is_final(&reports[2]) && !is_final(&reports[3]));

  let questions: Vec<Value> = (1..=12)
    .map(|id| json!({ "id": id, "state": if id == 2 { "open" } else { "answered" }, "text": words(300) }))
    .collect();
  let waiting = |question: &Value| question["state"] == "open";
  let (kept, _folded) = answered(&questions, 600, |question| characters(question, "text"), waiting, false);

  assert_eq!(kept.len(), 3, "the two newest, and the question still waiting on its answer");
  assert_eq!(kept[0]["id"], json!(2));
}

#[test]
fn the_fold_line_names_the_entries_that_were_left_out() {
  let left: Vec<Value> = [1_i64, 2, 3, 7, 12].iter().map(|id| json!({ "id": id })).collect();
  let held: Vec<&Value> = left.iter().collect();

  assert_eq!(folded_line("notes", &held).as_deref(), Some("(5 older notes folded: 1-3, 7, 12)"));
  assert_eq!(folded_line("notes", &[]), None);

  let unnumbered: Vec<Value> = vec![json!({ "text": "one" }), json!({ "text": "two" })];
  let held: Vec<&Value> = unnumbered.iter().collect();

  assert_eq!(folded_line("reports", &held).as_deref(), Some("(2 older reports folded)"));
}

#[test]
fn a_folded_reading_answers_what_it_keeps_whole_and_a_full_one_cuts_as_it_always_did() {
  let long = words(SHOWN_CHARS + 25);
  let note = json!({ "id": 7, "actorName": "tester", "text": long });

  assert!(note_line(&note, true).ends_with('n'), "whole: nothing is left out");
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
