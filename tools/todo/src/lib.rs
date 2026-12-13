//! The queue's entries for the tool host, in the worker namespace and in the chat agent's `bmo`: the two
//! readings, the filing of a row, the words added to one and its approval. Each answers out of the job
//! service's own routes, with the caller token the deployment keeps for the chat agent, made for the person the
//! session acts for; a filing and an approval are the platform's (bmo-job's `docs/api.md`, 「Access」). The
//! worker's readings show each title in the worker's language (`titles`).

pub mod operate;
pub mod titles;

use chrono::{FixedOffset, Local, TimeZone};
use serde::Deserialize;
use serde_json::{Value, json};

use tool_call::acting::{RunAccount, run_account};
use tool_call::labels;
use tool_call::{
  Answer, Handed, Refused, Service, entry_name, gate_service, job_service, queue_name, read_handed,
  turn_agent, turn_room, write_answer,
};

use crate::titles::{AsWritten, Kept, Titles};

/// The entries this executable answers, as its manifest declares them.
pub const ENTRIES: [&str; 18] = [
  "todo_list",
  "todo_show",
  "bmo_todo_list",
  "bmo_todo_show",
  "todo_add",
  "todo_append",
  "todo_approve",
  "todo_wait",
  "todo_set",
  "queue_list",
  "queue_show",
  "queue_set",
  "queue_hold_add",
  "queue_hold_remove",
  "lease_list",
  "lease_show",
  "lease_remove",
  "todo_note_remove",
];

/// The label an item carries why its orderer lets it wait (docs/tools.md, `todo_wait`), which agency's queue
/// standing reads beside its own reasons.
pub const WAITING_WHY: &str = "waiting-why";

/// The most rows one reading asks for.
const MOST: &str = "200";

/// One reading's arguments.
#[derive(Debug, Default, Deserialize)]
pub struct ListArgs {
  #[serde(default)]
  pub all: Option<bool>,
  #[serde(default)]
  pub pending: Option<bool>,
  #[serde(default)]
  pub held: Option<bool>,
  #[serde(default)]
  pub merged: Option<bool>,
  #[serde(default)]
  pub chat: Option<i64>,
}

/// One item asked for.
#[derive(Debug, Deserialize)]
pub struct ShowArgs {
  pub item: String,
  /// Every note, question and report of the item answered, as today: with none, the reading folds the oldest of
  /// them away and says how many it folded.
  #[serde(default)]
  pub full: bool,
  /// The reading answered as the JSON object of lines it has always been; with none it answers as a person reads it.
  #[serde(default)]
  pub json: bool,
}

/// A row filed out of the conversation.
#[derive(Debug, Deserialize)]
pub struct AddArgs {
  pub title: String,
  /// What the row is to reach: its own goal, the one text every item must carry.
  pub goal: String,
  /// What stands around the work, where the goal does not carry it all.
  #[serde(default)]
  pub background: Option<String>,
  #[serde(default)]
  pub chat: Option<i64>,
  #[serde(default)]
  pub requester: Option<String>,
  #[serde(default)]
  pub model: Option<String>,
}

/// Words added to a row.
#[derive(Debug, Deserialize)]
pub struct AppendArgs {
  pub item: String,
  pub text: String,
  #[serde(default)]
  pub by: Option<String>,
}

/// Why an item is let wait. A wait carries its reason, so `why` is required and may not be blank.
#[derive(Debug, Deserialize)]
pub struct WaitArgs {
  pub item: String,
  pub why: String,
}

/// Labels set and taken off on one item, several or every waiting one, and one item's state, place, words and
/// notices changed (docs/tools.md, `bmo/todo_set`).
#[derive(Debug, Deserialize)]
pub struct SetArgs {
  #[serde(default)]
  pub item: Option<String>,
  #[serde(default)]
  pub items: Option<Vec<i64>>,
  #[serde(default)]
  pub waiting: Option<String>,
  #[serde(default)]
  pub labels: Option<Value>,
  #[serde(flatten)]
  pub change: operate::ItemArgs,
}

/// An approval, or its taking back.
#[derive(Debug, Deserialize)]
pub struct ApproveArgs {
  pub item: String,
  #[serde(default)]
  pub note: Option<String>,
  #[serde(default)]
  pub unapprove: bool,
}

/// The states a row in the queue is read by, in the order its filters name them.
pub fn states(args: &ListArgs) -> Option<String> {
  if args.all == Some(true) {
    None
  } else if args.pending == Some(true) {
    Some("draft".to_owned())
  } else if args.held == Some(true) {
    Some("held".to_owned())
  } else if args.merged == Some(true) {
    Some("merged".to_owned())
  } else {
    // What is open: not finished, not set aside, not merged away.
    Some("draft,open,leased".to_owned())
  }
}

fn text(item: &Value, key: &str) -> Option<String> {
  item.get(key).and_then(Value::as_str).map(str::to_owned).filter(|text| !text.is_empty())
}

