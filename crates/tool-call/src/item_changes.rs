//! One item changed as the queue tool's `bmo/todo_set` and `bmo-job job set` change it beyond its labels, through
//! the job service's `PATCH /items/{itemId}` (bmo-job's `docs/tools.md`, 「Items, work orders and tasks」): its state,
//! its place in its queue, its title and brief, and its notices, each where named and nothing else; and a note taken
//! back. Who may make these changes is the operator's (`operator`).

use serde_json::{Map, Value, json};

use crate::{Refused, Service, delete, get, patch};

/// The states a change moves an item to from here, `draft` withdrawing its approval. `done` is the close's and its
/// orderer's, and `leased` is no move a caller makes.
pub const STATES: [&str; 5] = ["open", "draft", "held", "dropped", "merged"];

/// The most items one page of a queue's reading asks for, as the service takes them.
const MOST: usize = 500;

/// Where an item goes in its queue: first or last among the items of its priority that are not finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
  Top,
  Bottom,
}

impl Place {
  /// The place a word names, `top` or `bottom`.
  pub fn named(said: &str) -> Result<Self, Refused> {
    match said.trim() {
      "top" => Ok(Self::Top),
      "bottom" => Ok(Self::Bottom),
      other => Err(Refused::unanswered(format!(
        "an item goes to the top or the bottom of its queue, not {other:?}; or give its position; nothing was changed"
      ))),
    }
  }

  // The position past every one `positions` holds, before them or after them.
  fn beyond(self, positions: impl Iterator<Item = i64>) -> i64 {
    match self {
      Self::Top => positions.min().unwrap_or(0).min(0) - 1,
      Self::Bottom => positions.max().unwrap_or(0).max(0) + 1,
    }
  }
}

/// One item a hold is to wait on, and the moment of it: `done`, or `live`, done with nothing left to go live.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Wait {
  pub item: i64,
  pub until: String,
}

/// What a change of one item names beyond its labels, each where given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
  pub state: Option<String>,
  /// Why it is held, with a move to `held`.
  pub reason: Option<String>,
  /// What the hold waits for, with a move to `held` or on an item standing held; empty waits on no item.
  pub waits_for: Option<Vec<Wait>>,
  /// Whether the hold is given on the owner's direct instruction, with a move to `held` or on an item standing held.
  pub held_by_owner: Option<bool>,
  pub merged_into: Option<i64>,
  pub title: Option<String>,
  pub brief: Option<String>,
  pub place: Option<Place>,
  pub position: Option<i64>,
  pub priority: Option<i64>,
  /// Notices switched off, for this reason.
  pub notices_off: Option<String>,
  /// Notices switched back on.
  pub notices_on: bool,
}

impl Change {
  /// Whether the change names anything.
  pub fn names_anything(&self) -> bool {
    *self != Self::default()
  }

  // The body of `PATCH /items/{itemId}`, naming only what changes; `item` is the item as it stands, read for its
  // place in its queue.
  async fn body(&self, service: &Service, item: &Value) -> Result<Map<String, Value>, Refused> {
    let mut body = Map::new();
    let state = match (&self.state, self.merged_into) {
      (None, Some(_)) => Some("merged".to_owned()),
      (state, _) => state.as_ref().map(|state| state.trim().to_owned()),
    };

    if let Some(state) = state {
      if state == "done" {
        return Err(Refused::judged(
          "an item moves to done only by its close: once its final report stands, whoever ordered the work takes it; \
           nothing was changed",
          "the job that did the work, with its close, and whoever ordered it",
          "a job says its work is done with bmo job done, and a shell outside a job leaves the account with bmo job \
           account; the review takes the work",
        ));
      }

      if !STATES.contains(&state.as_str()) {
        return Err(Refused::unanswered(format!(
          "an item moves to open, draft, held, dropped or merged from here, not {state:?}; nothing was changed"
        )));
      }

      if state != "merged" && self.merged_into.is_some() {
        return Err(Refused::unanswered(
          "mergedInto goes with a move to merged alone; nothing was changed",
        ));
      }

      body.insert("state".to_owned(), json!(state));
    }

    if let Some(reason) = &self.reason {
      body.insert("reason".to_owned(), json!(reason));
    }

    if let Some(waits) = &self.waits_for {
      let waits: Vec<Value> = waits
        .iter()
        .map(|wait| json!({ "item": wait.item, "until": wait.until.trim() }))
        .collect();

      body.insert("waitsFor".to_owned(), Value::Array(waits));
    }

    if let Some(by_owner) = self.held_by_owner {
      body.insert("heldByOwner".to_owned(), json!(by_owner));
    }

    if let Some(into) = self.merged_into {
      body.insert("mergedInto".to_owned(), json!(into));
    }

    for (key, value) in [("title", &self.title), ("brief", &self.brief)] {
      if let Some(value) = value {
        body.insert(key.to_owned(), json!(value));
      }
    }

    if let Some(priority) = self.priority {
      body.insert("priority".to_owned(), json!(priority));
    }

    match (self.place, self.position) {
      (Some(_), Some(_)) => {
        return Err(Refused::unanswered(
          "name the top, the bottom or a position, one of them; nothing was changed",
        ));
      }
      (Some(place), None) => {
        let priority = self
          .priority
          .unwrap_or_else(|| item.get("priority").and_then(Value::as_i64).unwrap_or(0));
        let positions = queue_positions(service, item, priority).await?;

        body.insert("position".to_owned(), json!(place.beyond(positions.into_iter())));
      }
      (None, Some(position)) => {
        body.insert("position".to_owned(), json!(position));
      }
      (None, None) => {}
    }

    match (&self.notices_off, self.notices_on) {
      (Some(_), true) => {
        return Err(Refused::unanswered("notices are switched off or on, not both; nothing was changed"));
      }
      (Some(reason), false) => {
        body.insert("noticesOff".to_owned(), json!({ "reason": reason }));
      }
      (None, true) => {
        body.insert("noticesOff".to_owned(), Value::Null);
      }
      (None, false) => {}
    }

    Ok(body)
  }
}

