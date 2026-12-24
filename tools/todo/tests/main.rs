//! The queue tool's manifest and its two readings' shapes.

mod operate;
mod room;
mod titles;

use std::path::Path;

use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use chrono::FixedOffset;
use serde_json::{Value, json};
use todo_tool::changing::approve;
use todo_tool::reading::{
  Asked, Cuttable, Entry, Reading, SHOWN_CHARS, SHOWN_NOTE_CHARS, answered, characters, cut, folded_line,
  is_final, note_line, reading_lines, reading_text, show, stamp, texts_lines,
};
use todo_tool::titles::AsWritten;
use todo_tool::{ENTRIES, ListArgs, Reader, ShowArgs, item_line, list, states};
use tool_call::acting::RunAccount;
use tool_call::{Handed, Service, Session};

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

/// The item's own three texts, in their order and whole: the conversation piece by piece with who said each and
/// when, then the background, then the goal (docs/tools.md, 「The todo tool」).
#[test]
fn an_item_s_own_words_are_answered_first_and_in_their_order() {
  let item = json!({
    "conversation": [
      { "messageId": 41, "speakerName": "qa-admin", "at": 1000, "text": "the ask, said\nover two lines" },
      { "messageId": null, "speakerName": "lead", "at": 2000, "text": "one more condition" }
    ],
    "background": "what stands around it",
    "goal": "what it is to reach",
    "brief": ""
  });

  assert_eq!(
    texts_lines(&item),
    [
      "",
      "Conversation",
      "- #41 qa-admin 1000: the ask, said over two lines",
      "- lead 2000: one more condition",
      "",
      "Background",
      "what stands around it",
      "",
      "Goal",
      "what it is to reach",
    ]
  );
}

/// An item raised before the three were fields answers its brief in their place, and an item with no words of its
/// own answers none.
#[test]
fn an_item_raised_before_the_three_answers_its_brief_alone() {
  assert_eq!(texts_lines(&json!({ "brief": "one long text" })), ["", "Brief", "one long text"]);
  assert!(
    texts_lines(&json!({ "conversation": [], "background": null, "goal": null, "brief": "" })).is_empty(),
    "nothing is invented"
  );
}

/// The filing schema asks for the goal beside the title and keeps a field for the background.
#[test]
fn the_filing_schema_asks_for_a_goal_and_keeps_a_background() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
  let schema: Value =
    serde_json::from_str(&std::fs::read_to_string(dir.join("todo_add.json")).unwrap()).expect("the schema");

  assert_eq!(schema["required"], json!(["title", "goal"]));
  let named: Vec<&str> = schema["properties"]
    .as_object()
    .expect("properties")
    .keys()
    .map(String::as_str)
    .collect();

  assert!(named.contains(&"background"), "the grounds have a field of their own: {named:?}");
}

#[test]
fn the_wait_schema_asks_for_a_reason() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
  let schema: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("todo_wait.json")).unwrap())
    .expect("the schema");

  assert_eq!(schema["required"], json!(["item", "why"]), "a wait names no argument but its reason");
  assert_eq!(schema["properties"]["why"]["type"], json!("string"), "the reason is a line of words");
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

  let entry = Entry {
    item: 5,
    list: Cuttable::Note,
    id: 7,
  };
  let tail = r#"(25 more characters not shown; read on with {"item": "5", "note": 7, "from": 4000})"#;

  assert!(note_line(&note, 5, true).ends_with('n'), "whole: nothing is left out");
  assert!(note_line(&note, 5, false).ends_with(tail));
  assert!(cut(&long, 0, entry).ends_with(tail));
  assert_eq!(cut("short", 0, entry), "short");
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