/// One item as one line, its title shown as `titles` shows it.
pub fn item_line(item: &Value, titles: &dyn Titles) -> String {
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let state = text(item, "state").unwrap_or_default();
  let title = titles.shown(&text(item, "title").unwrap_or_default());
  let mut line = format!("#{id} [{state}] {title}");

  if let Some(assignee) = text(item, "assigneeName") {
    line.push_str(&format!(" · {assignee}"));
  }

  if let Some(merged) = item.get("mergedInto").and_then(Value::as_i64) {
    line.push_str(&format!(" · merged into #{merged}"));
  }

  line
}

/// The item a reading names: its number where what was said is one, else the first unfinished row of that
/// title and, where none is, the first row of it.
pub async fn resolve(service: &Service, said: &str) -> Result<Value, String> {
  Ok(tool_call::item_named(service, said).await?)
}

/// The two readings, the filing, the words added and the approval.
pub async fn answer(handed: &Handed) -> Answer {
  let name = entry_name(&handed.entry);
  if !ENTRIES.contains(&name) {
    return Answer::refusal(format!("this executable holds no entry {}", handed.entry));
  }

  let service = match job_service(&handed.session) {
    Ok(service) => service,
    Err(why) => return Answer::refusal(why),
  };

  match name {
    "todo_list" | "bmo_todo_list" => {
      list(&service, &handed.arguments, handed, Reader::of(&handed.entry)).await
    }
    "todo_show" | "bmo_todo_show" => {
      show(&service, &handed.arguments, handed, Reader::of(&handed.entry)).await
    }
    "todo_add" => add(&service, run_account(&handed.session).await, &handed.arguments, handed).await,
    "todo_append" => append(&service, &handed.arguments, handed).await,
    "todo_wait" => wait(&service, &handed.arguments, handed).await,
    "todo_approve" => approve(&service, run_account(&handed.session).await, &handed.arguments).await,
    "todo_set" => set(&service, handed).await,
    other if operate::ENTRIES.contains(&other) => operate::answer(&service, other, handed).await,
    other => Answer::refusal(format!("this executable holds no entry {other}")),
  }
}

/// Whose reading an entry answers, which decides how its titles are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
  /// The worker's, in the worker's language.
  Worker,
  /// The chat agent's, as a person filed them.
  Chat,
}

/// The namespace the worker's readings stand under.
pub const WORKER_NAMESPACE: &str = "worker";

impl Reader {
  /// The reader of an entry by the namespace of its full name, `<namespace>/<name>`, as the host hands it: the
  /// worker's under the worker namespace, and the chat agent's under any other or none.
  pub fn of(entry: &str) -> Self {
    match entry.split_once('/') {
      Some((WORKER_NAMESPACE, _)) => Self::Worker,
      _ => Self::Chat,
    }
  }

  // How this reader is shown the titles of `items`.
  async fn titles(self, handed: &Handed, items: &[&Value]) -> Box<dyn Titles> {
    match self {
      Self::Chat => Box::new(AsWritten),
      Self::Worker => {
        let written: Vec<String> = items.iter().filter_map(|item| text(item, "title")).collect();
        let written: Vec<&str> = written.iter().map(String::as_str).collect();

        Box::new(Kept::read(gate_service(&handed.session).as_ref(), &written).await)
      }
    }
  }
}

async fn list(service: &Service, arguments: &Value, handed: &Handed, reader: Reader) -> Answer {
  let args: ListArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_list: {why}")),
  };
  let mut query: Vec<(&str, String)> = vec![("limit", MOST.to_owned())];

  if let Some(states) = states(&args) {
    query.push(("state", states));
  }

  let chat = args.chat.or_else(|| turn_room(&handed.session));
  if let Some(chat) = chat {
    query.push(("scope", chat.to_string()));
  }

  match tool_call::get(service, "/items", &query).await {
    Ok(page) => {
      let items: Vec<&Value> = page.get("items").and_then(Value::as_array).into_iter().flatten().collect();
      let titles = reader.titles(handed, &items).await;

      Answer::lines(items.iter().map(|item| item_line(item, titles.as_ref())).collect())
    }
    Err(why) => Answer::refusal(why),
  }
}

/// The item's facts, each with the name a person reads it under.
const FACTS: [(&str, &str); 4] = [
  ("queueName", "Queue"),
  ("requesterName", "Requester"),
  ("assigneeName", "Assignee"),
  ("scope", "Room"),
];

/// One question as the reading carries it: the row the service answered, and the answer it was settled by where a
/// reply settled it.
#[derive(Debug, Clone)]
pub struct Asked {
  pub value: Value,
  pub answer: Option<String>,
}

/// Everything one reading of an item holds: the item, its title shown and its state, and each of the three lists it
/// gathered split once into what the reading keeps and what it folds away. Both shapes are built from this, so they
/// carry the same entries, the same budget and the same folding.
#[derive(Debug, Clone)]
pub struct Reading {
  pub item: Value,
  pub id: i64,
  pub title: String,
  pub state: String,
  pub notes: Vec<Value>,
  pub folded_notes: Vec<Value>,
  pub questions: Vec<Asked>,
  pub folded_questions: Vec<Value>,
  pub reports: Vec<Value>,
  pub folded_reports: Vec<Value>,
  /// What the job service did not answer of the lists, a line for each with why, so no list it refused reads as
  /// an empty one.
  pub unread: Vec<String>,
}

