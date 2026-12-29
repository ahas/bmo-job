//! Goals: what items are grouped under (docs/api.md, "Goals").

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::fields::{Labels, present};
use crate::items::ItemState;

wire_enum! {
  /// Where a goal stands.
  GoalState {
    Planned = "planned",
    Active = "active",
    Done = "done",
  }
}

/// A goal as the service answers it. It stands in one list: a scope's or an account's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
  pub id: String,
  /// The scope whose list it stands in; null for an account's.
  pub scope: Option<String>,
  /// The account whose list it stands in; null for a scope's.
  pub account: Option<i64>,
  pub title: String,
  pub why: String,
  pub due_at: Option<i64>,
  pub state: GoalState,
  /// Its place in the list, from lowest.
  pub position: f64,
  /// The repositories it concerns; empty means all of them.
  pub repositories: Vec<String>,
  /// The name the caller gave of who set it.
  pub set_by: String,
  pub set_at: i64,
  pub changed_at: i64,
  pub progress: GoalProgress,
  /// The items of the list naming it, where the call asks for them.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub items: Option<Vec<GoalItem>>,
}

/// How far the items of a goal have gone: those done, over those neither dropped nor merged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GoalProgress {
  pub done: i64,
  pub total: i64,
}

/// An item of a goal's list naming it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GoalItem {
  pub id: i64,
  pub title: String,
  pub state: ItemState,
  pub labels: Labels,
}

/// The filters of the goal list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GoalQuery {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub scope: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub state: Option<GoalState>,
  /// Answers each goal with the items naming it.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub items: Option<bool>,
}

/// What a reading of one goal asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GoalRead {
  /// Answers the goal with the items naming it.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub items: Option<bool>,
}

/// A new goal, which stands `planned`. It names a scope or an account, or neither where the call is made for a
/// person, whose list it then joins.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewGoal {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub scope: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
  /// 1 to 200 characters.
  pub title: String,
  /// At most 1000 characters.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub why: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub due_at: Option<i64>,
  /// Left out, it takes the place after the list's last.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub position: Option<f64>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub repositories: Vec<String>,
  /// Left out, the caller's name.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub set_by: Option<String>,
}

/// A change to a goal; a field left out stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GoalChange {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub title: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub why: Option<String>,
  /// Null takes the due time off.
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub due_at: Option<Option<i64>>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<GoalState>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub position: Option<f64>,
  /// The whole new choice; null or empty means all of them.
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub repositories: Option<Option<Vec<String>>>,
}

/// A goal written whole under an id and times of the caller's, as one carried over from elsewhere. It names a
/// scope or an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GoalWhole {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub scope: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
  pub title: String,
  pub why: String,
  pub due_at: Option<i64>,
  pub state: GoalState,
  pub position: f64,
  pub repositories: Vec<String>,
  pub set_by: String,
  pub set_at: i64,
  pub changed_at: i64,
}

/// A move of several items to one goal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GoalMoves {
  /// 1 to 200 items, each once.
  pub ids: Vec<i64>,
  /// A goal's id, `none` for items found to fit no goal, or null to take them off every goal. It may not be left
  /// out.
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub goal: Option<Option<String>>,
  /// Whether a person decided the move; only such a move changes a place a person decided.
  #[serde(default)]
  pub by_person: bool,
}

/// The list whose unsorted items are asked for: a scope's or an account's, the person's own where a call made for
/// one names neither.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnsortedQuery {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub scope: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
  /// The states to answer, comma-separated; every state where left out.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub state: Option<String>,
}

/// An item of a list standing under no goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnsortedItem {
  pub id: i64,
  pub title: String,
  pub state: ItemState,
  pub assignee_name: Option<String>,
}