/// One item with its facts, a conversation of two, its background and goal, a hold, and each gathered list with a
/// kept entry and one folded away.
fn shown_item() -> Value {
  json!({
    "id": 7,
    "state": "open",
    "title": "Repair the queue",
    "queueName": "todo",
    "requesterName": "owner",
    "assigneeName": "bmo-job",
    "scope": "42",
    "conversation": [
      { "messageId": 41, "speakerName": "qa-admin", "at": 1000, "text": "the ask, said\nover two lines" },
      { "speakerName": "lead", "at": 2000, "text": "one more condition" }
    ],
    "background": "what stands around it",
    "goal": "what it is to reach",
    "hold": { "reason": "waiting on the move", "waitsFor": [ { "item": 5, "until": "done", "outcome": "waiting" } ] }
  })
}

fn a_reading() -> Reading {
  Reading {
    item: shown_item(),
    id: 7,
    title: "Repair the queue".to_owned(),
    state: "open".to_owned(),
    notes: vec![
      json!({ "id": 10, "actorName": "tester", "text": "first note" }),
      json!({ "id": 11, "actorName": "lead", "text": "second note" }),
    ],
    folded_notes: vec![json!({ "id": 9 })],
    questions: vec![
      Asked {
        value: json!({ "id": 20, "state": "answered", "text": "which road?" }),
        answer: Some("the left one".to_owned()),
      },
      Asked {
        value: json!({ "id": 21, "state": "open", "text": "is it ready?" }),
        answer: None,
      },
    ],
    folded_questions: vec![json!({ "id": 19 })],
    reports: vec![
      json!({ "id": 30, "actorName": "job-1", "kind": "held", "body": "a held report" }),
      json!({ "id": 31, "actorName": "job-1", "kind": "final", "body": "the final report" }),
    ],
    folded_reports: vec![json!({ "id": 29 })],
  }
}

// A conversation instant read in no offset, so the reading's dates are the same wherever the test runs.
fn utc(at_ms: i64) -> String {
  stamp(at_ms, FixedOffset::east_opt(0).unwrap())
}

#[test]
fn the_show_schema_offers_json_and_neither_show_entry_declares_an_output() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
  let schema: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("todo_show.json")).unwrap())
    .expect("the schema");

  assert_eq!(schema["properties"]["json"]["type"], "boolean", "the entry offers the JSON shape");
  assert_eq!(schema["required"], json!(["item"]), "and asks only for the item");

  for entry in manifest()["entry"].as_array().unwrap() {
    if entry["name"].as_str() == Some("todo_show") {
      assert!(
        entry.get("output").is_none(),
        "a reading that answers as text declares no output schema"
      );
    }
  }
}

#[test]
fn only_a_call_that_asks_for_json_gets_the_object() {
  let plain: ShowArgs = serde_json::from_value(json!({ "item": "7" })).expect("the item alone reads");
  let object: ShowArgs =
    serde_json::from_value(json!({ "item": "7", "json": true })).expect("the item as JSON reads");

  assert!(!plain.json, "the default reads as a person reads it");
  assert!(object.json);
}

/// The JSON shape is the lines the reading has always answered, to the letter.
#[test]
fn the_json_reading_is_the_lines_it_has_always_been() {
  assert_eq!(
    reading_lines(&a_reading()),
    [
      "#7 Repair the queue [open]",
      "queueName: todo · requesterName: owner · assigneeName: bmo-job · scope: 42",
      "held: waiting on the move",
      "waits for: #5 done (waiting)",
      "",
      "Conversation",
      "- #41 qa-admin 1000: the ask, said over two lines",
      "- lead 2000: one more condition",
      "",
      "Background",
      "what stands around it",
      "",
      "Goal",
      "what it is to reach",
      "",
      "Notes",
      "(1 older notes folded: 9)",
      "- tester (note 10): first note",
      "- lead (note 11): second note",
      "",
      "Questions",
      "(1 older questions folded: 19)",
      "- #20 [answered] which road? → the left one",
      "- #21 [open] is it ready?",
      "",
      "Reports",
      "(1 older reports folded: 29)",
      "- job-1 (held): a held report",
      "- job-1 (final): the final report",
      "",
      "(3 entries of this item folded away; every final report and every question still waiting on its answer stands, and \"full\": true answers every one)",
    ]
  );
}