impl Reading {
  /// How many entries of the item the reading folded away across the three lists.
  pub fn folded(&self) -> usize {
    self.folded_notes.len() + self.folded_questions.len() + self.folded_reports.len()
  }
}

/// The reading of one item, in either of its two shapes: as a person reads it by default, and as the JSON object of
/// lines it has always been when the call asks for `json`.
pub async fn show(service: &Service, arguments: &Value, handed: &Handed, reader: Reader) -> Answer {
  let args: ShowArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_show: {why}")),
  };
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let titles = reader.titles(handed, &[&item]).await;
  let title = titles.shown(&text(&item, "title").unwrap_or_default());
  let state = text(&item, "state").unwrap_or_default();
  let reading = read(service, &item, id, title, state, args.full).await;

  if args.json {
    Answer::lines(reading_lines(&reading))
  } else {
    Answer::text(reading_text(&reading, &stamp_local))
  }
}

/// The item, its own words and the three lists it gathered, read once and folded once. What the item gathered is
/// answered from the newest back, whole, until the list's characters are spent; what the budget does not reach is
/// folded away and named there. The item's own texts are answered whole, and what the reading folds never touches a
/// final report or a question still waiting on its answer.
async fn read(
  service: &Service,
  item: &Value,
  id: i64,
  title: String,
  state: String,
  full: bool,
) -> Reading {
  let mut unread = Vec::new();
  let (notes, failed) = every(service, &format!("/items/{id}/notes")).await;
  unread.extend(failed.map(|why| not_read("the notes", &why)));
  let (kept_notes, folded_notes) =
    answered(&notes, SHOWN_NOTE_CHARS, |note| characters(note, "text"), |_| false, full);

  let questions =
    match tool_call::get(service, "/questions", &[("itemId", id.to_string()), ("limit", MOST.to_owned())])
      .await
    {
      Ok(page) => page.get("items").and_then(Value::as_array).cloned().unwrap_or_default(),
      Err(why) => {
        unread.push(not_read("the questions", &why));
        Vec::new()
      }
    };
  // A question still waiting on its answer is answered whenever it was asked.
  let (kept_questions, folded_questions) = answered(
    &questions,
    SHOWN_QUESTION_CHARS,
    |question| characters(question, "text"),
    |question| matches!(text(question, "state").as_deref(), Some("open") | Some("paused")),
    full,
  );
  let mut asked = Vec::new();
  for question in kept_questions {
    let answer = match settling_answer(service, question).await {
      Ok(answer) => answer,
      Err(why) => {
        let number = question.get("id").and_then(Value::as_i64).unwrap_or(0);
        unread.push(not_read(&format!("the answer to question #{number}"), &why));
        None
      }
    };
    asked.push(Asked {
      value: question.clone(),
      answer,
    });
  }

  let (reports, failed) = every(service, &format!("/items/{id}/reports")).await;
  unread.extend(failed.map(|why| not_read("the reports", &why)));
  // The job's ending is what a reader of the item comes for: its final report is never folded away, and never cut.
  let (kept_reports, folded_reports) =
    answered(&reports, SHOWN_REPORT_CHARS, |report| characters(report, "body"), is_final, full);

  Reading {
    item: item.clone(),
    id,
    title,
    state,
    notes: owned(kept_notes),
    folded_notes: owned(folded_notes),
    questions: asked,
    folded_questions: owned(folded_questions),
    reports: owned(kept_reports),
    folded_reports: owned(folded_reports),
    unread,
  }
}

fn not_read(what: &str, why: &Refused) -> String {
  format!("(not read: {what}: {why})")
}

fn owned(members: Vec<&Value>) -> Vec<Value> {
  members.into_iter().cloned().collect()
}

fn refs(members: &[Value]) -> Vec<&Value> {
  members.iter().collect()
}

/// The reading as one line each, the object `reading.json` declares: the header, the facts under their field names,
/// the holds, the item's own texts, then each gathered list with its fold line.
pub fn reading_lines(reading: &Reading) -> Vec<String> {
  let mut lines = vec![format!("#{} {} [{}]", reading.id, reading.title, reading.state)];

  let mut facts = Vec::new();
  for (key, _) in FACTS {
    if let Some(value) = text(&reading.item, key) {
      facts.push(format!("{key}: {value}"));
    }
  }
  if !facts.is_empty() {
    lines.push(facts.join(" · "));
  }
  lines.extend(tool_call::item_changes::hold_lines(&reading.item));
  // The item's own words come first, whole, before anything it gathered.
  lines.extend(texts_lines(&reading.item));

  if !reading.notes.is_empty() {
    lines.push(String::new());
    lines.push("Notes".to_owned());
    lines.extend(folded_line("notes", &refs(&reading.folded_notes)));
    for note in &reading.notes {
      lines.push(note_line(note, !reading.folded_notes.is_empty()));
    }
  }

  if !reading.questions.is_empty() {
    lines.push(String::new());
    lines.push("Questions".to_owned());
    lines.extend(folded_line("questions", &refs(&reading.folded_questions)));
    for question in &reading.questions {
      lines.push(question_line(question));
    }
  }

  if !reading.reports.is_empty() {
    lines.push(String::new());
    lines.push("Reports".to_owned());
    lines.extend(folded_line("reports", &refs(&reading.folded_reports)));
    for report in &reading.reports {
      lines.push(report_line(report, !reading.folded_reports.is_empty() || is_final(report)));
    }
  }

  if !reading.unread.is_empty() {
    lines.push(String::new());
    lines.extend(reading.unread.iter().cloned());
  }

  let folded = reading.folded();
  if folded > 0 {
    lines.push(String::new());
    lines.push(format!(
      "({folded} entries of this item folded away; every final report and every question still waiting on its answer stands, and \"full\": true answers every one)"
    ));
  }

  lines
}

