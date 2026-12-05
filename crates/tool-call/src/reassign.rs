//! An item's work moved to another agent, model or role in one call, on the owner's word (bmo-job's
//! `docs/tools.md`, 「The launch tool」): its job stopped through the agency's job stop, its labels merged, and the
//! item left open for its next launch. The tool `bmo/job_reassign` and `bmo-job job reassign` share it. A job is
//! stopped only on the owner's word: the agency stops one only in a turn where every message is the owner's, and
//! nothing here stops a job but this explicit call.

use serde_json::{Map, Value, json};

use crate::labels::{labels_line, next_step, relabel};
use crate::{Refused, Service, finished, get, patch, post};

/// The reason a move gives where its call names none: the stopped job's report and the note's words.
pub const DEFAULT_REASON: &str = "Moved on the owner's word";

/// The labels an item's assignment is read from, as the agency reads them at a launch.
pub const ASSIGNMENT_KEYS: [&str; 3] = ["agent", "model", "role"];

/// Where the work moves, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Move {
  pub agent: Option<String>,
  pub model: Option<String>,
  pub role: Option<String>,
  pub reason: Option<String>,
}

fn named(value: &Option<String>) -> Option<String> {
  value.as_deref().map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned)
}

impl Move {
  /// The labels the move merges onto the item: each of `agent`, `model` and `role` it names, and, where it names a
  /// model and no agent, `agent` taken off, since an agent label stands over a model label. A move naming none of
  /// them is refused.
  pub fn labels(&self) -> Result<Map<String, Value>, String> {
    let (agent, model, role) = (named(&self.agent), named(&self.model), named(&self.role));

    if agent.is_none() && model.is_none() && role.is_none() {
      return Err(
        "name where the work moves: agent, model or role; nothing was stopped or changed".to_owned(),
      );
    }

    let mut labels = Map::new();

    match (agent, &model) {
      (Some(agent), _) => {
        labels.insert("agent".to_owned(), json!(agent));
      }
      (None, Some(_)) => {
        labels.insert("agent".to_owned(), Value::Null);
      }
      (None, None) => {}
    }

    if let Some(model) = model {
      labels.insert("model".to_owned(), json!(model));
    }

    if let Some(role) = role {
      labels.insert("role".to_owned(), json!(role));
    }

    Ok(labels)
  }

  /// The reason given, else the default.
  pub fn reason(&self) -> String {
    named(&self.reason).unwrap_or_else(|| DEFAULT_REASON.to_owned())
  }
}

/// The services a move reaches and the agent it acts for: the one whose turn carries the owner's word.
#[derive(Clone, Copy, Debug)]
pub struct Reach<'a> {
  pub job: &'a Service,
  pub agency: &'a Service,
  pub agent: &'a str,
}

/// The refusal of an agency's stop, with who may act and the next step.
pub fn stop_refusal(item: i64, job: i64, refused: &Refused) -> String {
  if refused.is("not-owner") || refused.is("no-turn") {
    format!(
      "only the owner's word stops a job, and this turn does not carry it: job #{job} of item #{item} runs on and \
       its labels stand ({refused}). Ask the owner, and call this again in the turn that carries their word"
    )
  } else {
    format!(
      "job #{job} of item #{item} was not stopped ({refused}), so its labels stand. Read the room's jobs and call \
       this again once the job can be stopped"
    )
  }
}

/// The refusal of the item's labels, with who may act and the next step, after what was already done.
pub fn labels_refusal(item: i64, done: &[String], code: &str, error: &str) -> String {
  let mut said = String::new();

  for line in done {
    said.push_str(line);
    said.push(' ');
  }

  let next = if code == "item-frozen" {
    "Nobody changes them while that lease stands: its holder gives it back, or the item's close ends it; call this \
     again then."
  } else {
    next_step(code)
  };

  format!("{said}Item #{item}'s labels were not changed: {error} ({code}). {next}")
}

