//! An item's work order and its tasks moved as the queue tool's entries and `bmo-job work-order` move them, through
//! the job service's own routes (bmo-job's `docs/tools.md`, 「Items, work orders and tasks」): a change names only
//! what changes, and the service judges which moves its state allows.

use serde_json::{Map, Value, json};

use crate::{Refused, Service, patch};

/// What a change of a work order names: its state, its purpose and its directive, each where given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrderChange {
  pub state: Option<String>,
  pub purpose: Option<String>,
  pub directive: Option<String>,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
  value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The states a work order is moved to by the words its readers use: `resume` and `reopen` to `running`, `close` to
/// `done`, `save` to `saved`; a state named as such stands for itself.
pub fn order_state(said: &str) -> Result<&'static str, Refused> {
  match said.trim() {
    "draft" => Ok("draft"),
    "saved" | "save" => Ok("saved"),
    "running" | "resume" | "reopen" => Ok("running"),
    "done" | "close" => Ok("done"),
    other => Err(Refused::unanswered(format!(
      "a work order moves to draft, saved, running or done (save, resume, reopen, close), not {other:?}; nothing was \
       changed"
    ))),
  }
}

/// The states a task is moved to by the words its readers use: `skip` to `skipped`, `rerun` and `restore` to
/// `waiting`; a state named as such stands for itself.
pub fn task_state(said: &str) -> Result<&'static str, Refused> {
  match said.trim() {
    "waiting" | "rerun" | "restore" => Ok("waiting"),
    "current" => Ok("current"),
    "done" => Ok("done"),
    "skipped" | "skip" => Ok("skipped"),
    other => Err(Refused::unanswered(format!(
      "a task moves to waiting, current, done or skipped (skip, rerun, restore), not {other:?}; nothing was changed"
    ))),
  }
}

/// A work order changed: what the change names, every other field standing.
pub async fn set_order(service: &Service, item: i64, change: &OrderChange) -> Result<Vec<String>, Refused> {
  let mut body = Map::new();

  if let Some(state) = &change.state {
    body.insert("state".to_owned(), json!(order_state(state)?));
  }

  for (key, value) in [("purpose", &change.purpose), ("directive", &change.directive)] {
    if let Some(value) = value {
      body.insert(key.to_owned(), json!(value));
    }
  }

  if body.is_empty() {
    return Err(Refused::unanswered(
      "the change names nothing: give a state, a purpose or a directive; nothing was changed",
    ));
  }

  let order = patch(service, &format!("/items/{item}/work-order"), &Value::Object(body)).await?;

  Ok(vec![format!(
    "#{item} work order [{}] · {}",
    text(&order, "state"),
    text(&order, "purpose")
  )])
}

/// One task of a work order moved to a state.
pub async fn set_task(
  service: &Service,
  item: i64,
  task: i64,
  state: &str,
) -> Result<Vec<String>, Refused> {
  let body = json!({ "state": task_state(state)? });
  let moved = patch(service, &format!("/items/{item}/work-order/tasks/{task}"), &body).await?;

  Ok(vec![format!(
    "#{item} task {task} [{}] stage {} · {}",
    text(&moved, "state"),
    moved.get("stage").and_then(Value::as_i64).unwrap_or(0),
    text(&moved, "title"),
  )])
}