/// The reading as a person reads it: the facts under names they read, the conversation and each gathered entry under
/// a head line with its words whole below them, the sections apart, and the fold said in full with both ways back.
pub fn reading_text(reading: &Reading, format_at: &dyn Fn(i64) -> String) -> String {
  let mut lines = vec![format!("#{} {} [{}]", reading.id, reading.title, reading.state)];

  let mut facts = Vec::new();
  for (key, label) in FACTS {
    if let Some(value) = text(&reading.item, key) {
      facts.push(format!("{label}: {value}"));
    }
  }
  if !facts.is_empty() {
    lines.push(facts.join(" · "));
  }
  lines.extend(tool_call::item_changes::hold_lines(&reading.item));

  let conversation =
    reading.item.get("conversation").and_then(Value::as_array).cloned().unwrap_or_default();
  if !conversation.is_empty() {
    lines.push(String::new());
    lines.push("Conversation".to_owned());

    for entry in &conversation {
      let message = entry
        .get("messageId")
        .and_then(Value::as_i64)
        .map(|id| format!("#{id} "))
        .unwrap_or_default();
      let at = entry.get("at").and_then(Value::as_i64).unwrap_or_default();
      lines.push(format!(
        "- {message}{} {}",
        text(entry, "speakerName").unwrap_or_default(),
        format_at(at)
      ));
      lines.push(text(entry, "text").unwrap_or_default());
    }
  }

  for (heading, key) in [("Background", "background"), ("Goal", "goal"), ("Brief", "brief")] {
    if let Some(words) = text(&reading.item, key) {
      lines.push(String::new());
      lines.push(heading.to_owned());
      lines.push(words);
    }
  }

  if !reading.notes.is_empty() {
    lines.push(String::new());
    lines.push("Notes".to_owned());
    lines.extend(folded_line("notes", &refs(&reading.folded_notes)));
    let whole = !reading.folded_notes.is_empty();

    for note in &reading.notes {
      lines.push(format!(
        "- Note {} · {}",
        note.get("id").and_then(Value::as_i64).unwrap_or(0),
        text(note, "actorName").unwrap_or_default()
      ));
      lines.push(body(note, "text", whole));
    }
  }

  if !reading.questions.is_empty() {
    lines.push(String::new());
    lines.push("Questions".to_owned());
    lines.extend(folded_line("questions", &refs(&reading.folded_questions)));

    for question in &reading.questions {
      lines.push(format!(
        "- Question #{} [{}]",
        question.value.get("id").and_then(Value::as_i64).unwrap_or(0),
        text(&question.value, "state").unwrap_or_default()
      ));
      lines.push(text(&question.value, "text").unwrap_or_default());

      if let Some(answer) = &question.answer {
        lines.push(format!("→ {answer}"));
      }
    }
  }

  if !reading.reports.is_empty() {
    lines.push(String::new());
    lines.push("Reports".to_owned());
    lines.extend(folded_line("reports", &refs(&reading.folded_reports)));
    let folded = !reading.folded_reports.is_empty();

    for report in &reading.reports {
      lines.push(format!(
        "- Report {} · {} · {}",
        report.get("id").and_then(Value::as_i64).unwrap_or(0),
        text(report, "actorName").unwrap_or_default(),
        text(report, "kind").unwrap_or_default()
      ));
      lines.push(body(report, "body", folded || is_final(report)));
    }
  }

  if !reading.unread.is_empty() {
    lines.push(String::new());
    lines.extend(reading.unread.iter().cloned());
  }

  let folded = reading.folded();
  if folded > 0 {
    lines.push(String::new());
    lines.push(format!(
      "({folded} entries of this item folded away; every final report and every question still waiting on its answer stands, \"full\": true answers every one, and \"json\": true answers as JSON)"
    ));
  }

  lines.join("\n")
}

// One entry's words under a key, whole where the reading folds anything and cut as `cut` cuts them where it answers
// everything: the same words both shapes answer.
fn body(entry: &Value, key: &str, whole: bool) -> String {
  let words = text(entry, key).unwrap_or_default();

  if whole { words } else { cut(&words) }
}

