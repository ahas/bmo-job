//! Items: one piece of work each, its place in a queue, its approvals and its state (docs/api.md, "Items").

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::fields::{Labels, Unread, present};
use crate::rewrites::{ConversationEntry, ConversationPiece};

wire_enum! {
  /// Where an item stands in its life.
  ItemState {
    Draft = "draft",
    Open = "open",
    Leased = "leased",
    Held = "held",
    Done = "done",
    Dropped = "dropped",
    Merged = "merged",
  }
}

impl ItemState {
  /// Whether the item has ended: done, dropped or merged, from which it never moves.
  pub fn is_final(self) -> bool {
    matches!(self, Self::Done | Self::Dropped | Self::Merged)
  }
}

wire_enum! {
  /// What an approval counts as, fixed when it is given by whom the call acts for.
  ApprovalKind {
    /// Given for a person who holds editor on the item in the account service; it opens a draft.
    Approval = "approval",
    /// Given for the platform, by a call naming no person; it is recorded and moves nothing.
    Recommendation = "recommendation",
  }
}

/// One approval given to an item: what it counts as, the caller the request's token named, the person it acted
/// for, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
  /// `approval` where the call acted for a person who holds editor on the item, which opens a draft;
  /// `recommendation` where it acted for the platform.
  pub kind: ApprovalKind,
  /// The caller the request's token named; null for the shared token or an approval recorded with no caller.
  pub caller_name: Option<String>,
  /// The account of the person the call acted for; null where it acted for the platform.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
  /// Epoch milliseconds.
  pub at: i64,
}

/// An approval as a change gives it: when, which is the time of the change where left out. Who gives it is the
/// caller the request's token names, never a field of the body.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalGiven {
  /// Epoch milliseconds.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub at: Option<i64>,
  /// A name a body may carry beside the time, read and dropped: it names nobody.
  #[serde(default, rename = "actorName", skip_serializing)]
  #[schemars(skip)]
  typed_name: Unread,
}

impl ApprovalGiven {
  /// An approval given at `at`, or at the time of the change where it is none.
  pub fn at(at: Option<i64>) -> Self {
    Self {
      at,
      typed_name: Unread,
    }
  }
}

/// Why an item is held, kept from the change that held it until it moves out of `held`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemHold {
  /// The reason the change that held it carried.
  pub reason: String,
  /// The caller the request's token named; null for the shared token.
  pub caller_name: Option<String>,
  /// Epoch milliseconds.
  pub at: i64,
  /// What the hold waits for, each item and the moment it waits on; empty where it waits on no item (docs/api.md,
  /// Items, "What a hold waits for").
  #[serde(default)]
  pub waits_for: Vec<HoldWait>,
}

wire_enum! {
  /// The moment of another item a hold waits on.
  HoldUntil {
    /// The item moves to `done`.
    Done = "done",
    /// The item is `done` and no entry of its close record stands: nothing of its work waits to go live.
    Live = "live",
  }
}

wire_enum! {
  /// How a wait of a hold ended.
  WaitOutcome {
    /// The item reached the moment waited on.
    Met = "met",
    /// The item ended `dropped` or `merged`, so the moment waited on cannot come.
    Unreachable = "unreachable",
  }
}

/// One item a hold waits on: the moment waited for, and how and when the wait ended once it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HoldWait {
  /// The item waited on.
  pub item: i64,
  pub until: HoldUntil,
  /// How the wait ended; null while it waits.
  #[serde(default)]
  pub outcome: Option<WaitOutcome>,
  /// When the wait ended, epoch milliseconds; null while it waits.
  #[serde(default)]
  pub ended_at: Option<i64>,
}

/// One item a hold is to wait on, as a change gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoldWaitGiven {
  pub item: i64,
  pub until: HoldUntil,
}

/// Why notices of an item are switched off, kept until a change switches them on again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticesOff {
  /// The reason the change that switched them off carried.
  pub reason: String,
  /// The caller the request's token named; null for the shared token.
  pub caller_name: Option<String>,
  /// Epoch milliseconds.
  pub at: i64,
}

