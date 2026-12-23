//! One item read for the tool host: its facts, its own words and what it gathered, folded to a budget, as a
//! person reads it or as the lines of a JSON object (docs/tools.md, 「The todo tool」).

use std::fmt::Display;

use chrono::{FixedOffset, Local, TimeZone};
use serde_json::Value;

use tool_call::{Answer, Handed, Service};

use crate::{MOST, Reader, ShowArgs, resolve, text};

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
}

impl Reading {
  /// How many entries of the item the reading folded away across the three lists.
  pub fn folded(&self) -> usize {
    self.folded_notes.len() + self.folded_questions.len() + self.folded_reports.len()
  }
}

/// A list whose entries a reading may cut, and so answers one at a time.
#[derive(Debug, Clone, Copy)]
pub enum Cuttable {
  Note,
  Report,
}

impl Cuttable {
  // The `todo_show` argument that names one entry of the list.
  fn argument(self) -> &'static str {
    match self {
      Self::Note => "note",
      Self::Report => "report",
    }
  }

  fn list(self) -> &'static str {
    match self {
      Self::Note => "notes",
      Self::Report => "reports",
    }
  }

  // The field an entry keeps its words in.
  fn words(self) -> &'static str {
    match self {
      Self::Note => "text",
      Self::Report => "body",
    }
  }
}

/// One entry of one item, as the arguments that read it on name it.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
  pub item: i64,
  pub list: Cuttable,
  pub id: i64,
}

/// The reading of one item, in either of its two shapes: as a person reads it by default, and as the JSON object of
/// lines it has always been when the call asks for `json`. A call naming one note or report answers that entry alone.
pub async fn show(service: &Service, arguments: &Value, handed: &Handed, reader: Reader) -> Answer {
  let args: ShowArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_show: {why}")),
  };
  let one = match (args.note, args.report) {
    (Some(_), Some(_)) => return Answer::refusal("todo_show: pass `note` or `report`, not both"),
    (Some(note), None) => Some((Cuttable::Note, note)),
    (None, Some(report)) => Some((Cuttable::Report, report)),
    (None, None) if args.from.is_some() => {
      return Answer::refusal("todo_show: `from` reads one entry on; pass `note` or `report` with it");
    }
    (None, None) => None,
  };
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let titles = reader.titles(handed, &[&item]).await;
  let title = titles.shown(&text(&item, "title").unwrap_or_default());
  let state = text(&item, "state").unwrap_or_default();
  if let Some((list, entry)) = one {
    let entry = Entry {
      item: id,
      list,
      id: entry,
    };

    return match entry_lines(service, entry, args.from.unwrap_or(0)).await {
      Ok(mut lines) => {
        lines.insert(0, header(id, &title, &state));

        if args.json { Answer::lines(lines) } else { Answer::text(lines.join("\n")) }
      }
      Err(why) => Answer::refusal(format!("todo_show: {why}")),
    };
  }
  let reading = match read(service, &item, id, title, state, args.full).await {
    Ok(reading) => reading,
    Err(why) => return Answer::refusal(format!("todo_show: {why}")),
  };

  if args.json {
    Answer::lines(reading_lines(&reading))
  } else {
    Answer::text(reading_text(&reading, &stamp_local))
  }
}

fn header(id: i64, title: &str, state: &str) -> String {
  format!("#{id} {title} [{state}]")
}

// One entry read on from `from`: its head line with the range shown, then that stretch of its words.
async fn entry_lines(service: &Service, entry: Entry, from: usize) -> Result<Vec<String>, String> {
  let Entry { item, list, id } = entry;
  let named = list.argument();
  let all = every(service, &format!("/items/{item}/{}", list.list())).await?;
  let Some(found) = all.iter().find(|one| one.get("id").and_then(Value::as_i64) == Some(id)) else {
    return Err(format!("item #{item} has no {named} {id}; pass a `{named}` number its reading shows"));
  };
  let words = text(found, list.words()).unwrap_or_default();
  let count = words.chars().count();

  if from > 0 && from >= count {
    return Err(format!("{named} {id} is {count} characters long; pass a `from` below {count}"));
  }

  let head = match list {
    Cuttable::Note => note_head(found),
    Cuttable::Report => report_head(found),
  };
  let end = count.min(from.saturating_add(SHOWN_CHARS));

  Ok(vec![
    format!("{head} · characters {from} to {end} of {count}"),
    cut(&words, from, entry),
  ])
}