// One report as a reading shows it: its writer, its kind and its words.
fn report_line(report: &Value, whole: bool) -> String {
  format!(
    "- {} ({}): {}",
    text(report, "actorName").unwrap_or_default(),
    text(report, "kind").unwrap_or_default(),
    body(report, "body", whole)
  )
}

// One question of an item as a line: its number, its state, its words and, where a reply settled it, that answer.
fn question_line(question: &Asked) -> String {
  let id = question.value.get("id").and_then(Value::as_i64).unwrap_or(0);
  let mut line = format!(
    "- #{id} [{}] {}",
    text(&question.value, "state").unwrap_or_default(),
    text(&question.value, "text").unwrap_or_default()
  );

  if let Some(answer) = &question.answer {
    line.push_str(&format!(" → {answer}"));
  }

  line
}

// The answer a question was settled by: the choice or words of the reply that settles it, where the question is
// answered and such a reply stands; none otherwise.
async fn settling_answer(service: &Service, question: &Value) -> Result<Option<String>, Refused> {
  if text(question, "state").as_deref() != Some("answered") {
    return Ok(None);
  }
  let Some(id) = question.get("id").and_then(Value::as_i64) else {
    return Ok(None);
  };
  let page =
    tool_call::get(service, &format!("/questions/{id}/replies"), &[("limit", MOST.to_owned())]).await?;
  let settling = page
    .get("items")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .find(|reply| reply.get("settles") == Some(&Value::Bool(true)));

  Ok(settling.map(|reply| text(reply, "choice").or_else(|| text(reply, "text")).unwrap_or_default()))
}

/// One instant as a person reads it: the date and the time of day, with the offset from UTC named.
pub fn stamp(at_ms: i64, offset: FixedOffset) -> String {
  offset
    .timestamp_millis_opt(at_ms)
    .single()
    .map(|at| at.format("%Y-%m-%d %H:%M:%S%:z").to_string())
    .unwrap_or_else(|| at_ms.to_string())
}

// One instant in the machine's own time zone, the offset named.
fn stamp_local(at_ms: i64) -> String {
  Local
    .timestamp_millis_opt(at_ms)
    .single()
    .map(|at| at.format("%Y-%m-%d %H:%M:%S%:z").to_string())
    .unwrap_or_else(|| at_ms.to_string())
}

/// One note as a reading shows it: its writer, its number, the one `bmo/todo_note_remove` names it by, and its
/// words, whole where the reading folds anything and cut as `cut` cuts them where it answers everything.
/// The item's own words, in their order and whole: the conversation it was asked in, piece by piece with who said
/// each and when, then what stands around the work, then what the work is to reach. An item raised before these
/// were fields answers its brief, which is the one text it has; what its rewrites took out of it answers nowhere,
/// for an item says what it says now (docs/tools.md, 「The todo tool」).
pub fn texts_lines(item: &Value) -> Vec<String> {
  let mut lines = Vec::new();
  let conversation = item.get("conversation").and_then(Value::as_array).cloned().unwrap_or_default();

  if !conversation.is_empty() {
    lines.push(String::new());
    lines.push("Conversation".to_owned());

    for entry in &conversation {
      let said = entry.get("at").and_then(Value::as_i64).unwrap_or_default();
      let message = entry
        .get("messageId")
        .and_then(Value::as_i64)
        .map(|id| format!("#{id} "))
        .unwrap_or_default();
      lines.push(format!(
        "- {message}{} {said}: {}",
        text(entry, "speakerName").unwrap_or_default(),
        text(entry, "text").unwrap_or_default().replace('\n', " ")
      ));
    }
  }

  for (heading, key) in [("Background", "background"), ("Goal", "goal"), ("Brief", "brief")] {
    if let Some(words) = text(item, key) {
      lines.push(String::new());
      lines.push(heading.to_owned());
      lines.push(words);
    }
  }

  lines
}

pub fn note_line(note: &Value, whole: bool) -> String {
  let words = text(note, "text").unwrap_or_default();

  format!(
    "- {} (note {}): {}",
    text(note, "actorName").unwrap_or_default(),
    note.get("id").and_then(Value::as_i64).unwrap_or(0),
    if whole { words } else { cut(&words) }
  )
}

/// The report kind a job's own ending is kept as (docs/cli.md, 「The item's verbs」).
const FINAL_REPORT: &str = "final";

/// Whether a report is the job's ending, which a reading never folds away nor cuts.
pub fn is_final(report: &Value) -> bool {
  text(report, "kind").is_some_and(|kind| kind == FINAL_REPORT)
}

