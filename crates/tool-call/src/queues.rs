//! The queues and their holds as the queue tool's entries and `bmo-job queue` read and change them, through the job
//! service's own routes (bmo-job's `docs/tools.md`, 「The queue, its holds and its leases」): a queue is paused or
//! opened by its state, and a hold is added or released one at a time, never the list whole.

use serde_json::{Value, json};

use crate::{Refused, Service, delete, get, patch, post};

/// The most queues one reading asks for.
const MOST: &str = "500";

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
  value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> i64 {
  value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// One queue as one line: its name, its state, how many items wait and run in it, and how many holds stand on it.
pub fn queue_line(queue: &Value) -> String {
  let holds = queue.get("holds").and_then(Value::as_array).map_or(0, Vec::len);

  format!(
    "{} [{}] · {} open · {} leased · {holds} holds",
    text(queue, "name"),
    text(queue, "state"),
    number(queue, "openCount"),
    number(queue, "leasedCount"),
  )
}

/// One hold as one line: its key, its reason, who holds it, and until when.
pub fn hold_line(hold: &Value) -> String {
  let until = match hold.get("until").and_then(Value::as_i64) {
    Some(until) => format!(" · until {until}"),
    None => " · until released".to_owned(),
  };

  format!(
    "- hold {}: {} · {}{until}",
    number(hold, "id"),
    text(hold, "reason"),
    text(hold, "actorName")
  )
}

/// A queue whole: its line, then a line for each hold, and what a change did to the work running in it.
pub fn queue_lines(queue: &Value) -> Vec<String> {
  let mut lines = vec![queue_line(queue)];

  lines.extend(queue.get("holds").and_then(Value::as_array).into_iter().flatten().map(hold_line));

  if queue.get("runningWork").and_then(Value::as_str) == Some("run-to-end") {
    lines.push(
      "Its leased items keep their leases and their work runs to its end; only the next lease waits."
        .to_owned(),
    );
  }

  lines
}

/// Every queue, a line each, by name.
pub async fn list(service: &Service) -> Result<Vec<String>, Refused> {
  let page = get(service, "/queues", &[("limit", MOST.to_owned())]).await?;

  Ok(
    page
      .get("items")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .map(queue_line)
      .collect(),
  )
}

/// One queue and its holds.
pub async fn show(service: &Service, queue: &str) -> Result<Vec<String>, Refused> {
  Ok(queue_lines(&get(service, &path(queue), &[]).await?))
}

/// A queue paused or opened.
pub async fn set_state(service: &Service, queue: &str, state: &str) -> Result<Vec<String>, Refused> {
  if !matches!(state, "open" | "paused") {
    return Err(Refused::unanswered(format!(
      "a queue is open or paused, not {state:?}: name one of the two; nothing was changed"
    )));
  }

  Ok(queue_lines(&patch(service, &path(queue), &json!({ "state": state })).await?))
}

/// One hold added, under `actor`'s name.
pub async fn add_hold(
  service: &Service,
  queue: &str,
  reason: &str,
  actor: &str,
  until: Option<i64>,
) -> Result<Vec<String>, Refused> {
  let body = json!({ "reason": reason, "actorName": actor, "until": until });

  Ok(queue_lines(&post(service, &format!("{}/holds", path(queue)), &body).await?))
}

/// One hold released, by its key.
pub async fn remove_hold(service: &Service, queue: &str, hold: i64) -> Result<Vec<String>, Refused> {
  Ok(queue_lines(&delete(service, &format!("{}/holds/{hold}", path(queue))).await?))
}

fn path(queue: &str) -> String {
  format!("/queues/{}", queue.trim())
}
