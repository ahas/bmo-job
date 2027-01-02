//! Tags: the marks a person keeps to sort the items of their own list by (docs/api.md, "Tags").

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

wire_enum! {
  /// The colour a tag is shown in.
  TagColor {
    Red = "red",
    Orange = "orange",
    Amber = "amber",
    Emerald = "emerald",
    Teal = "teal",
    Sky = "sky",
    Violet = "violet",
    Pink = "pink",
  }
}

/// A tag as the service answers it. It stands in one account's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
  pub id: String,
  pub account: i64,
  pub name: String,
  pub description: String,
  pub color: TagColor,
  /// Its place in the list, from lowest.
  pub position: f64,
}

/// The filter of the tag list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TagQuery {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
}

/// A new tag. It names an account, or none where the call is made for a person, whose list it then joins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewTag {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
  /// 1 to 40 characters, one in its list whatever its case.
  pub name: String,
  /// At most 500 characters.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub description: String,
  pub color: TagColor,
}

/// A change to a tag; a field left out stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TagChange {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub description: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub color: Option<TagColor>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub position: Option<f64>,
}
