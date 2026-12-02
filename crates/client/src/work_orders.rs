//! Work orders and their tasks (docs/api.md, "Work orders and tasks").

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::fields::present;

wire_enum! {
  /// Where a work order stands.
  WorkOrderState {
    Draft = "draft",
    Saved = "saved",
    Running = "running",
    Done = "done",
  }
}

impl WorkOrderState {
  /// Whether a work order may move from this state to `to`.
  pub fn may_move_to(self, to: Self) -> bool {
    use WorkOrderState::*;
    matches!(
      (self, to),
      (Draft, Saved)
        | (Saved, Draft)
        | (Saved, Running)
        | (Running, Saved)
        | (Running, Done)
        | (Done, Running)
    )
  }
}

wire_enum! {
  /// Where a task stands.
  TaskState {
    Waiting = "waiting",
    Current = "current",
    Done = "done",
    Skipped = "skipped",
  }
}

/// What `examined` is where a step says nothing of it.
fn examined_stands() -> bool {
  true
}

/// One step of a plan: its words, the one repository its work changes, and whether the supervisor examines the
/// work as the step ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
  pub title: String,
  /// The one repository the step changes, or null where it changes none.
  #[serde(default)]
  pub repository: Option<String>,
  /// Whether the supervisor examines the work as this step ends.
  #[serde(default = "examined_stands")]
  pub examined: bool,
}

/// A step as a plan is written with it: the line of the plan alone, which is a step changing no repository of its
/// own and examined as it ends, or the step whole (docs/api.md, "Work orders and tasks").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum GivenStep {
  Words(String),
  Work(Step),
}

impl GivenStep {
  /// The step's words, whichever way it was written.
  pub fn title(&self) -> &str {
    match self {
      Self::Words(words) => words,
      Self::Work(step) => &step.title,
    }
  }

  /// The step whole, the line alone standing for no repository and an examination.
  pub fn step(&self) -> Step {
    match self {
      Self::Words(words) => Step {
        title: words.clone(),
        repository: None,
        examined: true,
      },
      Self::Work(step) => step.clone(),
    }
  }
}

impl From<&str> for GivenStep {
  fn from(words: &str) -> Self {
    Self::Words(words.to_owned())
  }
}

/// An item's work order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkOrder {
  pub item_id: i64,
  pub purpose: String,
  pub directive: String,
  /// The plan's steps by their titles, in order; the step at place n is the task of stage n. What a step
  /// carries besides its title is answered on its task.
  pub steps: Vec<String>,
  /// Whether the plan is finished with: false stands that it holds all of its steps, true that more are still to
  /// be written after the last one.
  #[serde(default)]
  pub open: bool,
  /// The stage of the first step that works on the live system, or null where no step does. Whoever runs the
  /// stages holds every stage from it back until the item has nothing left waiting to go live (docs/api.md,
  /// "Work orders and tasks").
  #[serde(default)]
  pub live_stage: Option<i64>,
  pub state: WorkOrderState,
  /// Epoch milliseconds.
  pub changed_at: i64,
}

/// A work order saved whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkOrderBody {
  pub purpose: String,
  pub directive: String,
  pub steps: Vec<GivenStep>,
  /// Whether the plan is finished with; false where left out.
  #[serde(default)]
  pub open: bool,
  /// The standing state where left out, or draft for a new work order.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<WorkOrderState>,
  /// The first stage that works on the live system, where one does.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub live_stage: Option<i64>,
}

/// A change of a work order, as a merge patch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkOrderChange {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<WorkOrderState>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub purpose: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub directive: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub steps: Option<Vec<GivenStep>>,
  /// Whether the plan is finished with: left out it stands.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub open: Option<bool>,
  /// The first stage that works on the live system: left out it stands, set to null it is cleared. It changes
  /// while the item is leased, where a change of `steps` would not.
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub live_stage: Option<Option<i64>>,
}

/// A task of a work order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Task {
  pub id: i64,
  pub item_id: i64,
  pub stage: i64,
  pub title: String,
  /// The one repository the step's work changes, or null where it changes none.
  pub repository: Option<String>,
  /// Whether the supervisor examines the work as this step ends.
  pub examined: bool,
  pub state: TaskState,
  pub assignee_name: Option<String>,
  /// The other item's work the step waits on; null where it waits on none.
  pub after: Option<TaskAfter>,
  /// Epoch milliseconds.
  pub changed_at: i64,
}

/// The work a step waits on: it is not to be started before the item's commit stands on the main branch of the
/// repository, or the item has ended. The service keeps it and judges nothing by it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAfter {
  pub item_id: i64,
  pub repository: String,
}

/// One step added behind a work order's plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewStep {
  pub title: String,
  /// The one repository the step's work changes, or null where it changes none.
  #[serde(default)]
  pub repository: Option<String>,
  /// Whether the supervisor examines the work as this step ends.
  #[serde(default = "examined_stands")]
  pub examined: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub after: Option<TaskAfter>,
  /// The title of the work already under way, the first step of the work order made where the item has none;
  /// not read where one stands.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub standing: Option<String>,
}

impl Default for NewStep {
  /// A step of no words, changing no repository, examined as it ends, waiting on nothing.
  fn default() -> Self {
    Self {
      title: String::new(),
      repository: None,
      examined: true,
      after: None,
      standing: None,
    }
  }
}

/// A move of a task, as a merge patch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskChange {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<TaskState>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub stage: Option<i64>,
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub assignee_name: Option<Option<String>>,
  /// The work the step waits on; null clears it.
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub after: Option<Option<TaskAfter>>,
}

/// The filters of the task list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskQuery {
  /// The stage under way alone: the lowest stage holding a task waiting or current.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub current: Option<bool>,
  /// The key of the last task read; the page continues past its place.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub after: Option<i64>,
  /// How many tasks at most, 50 where left out and at most 500.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub limit: Option<i64>,
}