/// The reading as a person reads it carries every entry the JSON one does, the facts under names they read and the
/// conversation times as dates.
#[test]
fn the_readable_reading_carries_every_entry_the_json_one_does() {
  let reading = a_reading();
  let text = reading_text(&reading, &utc);
  let lines = reading_lines(&reading).join("\n");

  for needed in [
    "#7 Repair the queue [open]",
    "Queue: todo",
    "Requester: owner",
    "Assignee: bmo-job",
    "Room: 42",
    "held: waiting on the move",
    "waits for: #5 done (waiting)",
    "Conversation",
    "qa-admin",
    "the ask, said",
    "over two lines",
    "one more condition",
    "Background",
    "what stands around it",
    "Goal",
    "what it is to reach",
    "Note 10 · tester",
    "first note",
    "Note 11 · lead",
    "second note",
    "(1 older notes folded: 9)",
    "Question #20 [answered]",
    "which road?",
    "→ the left one",
    "Question #21 [open]",
    "is it ready?",
    "(1 older questions folded: 19)",
    "Report 30 · job-1 · held",
    "a held report",
    "Report 31 · job-1 · final",
    "the final report",
    "(1 older reports folded: 29)",
    "(3 entries of this item folded away",
    "\"full\": true answers every one",
    "\"json\": true answers as JSON",
  ] {
    assert!(text.contains(needed), "the reading as text leaves out {needed:?}:\n{text}");
  }

  assert!(
    !text.contains("queueName:"),
    "the facts read under names a person reads, not their field names"
  );
  assert!(!text.contains("1000:"), "a conversation time is no bare epoch");
  assert!(
    text.contains("1970-01-01 00:00:01+00:00"),
    "the conversation time names its date and offset"
  );

  for note in &reading.notes {
    let words = note["text"].as_str().unwrap();
    assert!(lines.contains(words) && text.contains(words), "note {words:?} stands in both shapes");
  }
  for report in &reading.reports {
    let body = report["body"].as_str().unwrap();
    assert!(lines.contains(body) && text.contains(body), "report {body:?} stands in both shapes");
  }
  for asked in &reading.questions {
    let words = asked.value["text"].as_str().unwrap();
    assert!(
      lines.contains(words) && text.contains(words),
      "question {words:?} stands in both shapes"
    );
  }
}

/// A kept text past the bound is cut the same way in both shapes, and says how much it left out.
#[test]
fn a_long_note_is_cut_the_same_in_both_shapes() {
  let mut reading = a_reading();
  reading.folded_notes.clear();
  reading.notes = vec![json!({ "id": 10, "actorName": "tester", "text": "n".repeat(SHOWN_CHARS + 25) })];
  let suffix = r#"(25 more characters not shown; read on with {"item": "7", "note": 10, "from": 4000})"#;

  assert!(reading_lines(&reading).iter().any(|line| line.ends_with(suffix)), "the JSON cuts it");
  assert!(reading_text(&reading, &utc).contains(suffix), "the text cuts it the same way");
}

// The job service answered by a stand-in: one item, and no notes, questions or reports.
async fn job(item: Value) -> Service {
  let app = Router::new()
    .route(
      "/items/{id}",
      get(move || {
        let item = item.clone();

        async move { Json(item) }
      }),
    )
    .route("/items/{id}/notes", get(|| async { Json(json!({ "items": [], "more": false })) }))
    .route("/items/{id}/reports", get(|| async { Json(json!({ "items": [], "more": false })) }))
    .route("/questions", get(|| async { Json(json!({ "items": [] })) }));
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  Service::new(url, "test-token")
}

fn handed(arguments: Value) -> Handed {
  Handed {
    protocol: tool_call::PROTOCOL,
    kind: "call".to_owned(),
    entry: "bmo/todo_show".to_owned(),
    arguments,
    session: Session {
      holder_name: "a-supervisor".to_owned(),
      ..Session::default()
    },
    callback: None,
  }
}