// The positions of the other unfinished items of the item's queue and priority, every page read.
async fn queue_positions(service: &Service, item: &Value, priority: i64) -> Result<Vec<i64>, Refused> {
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let queue = item.get("queueName").and_then(Value::as_str).unwrap_or_default().to_owned();
  let mut positions = Vec::new();
  let mut after: Option<i64> = None;

  loop {
    let mut query = vec![
      ("queueName", queue.clone()),
      ("state", "draft,open,leased,held".to_owned()),
      ("limit", MOST.to_string()),
    ];

    if let Some(after) = after {
      query.push(("after", after.to_string()));
    }

    let page = get(service, "/items", &query).await?;
    let items = page.get("items").and_then(Value::as_array).cloned().unwrap_or_default();

    after = items.last().and_then(|last| last.get("id")).and_then(Value::as_i64);
    positions.extend(
      items
        .iter()
        .filter(|one| one.get("id").and_then(Value::as_i64) != Some(id))
        .filter(|one| one.get("priority").and_then(Value::as_i64).unwrap_or(0) == priority)
        .filter_map(|one| one.get("position").and_then(Value::as_i64)),
    );

    if !page.get("more").and_then(Value::as_bool).unwrap_or(false) || after.is_none() {
      return Ok(positions);
    }
  }
}

/// The item changed as `change` names, read first; its lines as it now stands.
pub async fn change(service: &Service, item: &Value, change: &Change) -> Result<Vec<String>, Refused> {
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let body = change.body(service, item).await?;

  if body.is_empty() {
    return Err(Refused::unanswered("the change names nothing; nothing was changed"));
  }

  let changed = patch(service, &format!("/items/{id}"), &Value::Object(body)).await?;

  Ok(item_lines(&changed))
}

/// An item changed as lines: its number, state and title, its place, why it is held and why its notices are off,
/// and what the change did to the work running on it.
pub fn item_lines(item: &Value) -> Vec<String> {
  let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default();
  let number = |key: &str| item.get(key).and_then(Value::as_i64).unwrap_or(0);
  let mut line = format!(
    "#{} [{}] {} · queue {} · priority {} · position {}",
    number("id"),
    text("state"),
    text("title"),
    text("queueName"),
    number("priority"),
    number("position"),
  );

  if let Some(into) = item.get("mergedInto").and_then(Value::as_i64) {
    line.push_str(&format!(" · merged into #{into}"));
  }

  let mut lines = vec![line];
  let said = |key: &str| item.get(key).and_then(|kept| kept.get("reason")).and_then(Value::as_str);

  lines.extend(hold_lines(item));

  if let Some(reason) = said("noticesOff") {
    lines.push(format!("notices off: {reason}"));
  }

  if item.get("runningWork").and_then(Value::as_str) == Some("run-to-end") {
    lines.push(
      "The job that leased it is not stopped: its run goes on to its end, and the change holds from the item's next \
       lease."
        .to_owned(),
    );
  }

  lines
}

/// Why an item is held and what its hold waits for, where it is held: `held: <reason>`, then `waits for:` and each
/// item waited on with its moment and how the wait stands.
pub fn hold_lines(item: &Value) -> Vec<String> {
  let Some(hold) = item.get("hold").filter(|hold| hold.is_object()) else {
    return Vec::new();
  };
  let mut lines = Vec::new();

  if let Some(reason) = hold.get("reason").and_then(Value::as_str) {
    lines.push(format!("held: {reason}"));
  }

  let waits: Vec<String> = hold
    .get("waitsFor")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .map(|wait| {
      let item = wait.get("item").and_then(Value::as_i64).unwrap_or(0);
      let until = wait.get("until").and_then(Value::as_str).unwrap_or_default();
      let outcome = wait.get("outcome").and_then(Value::as_str).unwrap_or("waiting");

      format!("#{item} {until} ({outcome})")
    })
    .collect();

  if !waits.is_empty() {
    lines.push(format!("waits for: {}", waits.join(" · ")));
  }

  lines
}

/// One note of an item taken back.
pub async fn remove_note(service: &Service, item: i64, note: i64) -> Result<Vec<String>, Refused> {
  delete(service, &format!("/items/{item}/notes/{note}")).await?;

  Ok(vec![format!("Took note {note} of item #{item} back.")])
}