/// The item, its own words and the three lists it gathered, read once and folded once. What the item gathered is
/// answered from the newest back, whole, until the list's characters are spent; what the budget does not reach is
/// folded away and named there. The item's own texts are answered whole, and what the reading folds never touches a
/// final report or a question still waiting on its answer. A list the service does not answer refuses the reading,
/// naming the list.
async fn read(
  service: &Service,
  item: &Value,
  id: i64,
  title: String,
  state: String,
  full: bool,
) -> Result<Reading, String> {
  let notes = every(service, &format!("/items/{id}/notes")).await?;
  let (kept_notes, folded_notes) =
    answered(&notes, SHOWN_NOTE_CHARS, |note| characters(note, "text"), |_| false, full);

  let questions =
    tool_call::get(service, "/questions", &[("itemId", id.to_string()), ("limit", MOST.to_owned())])
      .await
      .map_err(|why| format!("the item's questions could not be read: {why}"))?
      .get("items")
      .and_then(Value::as_array)
      .cloned()
      .unwrap_or_default();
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
    asked.push(Asked {
      value: question.clone(),
      answer: settling_answer(service, question).await?,
    });
  }

  let reports = every(service, &format!("/items/{id}/reports")).await?;
  // The job's ending is what a reader of the item comes for: its final report is never folded away, and never cut.
  let (kept_reports, folded_reports) =
    answered(&reports, SHOWN_REPORT_CHARS, |report| characters(report, "body"), is_final, full);

  Ok(Reading {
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
  })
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
  let mut lines = vec![header(reading.id, &reading.title, &reading.state)];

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
      lines.push(note_line(note, reading.id, !reading.folded_notes.is_empty()));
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
      lines.push(report_line(report, reading.id, !reading.folded_reports.is_empty() || is_final(report)));
    }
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
  let mut lines = vec![header(reading.id, &reading.title, &reading.state)];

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

  lines.extend(stated_lines(&reading.item));

  if !reading.notes.is_empty() {
    lines.push(String::new());
    lines.push("Notes".to_owned());
    lines.extend(folded_line("notes", &refs(&reading.folded_notes)));
    let whole = !reading.folded_notes.is_empty();

    for note in &reading.notes {
      lines.push(note_head(note));
      lines.push(body(note, reading.id, Cuttable::Note, whole));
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
      lines.push(report_head(report));
      lines.push(body(report, reading.id, Cuttable::Report, folded || is_final(report)));
    }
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

fn note_head(note: &Value) -> String {
  format!(
    "- Note {} · {}",
    note.get("id").and_then(Value::as_i64).unwrap_or(0),
    text(note, "actorName").unwrap_or_default()
  )
}

fn report_head(report: &Value) -> String {
  format!(
    "- Report {} · {} · {}",
    report.get("id").and_then(Value::as_i64).unwrap_or(0),
    text(report, "actorName").unwrap_or_default(),
    text(report, "kind").unwrap_or_default()
  )
}

// One entry's words, whole where its list folded anything and cut as `cut` cuts them where it folded nothing: the
// same words both shapes answer.
fn body(entry: &Value, item: i64, list: Cuttable, whole: bool) -> String {
  let words = text(entry, list.words()).unwrap_or_default();

  if whole {
    return words;
  }

  let id = entry.get("id").and_then(Value::as_i64).unwrap_or(0);

  cut(&words, 0, Entry { item, list, id })
}

// One report as a reading shows it: its writer, its kind and its words.
fn report_line(report: &Value, item: i64, whole: bool) -> String {
  format!(
    "- {} ({}): {}",
    text(report, "actorName").unwrap_or_default(),
    text(report, "kind").unwrap_or_default(),
    body(report, item, Cuttable::Report, whole)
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
// answered and such a reply stands; none otherwise. Replies the service does not answer are an error naming the
// question.
async fn settling_answer(service: &Service, question: &Value) -> Result<Option<String>, String> {
  if text(question, "state").as_deref() != Some("answered") {
    return Ok(None);
  }
  let Some(id) = question.get("id").and_then(Value::as_i64) else {
    return Ok(None);
  };
  let page = tool_call::get(service, &format!("/questions/{id}/replies"), &[("limit", MOST.to_owned())])
    .await
    .map_err(|why| format!("the replies of question #{id} could not be read: {why}"))?;
  let settling = page
    .get("items")
    .and_then(Value::as_array)
    .and_then(|replies| replies.iter().find(|reply| reply.get("settles") == Some(&Value::Bool(true))));

  Ok(settling.map(|reply| text(reply, "choice").or_else(|| text(reply, "text")).unwrap_or_default()))
}

/// One instant as a person reads it: the date and the time of day, with the offset from UTC named.
pub fn stamp(at_ms: i64, offset: FixedOffset) -> String {
  stamp_in(&offset, at_ms)
}

// One instant in the machine's own time zone, the offset named.
fn stamp_local(at_ms: i64) -> String {
  stamp_in(&Local, at_ms)
}

fn stamp_in<Zone: TimeZone>(zone: &Zone, at_ms: i64) -> String
where
  Zone::Offset: Display,
{
  zone
    .timestamp_millis_opt(at_ms)
    .single()
    .map(|at| at.format("%Y-%m-%d %H:%M:%S%:z").to_string())
    .unwrap_or_else(|| at_ms.to_string())
}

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

  lines.extend(stated_lines(item));

  lines
}

// What stands around the work, what it is to reach and an old item's brief, each under its heading.
fn stated_lines(item: &Value) -> Vec<String> {
  let mut lines = Vec::new();

  for (heading, key) in [("Background", "background"), ("Goal", "goal"), ("Brief", "brief")] {
    if let Some(words) = text(item, key) {
      lines.push(String::new());
      lines.push(heading.to_owned());
      lines.push(words);
    }
  }

  lines
}

/// One note as a reading shows it: its writer, its number, the one `bmo/todo_note_remove` names it by, and its
/// words, whole where the list folded anything and cut as `cut` cuts them where it folded nothing.
pub fn note_line(note: &Value, item: i64, whole: bool) -> String {
  format!(
    "- {} (note {}): {}",
    text(note, "actorName").unwrap_or_default(),
    note.get("id").and_then(Value::as_i64).unwrap_or(0),
    body(note, item, Cuttable::Note, whole)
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
/// The most characters of one note or report shown at once where its list folded nothing, and in one call that reads
/// the entry on. A list that folds answers whole what it reaches.
pub const SHOWN_CHARS: usize = 4000;
// The most pages of one list a reading reads.
const PAGES: usize = 20;

// Every member of a list the job service pages oldest first, read page after page; a page that fails is an error
// naming the list.
async fn every(service: &Service, path: &str) -> Result<Vec<Value>, String> {
  let mut all: Vec<Value> = Vec::new();

  // A list that pages by no key answers the same page again; the pages are bounded and a page holding nothing
  // past what was read ends it.
  for _ in 0..PAGES {
    let mut query = vec![("limit", MOST.to_owned())];

    if let Some(last) = all.last().and_then(|one| one.get("id")).and_then(Value::as_i64) {
      query.push(("after", last.to_string()));
    }

    let page = tool_call::get(service, path, &query)
      .await
      .map_err(|why| format!("the list {path} could not be read: {why}"))?;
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

  Ok(all)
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

/// Up to `SHOWN_CHARS` characters of an entry's words from `from`, ending, where more stands, in how much that is
/// and the `todo_show` arguments that read it.
pub fn cut(text: &str, from: usize, entry: Entry) -> String {
  let count = text.chars().count();
  let shown: String = text.chars().skip(from).take(SHOWN_CHARS).collect();
  let end = from.saturating_add(SHOWN_CHARS);

  if count <= end {
    return shown;
  }

  let Entry { item, list, id } = entry;

  format!(
    "{shown} … ({} more characters not shown; read on with {{\"item\": \"{item}\", \"{}\": {id}, \"from\": {end}}})",
    count - end,
    list.argument()
  )
}
