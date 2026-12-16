//! The launch tool's manifest and how it reads a search's question.

use std::path::Path;

use launch_tool::{ENTRIES, ReassignArgs, SearchArgs, ask_of, options_of, question_of};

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
fn a_search_asks_the_research_with_the_question_alone() {
  let args = SearchArgs {
    shape: Some("a table".to_owned()),
    ..Default::default()
  };
  let ask = ask_of(&args, "Which GPUs support FP8 inference?".to_owned(), 5, Some("tester".to_owned()));

  assert_eq!(
    ask,
    serde_json::json!({
      "query": "Which GPUs support FP8 inference?",
      "language": "en",
      "roomId": 5,
      "asker": "tester",
      "options": "shape: a table",
    })
  );
  assert!(ask.get("key").is_none(), "a search sends no research key");
}

#[test]
fn a_searches_language_is_the_one_it_names_or_the_questions_script() {
  let korean = "이 노트북의 발열이 심한 이유는 무엇인가?";
  let english = "Which GPUs support FP8 inference?";
  let default = SearchArgs::default();

  assert_eq!(ask_of(&default, korean.to_owned(), 5, None)["language"], "ko");
  assert_eq!(ask_of(&default, english.to_owned(), 5, None)["language"], "en");

  let named = SearchArgs {
    language: Some("ko".to_owned()),
    ..Default::default()
  };

  assert_eq!(ask_of(&named, english.to_owned(), 5, None)["language"], "ko");
}

#[test]
fn the_search_schema_names_no_depth() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
  let text = std::fs::read_to_string(dir.join("search.json")).unwrap();
  let schema: serde_json::Value = serde_json::from_str(&text).unwrap();

  assert!(schema["properties"].get("depth").is_none(), "the search schema declares no depth");
}

#[test]
fn the_search_schema_lets_a_language_be_named_and_keeps_it_optional() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
  let text = std::fs::read_to_string(dir.join("search.json")).unwrap();
  let schema: serde_json::Value = serde_json::from_str(&text).unwrap();

  assert_eq!(schema["properties"]["language"]["enum"], serde_json::json!(["ko", "en", null]));
  assert!(schema["properties"].get("depth").is_none(), "the search schema declares no depth");

  let required = schema["required"].as_array();

  assert!(
    required.is_none_or(|required| !required.iter().any(|key| key == "language")),
    "language is optional"
  );
}

#[test]
fn a_search_question_is_its_words_or_the_page_it_brings_in() {
  let question = |query: Option<&str>, import: Option<&str>| {
    question_of(&SearchArgs {
      query: query.map(str::to_owned),
      import: import.map(str::to_owned),
      ..Default::default()
    })
  };

  assert_eq!(question(Some("what is this"), None).unwrap(), "what is this");
  assert_eq!(
    question(None, Some("https://example.test/page")).unwrap(),
    "Bring the page at https://example.test/page in whole."
  );
  assert!(question(None, None).is_err());
}

#[test]
fn a_searches_options_carry_what_it_names() {
  let args = SearchArgs {
    shape: Some("a table".to_owned()),
    period: Some("the last year".to_owned()),
    ..Default::default()
  };

  assert_eq!(options_of(&args).as_deref(), Some("shape: a table; period: the last year"));
  assert_eq!(options_of(&SearchArgs::default()), None);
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
