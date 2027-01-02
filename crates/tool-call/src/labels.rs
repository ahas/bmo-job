//! Labels set on items through the job service's `PATCH /items`, a merge of label keys, which the queue tool's
//! `bmo/todo_set`, the reassignment and `bmo-job job set` share (bmo-job's `docs/tools.md`, 「The todo tool」).

use serde_json::{Map, Value, json};

use crate::{Refused, Service, get, item_named, patch};

/// The states an item waits in: not leased, not finished.
pub const WAITING_STATES: &str = "draft,open,held";

/// The most items one change names, as `PATCH /items` takes them.
pub const MOST: usize = 200;

/// The items a change of labels names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
  /// One item, by its number or title.
  One(String),
  /// Several items, by their numbers.
  Several(Vec<i64>),
  /// Every waiting item carrying a label, `key` or `key=value`.
  Waiting(String),
}

impl Named {
  /// The one way a call names its items, from the three it may use; none or more than one is refused.
  pub fn of(
    item: Option<String>,
    items: Option<Vec<i64>>,
    waiting: Option<String>,
  ) -> Result<Self, String> {
    let item = item.filter(|item| !item.trim().is_empty());
    let items = items.filter(|items| !items.is_empty());
    let waiting = waiting.filter(|waiting| !waiting.trim().is_empty());

    match (item, items, waiting) {
      (Some(item), None, None) => Ok(Self::One(item)),
      (None, Some(items), None) => Ok(Self::Several(items)),
      (None, None, Some(waiting)) => Ok(Self::Waiting(waiting.trim().to_owned())),
      _ => Err(
        "name one of item, items or waiting: one item by its number or title, several by their numbers, or every \
         waiting item carrying a label"
          .to_owned(),
      ),
    }
  }

  /// The numbers of the items named, read from the job service where they are named by a title or a label; a label
  /// carried by more waiting items than one change takes is refused whole, saying how many.
  pub async fn ids(&self, service: &Service) -> Result<Vec<i64>, Refused> {
    match self {
      Self::One(said) => {
        let item = item_named(service, said).await?;

        Ok(vec![item.get("id").and_then(Value::as_i64).unwrap_or(0)])
      }
      Self::Several(ids) => {
        if service.room.is_some() {
          for id in ids {
            item_named(service, &id.to_string()).await?;
          }
        }

        Ok(ids.clone())
      }
      Self::Waiting(label) => {
        let mut ids: Vec<i64> = Vec::new();
        let mut after = None;

        // Every page is read, so a label carried by more items than one call changes is said, never left silent.
        loop {
          let mut query = vec![
            ("state", WAITING_STATES.to_owned()),
            ("label", label.clone()),
            ("limit", MOST.to_string()),
          ];

          if let Some(last) = after {
            query.push(("after", i64::to_string(&last)));
          }

          let page = get(service, "/items", &query).await?;
          let read = page.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
          let id_of = |item: &Value| item.get("id").and_then(Value::as_i64);
          let more = page.get("more").and_then(Value::as_bool).unwrap_or(false);

          after = read.iter().filter_map(id_of).next_back();
          ids.extend(read.iter().filter(|item| service.reaches(item)).filter_map(id_of));

          if !more || after.is_none() {
            break;
          }
        }

        if ids.is_empty() {
          return Err(Refused::unanswered(format!(
            "no waiting item carries {label}: nothing was changed; read the queue with all states and name the items"
          )));
        }

        if ids.len() > MOST {
          return Err(Refused::unanswered(too_many(label, ids.len())));
        }

        Ok(ids)
      }
    }
  }
}

/// The refusal of a label more waiting items carry than one change takes: nothing is changed, and the next step.
pub fn too_many(label: &str, count: usize) -> String {
  format!(
    "{count} waiting items carry {label}, more than the {MOST} one change takes, so nothing was changed. Narrow the \
     label to fewer items, or name the items by their numbers, {MOST} at most a call"
  )
}

/// The keys a change sets and takes off, each a text or null; a change naming none, or a value of another kind, is
/// refused.
pub fn merge_of(labels: &Value) -> Result<Map<String, Value>, String> {
  let Some(keys) = labels.as_object().filter(|keys| !keys.is_empty()) else {
    return Err("labels names no key: give each key a value to set it, or null to take it off".to_owned());
  };

  for (key, value) in keys {
    if !(value.is_string() || value.is_null()) {
      return Err(format!("labels gives {key} {value}: a label is a text, or null to take it off"));
    }
  }

  Ok(keys.clone())
}

/// The labels of the items named merged with `labels` through `PATCH /items`: its answer, `changed` and `refused`.
pub async fn relabel(
  service: &Service,
  ids: &[i64],
  labels: &Map<String, Value>,
) -> Result<Value, Refused> {
  patch(service, "/items", &json!({ "ids": ids, "labels": labels })).await
}

/// The step that mends a refusal of one item's change, by the code it was refused with: who may act, and what to do.
pub fn next_step(code: &str) -> &'static str {
  match code {
    "item-frozen" => {
      "Nobody changes what a lease holds fixed while it stands. Where a job runs the item and the owner asked for \
       its work to move, move it with bmo/job_reassign (bmo job reassign from a shell); otherwise set it once the \
       lease has ended."
    }
    "record-kept" => {
      "Nobody changes asked-in, asked-messages or asked-by once the item is raised. Leave them as they stand and \
       change the other labels."
    }
    "label_value_unknown" => "Pass one of the values the sentence lists.",
    "not-found" => "Read the queue again and name an item it shows.",
    "conflict" => "Read the item and choose a change its state allows.",
    _ => "Read the item and fix what the sentence names.",
  }
}

/// An item's labels as one line, `key=value` each in key order.
pub fn labels_line(item: &Value) -> String {
  item
    .get("labels")
    .and_then(Value::as_object)
    .map(|labels| {
      labels
        .iter()
        .map(|(key, value)| format!("{key}={}", value.as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join(", ")
    })
    .unwrap_or_default()
}

/// One item changed as one line: its number, state and title, and its labels as they now stand.
pub fn changed_line(item: &Value) -> String {
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let state = item.get("state").and_then(Value::as_str).unwrap_or_default();
  let title = item.get("title").and_then(Value::as_str).unwrap_or_default();
  let labels = labels_line(item);

  if labels.is_empty() {
    format!("#{id} [{state}] {title} · no labels")
  } else {
    format!("#{id} [{state}] {title} · {labels}")
  }
}

/// One item refused as one line: its number, why, and the next step.
pub fn refused_line(refused: &Value) -> String {
  let id = refused.get("itemId").and_then(Value::as_i64).unwrap_or(0);
  let code = refused.get("code").and_then(Value::as_str).unwrap_or_default();
  let error = refused.get("error").and_then(Value::as_str).unwrap_or_default();

  format!("#{id} refused: {error} ({code}) Next: {}", next_step(code))
}
