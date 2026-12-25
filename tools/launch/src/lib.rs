//! The chat agent's launching entry for the tool host (the chat agent's `bmo` namespace): an item's work moved to
//! another agent, model or role on the owner's word (`tool_call::reassign`).

use serde::Deserialize;
use serde_json::Value;

use tool_call::reassign::{Move, Reach, reassign};
use tool_call::{Answer, Handed, agency_service, entry_name, job_service};

/// The entries this executable answers, as its manifest declares them.
pub const ENTRIES: [&str; 1] = ["job_reassign"];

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

/// The entry: an item's work moved.
pub async fn answer(handed: &Handed) -> Answer {
  if entry_name(&handed.entry) != "job_reassign" {
    return Answer::refusal(format!("this executable holds no entry {}", handed.entry));
  }

  job_reassign(handed).await
}

// The move made for the session record's holder, the supervisor the host issued the session for.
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
