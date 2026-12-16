//! The chat agent's launching entries for the tool host (the chat agent's `bmo` namespace): a research sent out,
//! whose result comes back to the room, asked of the `research/run` entry the session holds, on the call's own
//! socket back into the host; and an item's work moved to another agent, model or role on the owner's word
//! (`tool_call::reassign`).

use serde::Deserialize;
use serde_json::{Value, json};

use tool_call::reassign::{Move, Reach, reassign};
use tool_call::{
  Answer, Handed, agency_service, call_back, entry_name, job_service, read_handed, result_failed,
  result_structured, result_text, turn_agent, turn_room, write_answer,
};

/// The entries this executable answers, as its manifest declares them.
pub const ENTRIES: [&str; 2] = ["search", "job_reassign"];

/// An item's work moved.
#[derive(Debug, Deserialize)]
pub struct ReassignArgs {
  /// The item's number: stopping a job cannot be undone, so a move names its item exactly, never by its title.
  pub item: Value,
  #[serde(default)]
  pub agent: Option<String>,
  #[serde(default)]
  pub model: Option<String>,
  #[serde(default)]
  pub role: Option<String>,
  #[serde(default)]
  pub reason: Option<String>,
}

impl ReassignArgs {
  /// The item's number, given as a number or as its digits with or without a leading `#`; a title is refused with
  /// the next step.
  pub fn item_number(&self) -> Result<i64, String> {
    let number = match &self.item {
      Value::Number(number) => number.as_i64(),
      Value::String(said) => said.trim().trim_start_matches('#').parse().ok(),
      _ => None,
    };

    number.filter(|number| *number > 0).ok_or_else(|| {
      format!(
        "job_reassign names its item by its number, and {} is none: stopping a job cannot be undone, so the item is \
         named exactly, never by a title. Find its number with bmo/todo_list or bmo/todo_show and call again; \
         nothing was stopped or changed",
        self.item
      )
    })
  }

  /// Where the work moves, and why.
  pub fn moved(&self) -> Move {
    Move {
      agent: self.agent.clone(),
      model: self.model.clone(),
      role: self.role.clone(),
      reason: self.reason.clone(),
    }
  }
}

/// A research sent out.
#[derive(Debug, Default, Deserialize)]
pub struct SearchArgs {
  #[serde(default)]
  pub query: Option<String>,
  #[serde(default)]
  pub import: Option<String>,
  #[serde(default)]
  pub demand: Option<String>,
  #[serde(default)]
  pub period: Option<String>,
  #[serde(default)]
  pub region: Option<String>,
  #[serde(default)]
  pub shape: Option<String>,
  #[serde(default)]
  pub language: Option<String>,
  #[serde(default)]
  pub exclude: Option<String>,
  #[serde(default)]
  pub chat: Option<i64>,
}

/// The question a search asks: its words, or the page an import brings in.
pub fn question_of(args: &SearchArgs) -> Result<String, String> {
  match (args.query.as_deref().map(str::trim), args.import.as_deref().map(str::trim)) {
    (Some(query), _) if !query.is_empty() => Ok(query.to_owned()),
    (_, Some(import)) if !import.is_empty() => Ok(format!("Bring the page at {import} in whole.")),
    _ => Err("nothing was asked: give query, the question, or import, the address to bring in".to_owned()),
  }
}

/// The options a search hands the research, from the shape, span, region and sources it names.
pub fn options_of(args: &SearchArgs) -> Option<String> {
  let parts: Vec<String> = [
    ("shape", args.shape.as_deref()),
    ("period", args.period.as_deref()),
    ("region", args.region.as_deref()),
    ("exclude", args.exclude.as_deref()),
    ("demand", args.demand.as_deref()),
  ]
  .into_iter()
  .filter_map(|(name, value)| {
    value
      .map(str::trim)
      .filter(|value| !value.is_empty())
      .map(|value| format!("{name}: {value}"))
  })
  .collect();

  if parts.is_empty() { None } else { Some(parts.join("; ")) }
}