/// The move made: the item's job stopped where one is starting, running or under review, its labels merged, a
/// held item opened again and a note kept saying what moved. Answers a line a step, or a refusal saying why, who may
/// act and what to do next. It launches nothing: the item waits for its next launch.
pub async fn reassign(reach: Reach<'_>, item: &Value, moved: &Move) -> Result<Vec<String>, String> {
  let labels = moved.labels()?;
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let state = item.get("state").and_then(Value::as_str).unwrap_or_default();

  if finished(item) {
    return Err(format!(
      "item #{id} is {state}: its work is finished and stays where it ran, so nobody moves it. File the work left \
       as a new item naming where it goes"
    ));
  }

  if reach.agent.trim().is_empty() {
    return Err(
      "this call acts for no agent, and a job is stopped only in the turn of the agent that carries the owner's \
       word; call it from that turn"
        .to_owned(),
    );
  }

  let reason = moved.reason();
  let mut lines = Vec::new();
  let jobs = get(reach.agency, "/jobs", &[("itemId", id.to_string()), ("running", "true".to_owned())])
    .await
    .map_err(|why| {
      format!(
        "the agency could not be asked for item #{id}'s job ({why}): nothing was stopped or changed. Say the work \
         could not be moved"
      )
    })?;
  let running: Vec<i64> = jobs
    .get("items")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(|job| job.get("id").and_then(Value::as_i64))
    .collect();

  for job in running {
    let ask = json!({ "agentName": reach.agent, "jobId": job, "reason": reason });

    match post(reach.agency, "/job-stops", &ask).await {
      Ok(_) => lines.push(format!("Stopped job #{job}.")),
      // Ended between the reading and the stop: nothing is left to stop.
      Err(refused) if refused.is("conflict") || refused.is("no-job") => {}
      Err(refused) => return Err(stop_refusal(id, job, &refused)),
    }
  }

  let answered = relabel(reach.job, &[id], &labels).await.map_err(|why| {
    let mut said = lines.join(" ");
    if !said.is_empty() {
      said.push(' ');
    }
    format!(
      "{said}Item #{id}'s labels were not changed ({why}). Call this again once the job service answers"
    )
  })?;

  if let Some(refused) =
    answered.get("refused").and_then(Value::as_array).and_then(|refused| refused.first())
  {
    let code = refused.get("code").and_then(Value::as_str).unwrap_or_default();
    let error = refused.get("error").and_then(Value::as_str).unwrap_or_default();

    return Err(labels_refusal(id, &lines, code, error));
  }

  let changed = answered
    .get("changed")
    .and_then(Value::as_array)
    .and_then(|changed| changed.first())
    .cloned()
    .unwrap_or_default();
  let assignment = assignment_line(&changed);

  lines.push(format!("Item #{id} now carries {assignment}."));

  let mut stands = changed.get("state").and_then(Value::as_str).unwrap_or_default().to_owned();

  if stands == "held" {
    match patch(reach.job, &format!("/items/{id}"), &json!({ "state": "open" })).await {
      Ok(opened) => {
        stands = opened.get("state").and_then(Value::as_str).unwrap_or_default().to_owned();
      }
      Err(why) => lines.push(format!("It was not opened again ({why}); open it with a move to open.")),
    }
  }

  lines.push(match stands.as_str() {
    "open" => "It is open for its next launch.".to_owned(),
    "draft" => "It is a draft and waits for an approval first.".to_owned(),
    "leased" => format!("It stays leased by {} until that lease ends.", holder(reach.job, &changed).await),
    other => format!("It stands {other}."),
  });

  let note = json!({ "text": format!("Moved to {assignment}: {reason}"), "actorName": reach.agent });

  if let Err(why) = post(reach.job, &format!("/items/{id}/notes"), &note).await {
    lines.push(format!("The note saying so was not kept ({why})."));
  }

  Ok(lines)
}

/// Who holds the lease standing on an item, as the job service names the lease's holder.
async fn holder(service: &Service, item: &Value) -> String {
  let Some(lease) = item.get("leaseId").and_then(Value::as_i64) else {
    return "nobody named".to_owned();
  };

  get(service, &format!("/leases/{lease}"), &[])
    .await
    .ok()
    .and_then(|lease| lease.get("holderName").and_then(Value::as_str).map(str::to_owned))
    .filter(|holder| !holder.is_empty())
    .unwrap_or_else(|| format!("lease #{lease}'s holder"))
}

/// An item's assignment labels as one line, `key=value` each of those it carries.
pub fn assignment_line(item: &Value) -> String {
  let kept: Map<String, Value> = item
    .get("labels")
    .and_then(Value::as_object)
    .map(|labels| {
      labels
        .iter()
        .filter(|(key, _)| ASSIGNMENT_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
    })
    .unwrap_or_default();
  let line = labels_line(&json!({ "labels": kept }));

  if line.is_empty() { "no assignment labels".to_owned() } else { line }
}