/// Notices of an item switched off as a change gives it: the reason alone. Who switched them off is the caller
/// the request's token names, and when is the time of the change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NoticesOffGiven {
  pub reason: String,
}

wire_enum! {
  /// Where one repository's close on an item stands (docs/api.md, "Where its closes stand"). Each phase says a
  /// fact, and an entry reaches a phase only from the one before it.
  ClosePhase {
    /// The commit an examination of the work passed, which is the commit permitted to merge.
    Open = "open",
    /// A close under way with its checks.
    Testing = "testing",
    /// A commit that stands on the repository's main and waits for its batch deployment.
    WaitingBatch = "waiting-batch",
  }
}

/// One repository's entry of an item's close record: where its close stands and which commit it stands at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Close {
  /// The repository the entry is of, by the name its own declaration gives; null for an item closed in one
  /// repository that names none.
  pub repository: Option<String>,
  pub phase: ClosePhase,
  /// The commit the entry stands at: the one permitted, checked, or left on main.
  #[serde(default)]
  pub commit: Option<String>,
}

/// One move of a repository's close, as the item's close record is moved: `phase` null takes the entry back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseMove {
  /// The repository the move is of, as the entry names it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub repository: Option<String>,
  pub phase: Option<ClosePhase>,
  /// The commit the moved entry stands at. Left out where the phase names none.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub commit: Option<String>,
}

/// The moves of an item's closes, one entry per repository, in the order the change goes live.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClosesMove {
  pub closes: Vec<CloseMove>,
}

/// An item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(
  description = "One piece of work. States and moves: draft to open (an approval of the kind approval), open or held to draft \
                 (the approval withdrawn), open to leased (a lease), \
                 leased to open (the lease given back or run out), open or leased to held and held to open, \
                 leased to done, and any state but done, dropped and merged to dropped or merged."
)]
pub struct Item {
  pub id: i64,
  pub title: String,
  /// What the work is, as the caller wrote it. The one text of an item raised before the three below were
  /// fields, kept and answered as it was written; empty on an item raised after.
  pub brief: String,
  /// What stands around the work, in the language the asker used; null where the item has none (docs/api.md,
  /// Items, "Its three texts").
  #[serde(default)]
  pub background: Option<String>,
  /// What the work is to reach; null only on an item raised before the three were fields, whose text is its
  /// `brief`.
  #[serde(default)]
  pub goal: Option<String>,
  /// What was found of the work before the item was raised, as far as whoever raised it looked: a fault's cause,
  /// the place, what it was checked against; null where nothing was. The work starts from it rather than finding
  /// it again (docs/api.md, Items, "Its texts").
  #[serde(default)]
  pub found: Option<String>,
  /// The words the item was asked in, copied as they were said, each with who wrote it and when, in the order
  /// they were given.
  #[serde(default)]
  pub conversation: Vec<ConversationEntry>,
  pub state: ItemState,
  pub queue_name: String,
  pub position: i64,
  pub priority: i64,
  pub assignee_name: Option<String>,
  pub requester_name: Option<String>,
  pub scope: Option<String>,
  /// The id bound to the item's scope, read and never written with the item; null where none is bound
  /// (docs/api.md, "Scopes").
  #[serde(default)]
  pub room_id: Option<i64>,
  /// The caller's own metadata.
  pub labels: Labels,
  pub approvals: Vec<Approval>,
  /// How many times its work was sent back: the `rejection` entries of its review, read and never written.
  #[serde(default)]
  pub rejections: i64,
  /// Where its closes stand, one entry per repository its work was closed in, in the order the change goes
  /// live; empty while nothing of it is merged, permitted, or waiting to go live. Moved by the closes route
  /// alone, never by a change of the item (docs/api.md, "Where its closes stand").
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub close_record: Vec<Close>,
  pub merged_into: Option<i64>,
  /// The item this one was raised from, fixed when it is raised; null where there is none.
  pub raised_by: Option<i64>,
  /// The account whose person the item's work is for, fixed when it is raised: that person holds the item in the
  /// account service, and its questions and notices go to that account. Null where the work is the platform's own
  /// (docs/api.md, "Access").
  #[serde(default)]
  pub account: Option<i64>,
  pub lease_id: Option<i64>,
  /// Why it is held, while it is; null otherwise.
  #[serde(default)]
  pub hold: Option<ItemHold>,
  /// Why notices of it are switched off, while they are; null while they are on. What a notice is is the
  /// caller's to decide.
  #[serde(default)]
  pub notices_off: Option<NoticesOff>,
  /// Epoch milliseconds.
  pub created_at: i64,
  /// Epoch milliseconds.
  pub changed_at: i64,
  /// Epoch milliseconds.
  pub ended_at: Option<i64>,
  /// On a change of an item that stood leased, what the change does to the work its lease stands for:
  /// `run-to-end`, the work going on to its end and the change holding from the next lease. Absent on every
  /// other answer and read.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub running_work: Option<crate::RunningWork>,
}