/// The language a search's document and narration come in: the one it names, else the question's script.
pub fn language_of(args: &SearchArgs, query: &str) -> &'static str {
  match args.language.as_deref().map(str::trim) {
    Some("ko") => "ko",
    Some("en") => "en",
    _ if has_hangul(query) => "ko",
    _ => "en",
  }
}

fn has_hangul(text: &str) -> bool {
  text.chars().any(|c| matches!(u32::from(c), 0xAC00..=0xD7A3 | 0x1100..=0x11FF))
}

/// The `research/run` call a search makes: the question, its language, the room, and the asker and options where it
/// names them.
pub fn ask_of(args: &SearchArgs, query: String, room: i64, asker: Option<String>) -> Value {
  let language = language_of(args, &query);
  let mut ask = json!({ "query": query, "language": language, "roomId": room });
  if let Some(asker) = asker {
    ask["asker"] = json!(asker);
  }
  if let Some(options) = options_of(args) {
    ask["options"] = json!(options);
  }
  ask
}

/// The entries: a research sent out.
pub async fn answer(handed: &Handed) -> Answer {
  let name = entry_name(&handed.entry);
  if !ENTRIES.contains(&name) {
    return Answer::refusal(format!("this executable holds no entry {}", handed.entry));
  }

  match name {
    "search" => search(handed).await,
    "job_reassign" => job_reassign(handed).await,
    other => Answer::refusal(format!("this executable holds no entry {other}")),
  }
}

async fn search(handed: &Handed) -> Answer {
  let args: SearchArgs = match serde_json::from_value(handed.arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("search: {why}")),
  };
  let query = match question_of(&args) {
    Ok(query) => query,
    Err(why) => return Answer::refusal(why),
  };
  let Some(room) = args.chat.or_else(|| turn_room(&handed.session)) else {
    return Answer::refusal(
      "this call names no room for the result: give chat, the room's id, or make it in a turn that answers one",
    );
  };
  let Some(socket) = handed.callback.as_deref() else {
    return Answer::refusal("this call was handed no call-back socket, so the research cannot be asked");
  };
  let ask = ask_of(&args, query, room, turn_agent(&handed.session));

  match call_back(socket, "research/run", ask).await {
    Ok(result) if result_failed(&result) => Answer::refusal(result_text(&result)),
    Ok(result) => match result_structured(&result) {
      Some(value) => Answer::structured(value),
      None => Answer::text(result_text(&result)),
    },
    Err(why) => Answer::refusal(why),
  }
}

// The move made for the session record's holder, the supervisor whose turn carries the owner's word.
async fn job_reassign(handed: &Handed) -> Answer {
  let args: ReassignArgs = match serde_json::from_value(handed.arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("job_reassign: {why}")),
  };
  let moved = args.moved();

  if let Err(why) = moved.labels() {
    return Answer::refusal(why);
  }

  let number = match args.item_number() {
    Ok(number) => number,
    Err(why) => return Answer::refusal(why),
  };

  let (job, agency) = match (job_service(&handed.session), agency_service(&handed.session)) {
    (Ok(job), Ok(agency)) => (job, agency),
    (Err(why), _) | (_, Err(why)) => {
      return Answer::refusal(format!(
        "{why}: nothing was stopped or changed. Say the work could not be moved"
      ));
    }
  };
  let item = match tool_call::get(&job, &format!("/items/{number}"), &[]).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  // The agent is the record's holder, the supervisor the host issued the session for, never a name an argument or a
  // variable could carry.
  let agent = handed.session.holder_name.clone();
  let reach = Reach {
    job: &job,
    agency: &agency,
    agent: &agent,
  };

  match reassign(reach, &item, &moved).await {
    Ok(lines) => Answer::lines(lines),
    Err(why) => Answer::refusal(why),
  }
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