#[tokio::test]
async fn the_reading_answers_as_text_alone_and_as_the_object_only_when_asked() {
  let item =
    json!({ "id": 7, "state": "open", "title": "Repair the queue", "goal": "what it is to reach" });
  let service = job(item).await;

  let plain = serde_json::to_value(
    show(&service, &json!({ "item": "7" }), &handed(json!({ "item": "7" })), Reader::Chat).await,
  )
  .unwrap();
  assert!(plain.get("structuredContent").is_none(), "the default carries no object: {plain}");
  let said = plain["content"][0]["text"].as_str().unwrap();
  assert!(said.contains("#7 Repair the queue [open]"), "the item stands: {said}");
  assert!(said.contains("Goal"), "and so its own words: {said}");

  let asked = json!({ "item": "7", "json": true });
  let object =
    serde_json::to_value(show(&service, &asked, &handed(asked.clone()), Reader::Chat).await).unwrap();
  assert_eq!(
    object["structuredContent"]["lines"].as_array().unwrap()[0],
    "#7 Repair the queue [open]",
    "asked for, the reading answers as the object of lines"
  );
}

// Text of several bytes a character, every stretch of it different, so a wrong offset shows.
fn numbered(mark: char) -> String {
  (0..1500).map(|at| format!("{mark}{at}é\n")).collect()
}

// The job service answered by a stand-in holding one long note and one long report that is not final.
async fn long_job() -> Service {
  let item = json!({ "id": 7, "state": "open", "title": "Repair the queue" });
  let notes =
    json!({ "items": [{ "id": 10, "actorName": "tester", "text": numbered('→') }], "more": false });
  let reports = json!({
    "items": [{ "id": 30, "actorName": "job-1", "kind": "held", "body": numbered('·') }],
    "more": false
  });
  let app = Router::new()
    .route("/items/{id}", get(move || async move { Json(item) }))
    .route("/items/{id}/notes", get(move || async move { Json(notes) }))
    .route("/items/{id}/reports", get(move || async move { Json(reports) }))
    .route("/questions", get(|| async { Json(json!({ "items": [] })) }));
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  Service::new(url, "test-token")
}

// Whether the call was refused, and what it answered.
async fn shown(service: &Service, arguments: Value) -> (bool, String) {
  let answer =
    serde_json::to_value(show(service, &arguments, &handed(arguments.clone()), Reader::Chat).await)
      .unwrap();

  (
    answer["isError"] == json!(true),
    answer["content"][0]["text"].as_str().unwrap().to_owned(),
  )
}

// A cut stretch parted into its words and the arguments it says read on, none where it ends the entry.
fn parted(stretch: &str) -> (&str, Option<Value>) {
  match stretch.rsplit_once(" … (") {
    Some((words, tail)) => {
      let (_, arguments) = tail.split_once("read on with ").unwrap();

      (words, Some(serde_json::from_str(arguments.strip_suffix(')').unwrap()).unwrap()))
    }
    None => (stretch, None),
  }
}

#[tokio::test]
async fn a_cut_note_or_report_is_read_to_its_end_by_the_arguments_it_names() {
  let service = long_job().await;

  for json in [false, true] {
    let (_, whole) = shown(&service, json!({ "item": "7", "full": true, "json": json })).await;

    // What follows each entry's head line in the full reading, up to the end of its section.
    for (head, end, mark) in [
      (if json { "- tester (note 10): " } else { "- Note 10 · tester\n" }, "\n\nReports", '→'),
      (if json { "- job-1 (held): " } else { "- Report 30 · job-1 · held\n" }, "", '·'),
    ] {
      let (_, after) = whole.split_once(head).unwrap();
      let first = if end.is_empty() { after } else { after.split_once(end).unwrap().0 };
      let (words, mut next) = parted(first);
      let mut joined = words.to_owned();
      let mut calls = 0;

      while let Some(mut arguments) = next {
        arguments["json"] = json!(json);

        let (refused, said) = shown(&service, arguments).await;
        assert!(!refused, "{said}");

        let stretch = said.splitn(3, '\n').nth(2).unwrap();
        let (words, further) = parted(stretch);
        joined.push_str(words);
        next = further;
        calls += 1;
      }

      assert!(calls >= 2, "the entry is over two stretches long");
      assert_eq!(joined, numbered(mark));
    }
  }
}

