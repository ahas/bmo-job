//! The queue's entries for the tool host, in the worker namespace and in the chat agent's `bmo`: the two
//! readings, the filing of a row, the words added to one and its approval. Each answers out of the job
//! service's own routes, with the caller token the deployment keeps for the chat agent, made for the person the
//! session acts for; a filing and an approval are the platform's (bmo-job's `docs/api.md`, 「Access」). The
//! worker's readings show each title in the worker's language (`titles`).

pub mod changing;
pub mod operate;
pub mod reading;
pub mod titles;

use serde::Deserialize;
use serde_json::Value;

use tool_call::acting::{held_room, run_account};
use tool_call::{Answer, Handed, Service, entry_name, gate_service, job_service};

use crate::changing::{add, append, approve, set, wait};
use crate::reading::show;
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
const MOST_ROWS: usize = 200;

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
  /// Every note, question and report of the item answered: with none, the reading folds the oldest of them away and
  /// says how many it folded.
  #[serde(default)]
  pub full: bool,
  /// The reading answered as the JSON object of lines it has always been; with none it answers as a person reads it.
  #[serde(default)]
  pub json: bool,
  /// One note alone, by its number.
  #[serde(default)]
  pub note: Option<i64>,
  /// One report alone, by its number.
  #[serde(default)]
  pub report: Option<i64>,
  /// How many characters of that note or report are read already.
  #[serde(default)]
  pub from: Option<usize>,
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

  let mut service = match job_service(&handed.session) {
    Ok(service) => service,
    Err(why) => return Answer::refusal(why),
  };

  // The worker's readings are a job's alone, whose agent is held to no room.
  if Reader::of(&handed.entry) == Reader::Chat {
    service.room = match held_room(&handed.session).await {
      Ok(room) => room,
      Err(why) => {
        return Answer::refusal(format!("{name}: the room this agent is held to was not read: {why}"));
      }
    };
  }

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

pub async fn list(service: &Service, arguments: &Value, handed: &Handed, reader: Reader) -> Answer {
  let args: ListArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_list: {why}")),
  };
  let mut query: Vec<(&str, String)> = vec![("limit", MOST.to_owned())];

  if let Some(states) = states(&args) {
    query.push(("state", states));
  }

  // A room's items may stand under a scope that is not its number, so a reading held to a room filters what it
  // reads by the room rather than asking for the scope.
  if let Some(chat) = args.chat {
    match service.room {
      None => query.push(("scope", chat.to_string())),
      Some(room) if room == chat => {}
      Some(_) => return Answer::refusal("todo_list: this agent reads the items of its own room alone"),
    }
  }

  match listed(service, query).await {
    Ok(items) => {
      let items: Vec<&Value> = items.iter().collect();
      let titles = reader.titles(handed, &items).await;

      Answer::lines(items.iter().map(|item| item_line(item, titles.as_ref())).collect())
    }
    Err(why) => Answer::refusal(why),
  }
}

// The first `MOST` items the query finds that the service reaches: one page, or as many as it takes where the
// reading is held to a room.
async fn listed(service: &Service, query: Vec<(&str, String)>) -> Result<Vec<Value>, tool_call::Refused> {
  let mut found = Vec::new();
  let mut after = None;

  loop {
    let mut asked = query.clone();

    if let Some(last) = after {
      asked.push(("after", i64::to_string(&last)));
    }

    let page = tool_call::get(service, "/items", &asked).await?;
    let read = page.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();

    after = read.last().and_then(|item| item.get("id")).and_then(Value::as_i64);
    found.extend(read.iter().filter(|item| service.reaches(item)).cloned());

    let more = page.get("more").and_then(Value::as_bool).unwrap_or(false);

    if service.room.is_none() || found.len() >= MOST_ROWS || !more || after.is_none() {
      found.truncate(MOST_ROWS);

      return Ok(found);
    }
  }
}
