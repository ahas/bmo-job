//! Queues: where items wait, paused or open, and the holds on them (docs/api.md, "Queues").

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

wire_enum! {
  /// Whether a queue gives leases.
  QueueState {
    Open = "open",
    Paused = "paused",
  }
}

/// A hold on a queue: while it stands, the queue gives no lease.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
  /// The hold's key within its queue, given by the service as it is written: a number the queue never gave a hold
  /// before.
  pub id: i64,
  pub reason: String,
  pub actor_name: String,
  /// Epoch milliseconds after which the hold no longer stands, or null for one that stands until released.
  #[serde(default)]
  pub until: Option<i64>,
}

/// A hold as a caller adds it: the service gives it its key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewHold {
  pub reason: String,
  pub actor_name: String,
  /// Epoch milliseconds after which the hold no longer stands, or null for one that stands until released.
  #[serde(default)]
  pub until: Option<i64>,
}

/// A hold as a whole replacement of a queue's holds gives it: with the key of a hold the queue carries, that hold
/// is kept under it; with none, or one the queue does not carry, the service gives it a new key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplacedHold {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub id: Option<i64>,
  pub reason: String,
  pub actor_name: String,
  /// Epoch milliseconds after which the hold no longer stands, or null for one that stands until released.
  #[serde(default)]
  pub until: Option<i64>,
}

/// A queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
  pub name: String,
  pub state: QueueState,
  pub holds: Vec<Hold>,
  pub open_count: i64,
  pub leased_count: i64,
  /// Epoch milliseconds.
  pub changed_at: i64,
  /// On a change of a queue an item of which stands leased, what the change does to that work: `run-to-end`,
  /// the leases standing and only the next lease waiting. Absent on every other answer and read.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub running_work: Option<crate::RunningWork>,
}

/// The cursor of the queue list, which is in name order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueueQuery {
  /// The name of the last queue read; the page continues past it.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub after: Option<String>,
  /// How many queues at most, 50 where left out and at most 500.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub limit: Option<i64>,
}

/// A change of a queue, as a merge patch: its state, and its holds replaced whole, a hold given with the key of one
/// the queue carries keeping it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueueChange {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<QueueState>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub holds: Option<Vec<ReplacedHold>>,
}
