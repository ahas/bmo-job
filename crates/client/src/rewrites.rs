//! An item's own texts and their rewrites (docs/api.md, "Items", "Its three texts"): the conversation the item
//! was asked in, the background and the goal that stand now, the one act that writes them, and the words a
//! rewrite took out of the item.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One message of an item's conversation, as the item answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConversationEntry {
  /// The number the conversation gives the message, as its filer read it; null where the filer named none. The
  /// service keeps it as its filer's data and applies none.
  #[serde(default)]
  pub message_id: Option<i64>,
  /// Who wrote it.
  pub speaker_name: String,
  /// Epoch milliseconds, the time of the write where the filer named none.
  pub at: i64,
  /// The words, as they were said.
  pub text: String,
}

/// One message added to an item's conversation, as a caller gives it: the entry with its time left to the write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConversationPiece {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub message_id: Option<i64>,
  pub speaker_name: String,
  /// Epoch milliseconds; the time of the write where left out.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub at: Option<i64>,
  pub text: String,
}

impl ConversationPiece {
  /// The entry as it stands once written at `now`.
  pub fn entry(self, now: i64) -> ConversationEntry {
    ConversationEntry {
      message_id: self.message_id,
      speaker_name: self.speaker_name,
      at: self.at.unwrap_or(now),
      text: self.text,
    }
  }
}

/// The words a rewrite took out of an item: the background and goal as they stood, and who superseded them. A
/// rewrite answers them at their own route and on no read a job is launched from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rewrite {
  pub id: i64,
  pub item_id: i64,
  pub background: String,
  pub goal: String,
  /// What was found, as it stood; empty where the item held none.
  #[serde(default)]
  pub found: String,
  /// Who wrote the rewrite that superseded them.
  pub actor_name: String,
  /// Epoch milliseconds.
  pub at: i64,
}

/// The entries a rewrite takes out of an item's conversation: those carrying this number, said at `at` where it is
/// named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConversationRemoval {
  pub message_id: i64,
  /// Epoch milliseconds, the entry's `at`; needed where entries of different times carry the number.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub at: Option<i64>,
}

/// A rewrite of an item: its new texts, what was found, and the conversation entries it takes out and adds, written
/// in one act. At least one of `background`, `goal`, `found`, `conversation` and `removing` is required.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemRewrite {
  /// Who writes it, kept on the rewrite the words go into.
  pub actor_name: String,
  /// The item's background as it now stands; left out, the one that stood stands.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub background: Option<String>,
  /// The item's goal as it now stands; left out, the one that stood stands.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub goal: Option<String>,
  /// What was found of the work as it now stands; left out, what stood stands.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub found: Option<String>,
  /// The pieces added behind the conversation that stood, in the order they were said.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub conversation: Vec<ConversationPiece>,
  /// The entries taken out of the conversation that stood, before `conversation` is added behind it.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub removing: Vec<ConversationRemoval>,
}