/// How many characters of an item's notes one reading answers (docs/tools.md, 「The todo tool」): the newest of
/// them whole, back to the oldest the budget reaches. An item a long job wrote on gathers hundreds of notes, and a
/// reading of every one of them fills the reader's context. What is not reached is folded away and named.
pub const SHOWN_NOTE_CHARS: usize = 4000;
/// How many characters of an item's questions one reading answers, the newest first. A question still waiting on
/// its answer is answered whatever this and takes nothing of the budget.
pub const SHOWN_QUESTION_CHARS: usize = 2000;
/// How many characters of an item's reports one reading answers, the newest first. The job's final report is
/// answered whatever this and takes nothing of the budget.
pub const SHOWN_REPORT_CHARS: usize = 2000;
/// The most characters of one note, question or report a `full` reading shows before it says how much it left out.
/// A reading that folds answers whole what it reaches.
pub const SHOWN_CHARS: usize = 4000;
// The most pages of one list a reading reads.
const PAGES: usize = 20;

// Every member of a list the job service pages oldest first, read page after page, and why a page failed where
// one did; what it leaves unread is left out.
async fn every(service: &Service, path: &str) -> (Vec<Value>, Option<Refused>) {
  let mut all: Vec<Value> = Vec::new();

  // A list that pages by no key answers the same page again; the pages are bounded and a page holding nothing
  // past what was read ends it.
  for _ in 0..PAGES {
    let mut query = vec![("limit", MOST.to_owned())];

    if let Some(last) = all.last().and_then(|one| one.get("id")).and_then(Value::as_i64) {
      query.push(("after", last.to_string()));
    }

    let page = match tool_call::get(service, path, &query).await {
      Ok(page) => page,
      Err(why) => return (all, Some(why)),
    };
    let items = page.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let more = page.get("more").and_then(Value::as_bool).unwrap_or(false);
    let last = all.last().and_then(|one| one.get("id")).and_then(Value::as_i64).unwrap_or(i64::MIN);
    let fresh: Vec<Value> = items
      .into_iter()
      .filter(|one| one.get("id").and_then(Value::as_i64).is_none_or(|id| id > last))
      .collect();
    let read = fresh.len();

    all.extend(fresh);

    if !more || read == 0 {
      break;
    }
  }

  (all, None)
}

/// What a reading answers of one list the service pages oldest first, and what it folds away, oldest of each first:
/// the newest of `all` whole until `chars` characters are spent, `size` being what one member takes of the answer.
/// Whatever `always` names is answered and takes nothing of the budget, and the newest member is answered whatever
/// its size, so a list the item has is never left unanswered. With `full` every member is answered and nothing is
/// folded.
pub fn answered(
  all: &[Value],
  chars: usize,
  size: impl Fn(&Value) -> usize,
  always: impl Fn(&Value) -> bool,
  full: bool,
) -> (Vec<&Value>, Vec<&Value>) {
  if full {
    return (all.iter().collect(), Vec::new());
  }

  let mut kept: Vec<&Value> = Vec::new();
  let mut folded: Vec<&Value> = Vec::new();
  let mut spent = 0;

  for one in all.iter().rev() {
    let stands = always(one);

    if stands || kept.is_empty() || spent + size(one) <= chars {
      if !stands {
        spent += size(one);
      }

      kept.push(one);
    } else {
      folded.push(one);
    }
  }

  kept.reverse();
  folded.reverse();
  (kept, folded)
}

/// How many characters of the answer one member takes: the length of the text it is answered by.
pub fn characters(member: &Value, key: &str) -> usize {
  text(member, key).map_or(0, |words| words.chars().count())
}

/// The line saying what a reading folded of one list: how many, and which, each named by the number the reading
/// shows it by. None where the list folded nothing, and a bare count where the members carry no numbers.
pub fn folded_line(what: &str, folded: &[&Value]) -> Option<String> {
  if folded.is_empty() {
    return None;
  }

  let ids: Vec<i64> = folded.iter().filter_map(|one| one.get("id").and_then(Value::as_i64)).collect();

  let left = match ids.len() {
    0 => format!("{} older {what} folded", folded.len()),
    _ => format!("{} older {what} folded: {}", folded.len(), spans(&ids)),
  };

  Some(format!("({left})"))
}

// The numbers of folded entries as the fewest spans that name them, in the order the entries stand: `1-8, 11`.
fn spans(ids: &[i64]) -> String {
  let mut named: Vec<String> = Vec::new();
  let mut run: Option<(i64, i64)> = None;

  for &id in ids {
    match run {
      Some((first, last)) if id == last + 1 => run = Some((first, id)),
      _ => {
        if let Some((first, last)) = run.replace((id, id)) {
          named.push(span(first, last));
        }
      }
    }
  }

  if let Some((first, last)) = run {
    named.push(span(first, last));
  }

  named.join(", ")
}

fn span(first: i64, last: i64) -> String {
  if first == last { first.to_string() } else { format!("{first}-{last}") }
}

/// A text cut to `SHOWN_CHARS` characters, saying how many it left out.
pub fn cut(text: &str) -> String {
  let count = text.chars().count();

  if count <= SHOWN_CHARS {
    return text.to_owned();
  }

  let kept: String = text.chars().take(SHOWN_CHARS).collect();

  format!("{kept} … ({} more characters not shown)", count - SHOWN_CHARS)
}