#[tokio::test]
async fn a_call_that_reads_no_entry_on_is_refused_saying_what_to_pass() {
  let service = long_job().await;
  let length = numbered('→').chars().count();

  for (arguments, named) in [
    (json!({ "item": "7", "note": 10, "report": 30 }), "not both".to_owned()),
    (json!({ "item": "7", "from": 0 }), "pass `note` or `report`".to_owned()),
    (json!({ "item": "7", "note": 30 }), "has no note 30".to_owned()),
    (json!({ "item": "7", "report": 10 }), "has no report 10".to_owned()),
    (json!({ "item": "7", "note": 10, "from": length }), format!("below {length}")),
  ] {
    let (refused, said) = shown(&service, arguments).await;

    assert!(refused && said.contains(&named), "{named}: {said}");
  }

  let schema: Value = serde_json::from_str(include_str!("../todo_show.json")).expect("the schema");
  for argument in ["note", "report", "from"] {
    assert!(schema["properties"][argument].is_object(), "the schema declares {argument}");
  }
}

// The job service answered by a stand-in whose one list fails with a 500: the item's `notes`, `reports`,
// `questions`, or the `replies` of one answered question.
async fn job_failing(list: &'static str) -> Service {
  let page = || async { Json(json!({ "items": [], "more": false })) };
  let broken = || async { (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "down") };
  let item =
    json!({ "id": 7, "state": "open", "title": "Repair the queue", "goal": "what it is to reach" });
  let answered = json!({ "items": [{ "id": 5, "state": "answered", "text": "which one?" }] });
  let mut app = Router::new().route(
    "/items/{id}",
    get(move || {
      let item = item.clone();

      async move { Json(item) }
    }),
  );

  app = match list {
    "notes" => app.route("/items/{id}/notes", get(broken)),
    _ => app.route("/items/{id}/notes", get(page)),
  };
  app = match list {
    "reports" => app.route("/items/{id}/reports", get(broken)),
    _ => app.route("/items/{id}/reports", get(page)),
  };
  app = match list {
    "questions" => app.route("/questions", get(broken)),
    "replies" => app.route(
      "/questions",
      get(move || {
        let answered = answered.clone();

        async move { Json(answered) }
      }),
    ),
    _ => app.route("/questions", get(|| async { Json(json!({ "items": [] })) })),
  };
  app = match list {
    "replies" => app.route("/questions/{id}/replies", get(broken)),
    _ => app,
  };
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  Service::new(url, "test-token")
}

// The job service answered by a stand-in that hands out one draft and refuses every other read and write.
async fn refusing_job() -> Service {
  async fn refused() -> (StatusCode, Json<Value>) {
    (
      StatusCode::FORBIDDEN,
      Json(json!({ "code": "forbidden", "error": "The unit does not hold that." })),
    )
  }

  let draft =
    json!({ "id": 7, "state": "draft", "title": "Repair the queue", "goal": "what it is to reach" });
  let read = draft.clone();
  let app = Router::new()
    .route(
      "/items/{id}",
      get(move || async move { Json(read) }).patch(move || async move { Json(draft) }),
    )
    .route("/items/{id}/notes", get(refused).post(refused))
    .route("/items/{id}/reports", get(refused))
    .route("/questions", get(refused));
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  Service::new(url, "test-token")
}

