//! The error shape and every code the service answers in it (docs/api.md, "Access").

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A refusal or failure: a code for a machine, one English sentence for a person, and where there is one to say,
/// who may do what was refused and the step the caller takes instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "Error")]
pub struct ErrorBody {
  pub code: String,
  pub error: String,
  /// Who may do what was refused; left out where the refusal names nobody.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub who_may: Option<String>,
  /// The step the caller takes instead; left out where there is none.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub next: Option<String>,
}

/// Every code the service answers, each with the status it is answered at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Code {
  BadRequest,
  Unauthorized,
  NoRoute,
  NotFound,
  Conflict,
  ItemFrozen,
  Gone,
  UnknownItem,
  NotAChoice,
  NoChoices,
  NoRecommendation,
  QueueNotOpen,
  NotTheAddressee,
  LabelValueUnknown,
  UnknownGoal,
  NotInGoal,
  GoalDone,
  PlacedByPerson,
  UnknownTag,
  DuplicateTag,
  ReasonRequired,
  ReasonWithoutHold,
  StandingRequired,
  RecordKept,
  CloseOrdered,
  CloseSupervisor,
  Forbidden,
  AccessUnchecked,
  Failed,
}

impl Code {
  /// The code as the body carries it.
  pub fn as_str(self) -> &'static str {
    match self {
      Self::BadRequest => "bad-request",
      Self::Unauthorized => "unauthorized",
      Self::NoRoute => "no-route",
      Self::NotFound => "not-found",
      Self::Conflict => "conflict",
      Self::ItemFrozen => "item-frozen",
      Self::Gone => "gone",
      Self::UnknownItem => "unknown-item",
      Self::NotAChoice => "not-a-choice",
      Self::NoChoices => "no-choices",
      Self::NoRecommendation => "no-recommendation",
      Self::QueueNotOpen => "queue-not-open",
      Self::NotTheAddressee => "not-the-addressee",
      Self::LabelValueUnknown => "label_value_unknown",
      Self::UnknownGoal => "unknown-goal",
      Self::NotInGoal => "not-in-goal",
      Self::GoalDone => "goal-done",
      Self::PlacedByPerson => "placed-by-person",
      Self::UnknownTag => "unknown-tag",
      Self::DuplicateTag => "duplicate-tag",
      Self::ReasonRequired => "reason_required",
      Self::ReasonWithoutHold => "reason_without_hold",
      Self::StandingRequired => "standing_required",
      Self::RecordKept => "record-kept",
      Self::CloseOrdered => "close-ordered",
      Self::CloseSupervisor => "close-supervisor",
      Self::Forbidden => "forbidden",
      Self::AccessUnchecked => "access-unchecked",
      Self::Failed => "failed",
    }
  }

  /// The status the code is answered at.
  pub fn status(self) -> u16 {
    match self {
      Self::BadRequest | Self::ReasonRequired | Self::ReasonWithoutHold => 400,
      Self::Unauthorized => 401,
      Self::NotTheAddressee | Self::CloseSupervisor | Self::Forbidden => 403,
      Self::NoRoute | Self::NotFound => 404,
      Self::Conflict | Self::ItemFrozen | Self::CloseOrdered | Self::PlacedByPerson => 409,
      Self::Gone => 410,
      Self::UnknownItem
      | Self::NotAChoice
      | Self::NoChoices
      | Self::NoRecommendation
      | Self::QueueNotOpen
      | Self::LabelValueUnknown
      | Self::UnknownGoal
      | Self::NotInGoal
      | Self::GoalDone
      | Self::UnknownTag
      | Self::DuplicateTag
      | Self::StandingRequired
      | Self::RecordKept => 422,
      Self::Failed => 500,
      Self::AccessUnchecked => 503,
    }
  }
}