/// An item raised. Its own words are three: `conversation`, `background` and `goal`; only the goal is required,
/// and a raise naming a `brief` is refused, since nothing writes one any more (docs/api.md, Items,
/// "Its three texts").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewItem {
  pub title: String,
  /// What the work is to reach, in the language the asker used.
  pub goal: String,
  /// What stands around the work; left out, the item has no background.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub background: Option<String>,
  /// What was found of the work before it was raised, as far as whoever raises it looked: a fault's cause, the
  /// place, what it was checked against. The work starts from it; left out, nothing was.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub found: Option<String>,
  /// The words the item was asked in, in the order they were said.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub conversation: Vec<ConversationPiece>,
  /// The one text of an item raised before the three were fields. Named on a raise it is refused with the goal's
  /// name, since nothing writes a brief; the document carries it nowhere, so a typed caller files a goal.
  #[serde(
    default,
    deserialize_with = "present",
    skip_serializing,
    skip_serializing_if = "Option::is_none"
  )]
  #[schemars(skip)]
  pub brief: Option<Option<String>>,
  pub queue_name: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub priority: Option<i64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub assignee_name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub requester_name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub scope: Option<String>,
  /// The caller's own metadata.
  #[serde(default, skip_serializing_if = "Labels::is_empty")]
  pub labels: Labels,
  /// The standing item this one is raised from. Left out, it is the item of the one lease the caller the token
  /// names holds, where that caller holds exactly one, and none otherwise.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub raised_by: Option<i64>,
  /// The account whose person the work is for. Left out, it is the person the call acts for, else the account of
  /// the item it is raised from, else none: the platform's own work. A person naming another account than their
  /// own needs editor on the service (docs/api.md, "Access").
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account: Option<i64>,
}

/// An item as `item.created` and `item.changed` tell it: the item as a GET answers it, the state it left and who
/// changed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemEvent {
  #[serde(flatten)]
  pub item: Item,
  /// The state the item stood in before the change; null where its state did not move, and on a raise.
  pub previous_state: Option<ItemState>,
  /// The caller the request's token named; null for the shared token, and `bmo-job` for the service's own
  /// sweep.
  pub changed_by: Option<String>,
}

/// A change of an item, as a merge patch: a field left out stays, a nullable field set to null is cleared.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemChange {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<ItemState>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub approval: Option<ApprovalGiven>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub merged_into: Option<i64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub title: Option<String>,
  /// An older item's one text (docs/api.md, Items, "Its three texts"), which a change still mends.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub brief: Option<String>,
  /// An item's own background, which no change writes. Named here it is refused with the rewrite's route; the
  /// document carries it nowhere, so a typed caller rewrites.
  #[serde(
    default,
    deserialize_with = "present",
    skip_serializing,
    skip_serializing_if = "Option::is_none"
  )]
  #[schemars(skip)]
  pub background: Option<Option<String>>,
  /// An item's own goal, refused on a change as its background is.
  #[serde(
    default,
    deserialize_with = "present",
    skip_serializing,
    skip_serializing_if = "Option::is_none"
  )]
  #[schemars(skip)]
  pub goal: Option<Option<String>>,
  /// An item's conversation, refused on a change as its background is.
  #[serde(
    default,
    deserialize_with = "present",
    skip_serializing,
    skip_serializing_if = "Option::is_none"
  )]
  #[schemars(skip)]
  pub conversation: Option<Option<Vec<ConversationPiece>>>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub queue_name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub priority: Option<i64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub position: Option<i64>,
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub assignee_name: Option<Option<String>>,
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub requester_name: Option<Option<String>>,
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub scope: Option<Option<String>>,
  /// The caller's own metadata, replaced whole.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub labels: Option<Labels>,
  /// Why the item is held: required with a state that moves it to held, and taken with nothing else.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
  /// What the hold waits for: taken with a move to held, or on an item standing held, where it replaces what the
  /// hold waited for; an empty list waits on no item.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub waits_for: Option<Vec<HoldWaitGiven>>,
  /// Marks the hold as given on a direct instruction: taken with a move to held, or on an item standing held,
  /// where false takes the mark off. The mark falls off when the item leaves held.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub held_by_owner: Option<bool>,
  /// Switches notices of the item off with a reason, or on again with null.
  #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
  pub notices_off: Option<Option<NoticesOffGiven>>,
}