/// The labels a filed row carries: the model where one is named, and the account the session acts for where it acts
/// for one, so the row is that account's (docs/tools.md, 「The todo tool」).
pub fn filed_labels(model: Option<String>, account: Option<i64>) -> serde_json::Map<String, Value> {
  let mut labels = serde_json::Map::new();

  if let Some(model) = model {
    labels.insert("model".to_owned(), json!(model));
  }

  if let Some(account) = account {
    labels.insert("account".to_owned(), json!(account.to_string()));
  }

  labels
}

async fn add(service: &Service, run: RunAccount, arguments: &Value, handed: &Handed) -> Answer {
  let args: AddArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_add: {why}")),
  };
  let goal = args.goal.trim();

  if goal.is_empty() {
    return Answer::refusal(
      "todo_add: a row's goal is the one thing it asks for. Name it as `goal`, in the words the work is to reach, \
       and what stands around the work as `background`.",
    );
  }

  let background = args.background.map(|part| part.trim().to_owned()).filter(|part| !part.is_empty());
  let scope = args.chat.or_else(|| turn_room(&handed.session)).map(|chat| chat.to_string());
  let requester = args.requester.or_else(|| turn_agent(&handed.session));
  let account = run.account;
  let labels = filed_labels(args.model, account);
  let mut body = json!({
    "title": args.title,
    "goal": goal,
    "queueName": queue_name(&handed.session),
    "requesterName": requester,
    "scope": scope,
    "labels": labels,
  });

  if let Some(background) = background {
    body["background"] = json!(background);
  }

  // The row is the account's the run acts as, filed as the platform's so it stays a draft until an approval of a
  // person holding editor on it opens it (docs/tools.md, 「The todo tool」).
  if let Some(account) = account {
    body["account"] = json!(account);
  }

  match tool_call::post(&service.for_platform(), "/items", &body).await {
    Ok(item) => {
      let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
      let state = text(&item, "state").unwrap_or_default();
      answered_row(json!({ "id": id, "state": state }), &run)
    }
    Err(why) => Answer::refusal(why),
  }
}

async fn append(service: &Service, arguments: &Value, handed: &Handed) -> Answer {
  let args: AppendArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_append: {why}")),
  };
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let actor = args
    .by
    .or_else(|| turn_agent(&handed.session))
    .unwrap_or_else(|| "agent-session".to_owned());
  let body = json!({ "text": args.text, "actorName": actor });

  match tool_call::post(service, &format!("/items/{id}/notes"), &body).await {
    Ok(_) => Answer::text(format!(
      "Added the words to item #{id} as a note: they reach the job running on it as what you added, and they \
       change nothing else. A note widens no step of the plan the job runs in, writes no text of the item and \
       stops no work, so the stage under way runs on to its end. Where the words make that stage wrong, taking \
       it down is the stop's own road (`bmo/job_reassign`); where they change what the work is, rewrite the item \
       (`POST /items/{id}/rewrites`) so the words stand in its conversation and the new words in its goal, and \
       write the steps behind the work again."
    )),
    Err(why) => Answer::refusal(why),
  }
}

/// Why the orderer lets an item wait, kept on it as its `waiting-why` label and said in a note, so the queue's
/// standing says the orderer's own reason. A wait carries its reason: a call naming none or a blank one is refused.
pub async fn wait(service: &Service, arguments: &Value, handed: &Handed) -> Answer {
  let args: WaitArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_wait: {why}")),
  };
  let why = args.why.trim();
  if why.is_empty() {
    return Answer::refusal("todo_wait: a wait carries its reason; say why in it.".to_owned());
  }
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let mut labels = serde_json::Map::new();
  labels.insert(WAITING_WHY.to_owned(), json!(why));

  match labels::relabel(service, &[id], &labels).await {
    Ok(answered) => {
      if let Some(refused) = members(&answered, "refused").first() {
        return Answer::refusal(labels::refused_line(refused));
      }
    }
    Err(refused) => return Answer::refusal(refused),
  }

  let actor = turn_agent(&handed.session).unwrap_or_else(|| "agent-session".to_owned());
  let note = json!({ "text": format!("Let wait: {why}"), "actorName": actor });

  match tool_call::post(service, &format!("/items/{id}/notes"), &note).await {
    Ok(_) => Answer::text(format!("Item #{id} waits: {why}")),
    Err(refused) => Answer::refusal(refused),
  }
}