#[tokio::test]
async fn a_list_the_service_does_not_answer_refuses_the_reading_naming_it() {
  for (list, named) in [
    ("notes", "/items/7/notes"),
    ("reports", "/items/7/reports"),
    ("questions", "questions could not be read"),
    ("replies", "replies of question #5 could not be read"),
  ] {
    let service = job_failing(list).await;
    let arguments = json!({ "item": "7" });
    let answer =
      serde_json::to_value(show(&service, &arguments, &handed(arguments.clone()), Reader::Chat).await)
        .unwrap();
    let said = answer["content"][0]["text"].as_str().unwrap();

    assert_eq!(answer["isError"], json!(true), "{list}: {answer}");
    assert!(said.contains(named), "{list}: {said}");
  }
}

/// An approval stands where its note is refused, and the answer says the note was not added and why; a run whose
/// account the receiver did not name is said beside it.
#[tokio::test]
async fn a_refused_note_and_an_unnamed_account_are_said_beside_the_approval() {
  let service = refusing_job().await;
  let run = RunAccount {
    account: Some(1),
    unread: Some(tool_call::Refused::unanswered("the receiver did not answer")),
  };

  let answer = approve(&service, run, &json!({ "item": "7", "note": "as agreed" })).await;
  let answered = serde_json::to_value(answer).unwrap();

  assert_eq!(answered["structuredContent"]["state"], "draft", "{answered}");
  assert!(
    answered["structuredContent"]["noteNotAdded"]
      .as_str()
      .is_some_and(|why| why.contains("does not hold")),
    "{answered}"
  );
  assert_eq!(
    answered["structuredContent"]["accountNotRead"], "the receiver did not answer",
    "{answered}"
  );
}

#[tokio::test]
async fn todo_set_sends_heldbyowner_in_the_patch_body() {
  let seen = std::sync::Arc::new(std::sync::Mutex::new(None::<Value>));
  let kept = seen.clone();
  let item =
    json!({ "id": 7, "state": "held", "title": "Repair the queue", "goal": "what it is to reach" });
  let read = item.clone();
  let app = Router::new().route(
    "/items/{id}",
    get(move || async move { Json(read) }).patch(move |Json(body): Json<Value>| async move {
      *kept.lock().unwrap() = Some(body);
      Json(item)
    }),
  );
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  let service = Service::new(url, "test-token");
  let arguments =
    json!({ "item": "7", "state": "held", "reason": "waiting on the owner", "heldByOwner": true });
  let answer = todo_tool::changing::set(&service, &handed(arguments)).await;
  let answered = serde_json::to_value(answer).unwrap();
  let body = seen.lock().unwrap().clone();

  assert_ne!(answered["isError"], json!(true), "{answered}");
  let body = body.expect("the service was asked to change the item");
  assert_eq!(body["heldByOwner"], json!(true), "{body}");
  assert_eq!(body["state"], "held", "{body}");
}

#[tokio::test]
async fn a_list_is_narrowed_by_a_room_only_where_the_call_names_one() {
  let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
  let heard = asked.clone();
  let app = Router::new().route(
    "/items",
    get(move |uri: axum::http::Uri| {
      heard.lock().unwrap().push(uri.query().unwrap_or_default().to_owned());
      async { Json(json!({ "items": [] })) }
    }),
  );
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let service = Service::new(format!("http://{}", listener.local_addr().unwrap()), "test-token");

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

  let place = tempfile::tempdir().unwrap();
  std::fs::write(place.path().join("run.json"), r#"{ "env": { "BMO_RUN_CHAT": "56" } }"#).unwrap();

  for arguments in [json!({}), json!({ "chat": 7 })] {
    let mut call = handed(arguments.clone());
    call.session.labels.place = Some(place.path().to_owned());

    let answer = list(&service, &arguments, &call, Reader::Chat).await;

    assert!(!answer.is_error);
  }

  let asked = asked.lock().unwrap();

  assert!(!asked[0].contains("scope="), "{}", asked[0]);
  assert!(asked[1].contains("scope=7"), "{}", asked[1]);
}