/// The filters of the item list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemQuery {
  /// One state, or several comma-separated.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub state: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub queue_name: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub assignee_name: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub scope: Option<String>,
  /// A label's key, or its key and value as `key=value`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub label: Option<String>,
  /// The phases an entry of the close record may stand at, comma-separated. An item is listed where any one of
  /// its entries stands at any one of them.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub close: Option<String>,
  /// Item keys, comma-separated.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub ids: Option<String>,
  /// The key of the item the items were raised from.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub raised_by: Option<i64>,
  /// The keys of items, comma-separated: the items merged into any one of them are listed.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub merged_into: Option<String>,
  /// Words found in the title, the brief or the goal, in any case.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub q: Option<String>,
  /// The key of the last item read; the page continues past its place in queue order.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub after: Option<i64>,
  /// How many items at most, 50 where left out and at most 500.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub limit: Option<i64>,
}

/// The filters and the page of the ended items.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndedItemsQuery {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub queue_name: Option<String>,
  /// A label's key, or its key and value as `key=value`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub label: Option<String>,
  /// False leaves out the items whose scope is written `<service>:<id>`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub service_scoped: Option<bool>,
  /// The label key the items are grouped by.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub by: Option<String>,
  /// The groups there are, comma-separated; a value of `by` that is none of them counts under "". Left out, the
  /// items are one group, "", which is open.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub groups: Option<String>,
  /// The groups unfolded, comma-separated, an empty part naming the group ""; left out, every group is folded.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub open: Option<String>,
  /// How many items at most each unfolded group answers, 50 where left out and at most 500.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub limit: Option<i64>,
  /// Item keys, comma-separated: each of them that is done is answered, folded or past the limit.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub keep: Option<String>,
}

/// One list of ended items: the items paged, highest key first, and how many the list holds under each group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EndedList {
  pub items: Vec<Item>,
  pub under: std::collections::BTreeMap<String, i64>,
}

/// The ended items: those done, those dropped, and the merged ones still carried.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EndedItems {
  /// The items done, and the merged ones whose carrier is done, is dropped or cannot be followed.
  pub done: EndedList,
  pub dropped: EndedList,
  /// The merged items whose carrier has not ended, all of them, in queue order.
  pub carried: Vec<Item>,
}

/// Several items' labels changed at once: the items by their numbers, and a merge of label keys, a key given a value
/// set to it and a key given null taken off, every other key standing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemsRelabel {
  pub ids: Vec<i64>,
  pub labels: std::collections::BTreeMap<String, Option<String>>,
}

/// What a change of several items' labels came to: the items changed, as they now stand, and each item refused,
/// in the refusal its own change would have been refused in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemsRelabeled {
  pub changed: Vec<Item>,
  pub refused: Vec<ItemRefused>,
}

/// One item a change of several left as it stood, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemRefused {
  pub item_id: i64,
  pub code: String,
  pub error: String,
  /// Who may make the change refused; left out where the refusal names nobody.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub who_may: Option<String>,
  /// The step the caller takes instead; left out where there is none.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub next: Option<String>,
}