/// Labels merged onto the items a call names, each changed or refused on its own, a line for each; the call is a
/// refusal only where nothing changed.
pub async fn set(service: &Service, handed: &Handed) -> Answer {
  let args: SetArgs = match serde_json::from_value(handed.arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_set: {why}")),
  };
  let change = match args.change.change() {
    Ok(change) => change,
    Err(refused) => return Answer::refusal(refused.to_string()),
  };

  if change.names_anything() {
    return match change_one(service, args.item, args.items, args.waiting, args.labels, &change).await {
      Ok(lines) => Answer::lines(lines),
      Err(refused) => Answer::refusal(refused.to_string()),
    };
  }

  let Some(labels) = args.labels else {
    return Answer::refusal(
      "todo_set names nothing to change: give labels, or one item's state, place, title, brief or notices",
    );
  };
  let merge = match labels::merge_of(&labels) {
    Ok(merge) => merge,
    Err(why) => return Answer::refusal(why),
  };
  let named = match labels::Named::of(args.item, args.items, args.waiting) {
    Ok(named) => named,
    Err(why) => return Answer::refusal(why),
  };
  let ids = match named.ids(service).await {
    Ok(ids) => ids,
    Err(why) => return Answer::refusal(why),
  };
  let answered = match labels::relabel(service, &ids, &merge).await {
    Ok(answered) => answered,
    Err(why) => return Answer::refusal(why),
  };
  let changed: Vec<String> = members(&answered, "changed").iter().map(labels::changed_line).collect();
  let refused: Vec<String> = members(&answered, "refused").iter().map(labels::refused_line).collect();

  if changed.is_empty() {
    return Answer::refusal(refused.join("\n"));
  }

  Answer::lines(changed.into_iter().chain(refused).collect())
}

/// One item's state, place, words or notices changed, where the account service lets the person the session acts
/// for change it, and then its labels where the call names them too.
async fn change_one(
  service: &Service,
  item: Option<String>,
  items: Option<Vec<i64>>,
  waiting: Option<String>,
  labels: Option<Value>,
  change: &tool_call::item_changes::Change,
) -> Result<Vec<String>, tool_call::Refused> {
  let one = match labels::Named::of(item, items, waiting) {
    Ok(labels::Named::One(one)) => one,
    _ => {
      return Err(tool_call::Refused::unanswered(
        "a change of an item's state, place, title, brief or notices names one item, by item: its number or title; \
         nothing was changed",
      ));
    }
  };
  let merge = labels
    .as_ref()
    .map(labels::merge_of)
    .transpose()
    .map_err(tool_call::Refused::unanswered)?;

  let item = tool_call::item_named(service, &one).await?;
  let mut lines = tool_call::item_changes::change(service, &item, change).await?;

  if let Some(merge) = merge {
    let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
    let answered = labels::relabel(service, &[id], &merge).await?;

    lines.extend(members(&answered, "changed").iter().map(labels::changed_line));
    lines.extend(members(&answered, "refused").iter().map(labels::refused_line));
  }

  Ok(lines)
}

fn members<'a>(answered: &'a Value, key: &str) -> &'a [Value] {
  answered.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

// A row's answer, saying why the receiver did not name the run's account where it did not.
fn answered_row(mut answer: Value, run: &RunAccount) -> Answer {
  if let Some(why) = &run.unread {
    answer["accountNotRead"] = json!(why.to_string());
  }

  Answer::structured(answer)
}

/// `bmo/todo_approve`: an approval of an item given as the account the run acts as, or its withdrawal with
/// `unapprove`.
pub async fn approve(service: &Service, run: RunAccount, arguments: &Value) -> Answer {
  let args: ApproveArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_approve: {why}")),
  };
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);

  // A withdrawal moves the item back to draft, which takes its approvals off (bmo-job's `docs/api.md`, 「Approvals」).
  let platform = service.for_platform();
  let (moved, recommended, actor) = if args.unapprove {
    match tool_call::patch(&platform, &format!("/items/{id}"), &json!({ "state": "draft" })).await {
      Ok(moved) => (moved, None, "withdrawal"),
      Err(why) => return Answer::refusal(why),
    }
  } else {
    // The approval is the run's account's: it opens what that account holds editor on and is kept as a
    // recommendation elsewhere (docs/tools.md, 「The todo tool」).
    match tool_call::acting::approve_as(service, run.account, id).await {
      Ok(approved) => (approved.item, approved.recommended, "approval"),
      Err(why) => return Answer::refusal(why),
    }
  };

  let state = text(&moved, "state").unwrap_or_default();
  let mut answer = json!({ "id": id, "state": state });

  if let Some(why) = recommended {
    answer["recommendation"] = json!(why.to_string());
  }

  // The approval or withdrawal stands whatever becomes of the note, so a note refused is told beside it.
  if let Some(note) = args.note.filter(|note| !note.trim().is_empty())
    && let Err(why) = tool_call::post(
      &platform,
      &format!("/items/{id}/notes"),
      &json!({ "text": note, "actorName": actor }),
    )
    .await
  {
    answer["noteNotAdded"] = json!(why.to_string());
  }

  answered_row(answer, &run)
}

/// The executable's whole main.
pub async fn run() -> std::process::ExitCode {
  let handed = match read_handed() {
    Ok(handed) => handed,
    Err(why) => {
      eprintln!("{why}");
      return std::process::ExitCode::FAILURE;
    }
  };

  if handed.protocol != tool_call::PROTOCOL {
    return write_answer(&Answer::refusal(format!(
      "this tool speaks protocol {}, and was handed {}",
      tool_call::PROTOCOL,
      handed.protocol
    )));
  }

  if handed.kind != "call" {
    return write_answer(&Answer::refusal(format!("this tool answers calls alone, not {}", handed.kind)));
  }

  write_answer(&answer(&handed).await)
}
