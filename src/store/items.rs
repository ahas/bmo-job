//! Items: raised, read in queue order, and changed by the moves docs/api.md lists (docs/api.md, "Items").

use bmo_job_client::{
  Approval, ApprovalKind, ClosePhase, Code, EventKind, HoldWait, HoldWaitGiven, Item, ItemChange,
  ItemEvent, ItemHold, ItemQuery, ItemState, ItemsRelabel, ItemsRelabeled, Labels, NewItem, NewReport,
  NoticesOff, Page, ReportKind, RunningWork,
};
use serde::Deserialize;
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite};

use super::events::{EventKeys, emit};
use super::goal_rules::{Standing, inherit, inherited, pass_on, refuse_goal_label};
use super::goals::GoalList;
use super::hold_waits::{settle_waits_on, waits_given};
use super::label_values::{
  ASKED_LABELS, asked_label_kept, refuse_asked_change, refuse_unknown_label_values,
};
use super::leases::{end_standing_lease, held_lease_item, leased_withdrawal, refuse_frozen_change};
use super::queues::ensure_queue;
use super::reports::write_report;
use super::rewrites::{pieces_into, refuse_brief, refuse_text_change};
use super::tags::refuse_tag_label;
use super::{
  OWN_NAME, Store, Tx, filled, from_json, listed, page_limit, paged, queue_name, stored, to_json,
};
use crate::access::Caller;
use crate::refusal::Refusal;

pub(super) const ITEM_COLUMNS: &str = "id, title, brief, background, goal, found, conversation, state, queue_name, position, \
  priority, assignee_name, requester_name, scope, labels, approvals, close_record, merged_into, raised_by, \
  account, lease_id, created_at, changed_at, ended_at, hold_reason, hold_caller_name, hold_at, hold_waits, \
  notices_off_reason, notices_off_caller_name, notices_off_at, \
  (SELECT COUNT(*) FROM reviews WHERE reviews.item_id = items.id AND reviews.kind = 'rejection') AS rejections, \
  (SELECT room_id FROM scope_rooms WHERE scope_rooms.scope = items.scope) AS room_id";

/// An approval as the store holds it. One held with no kind reads as an approval of no caller (docs/api.md,
/// "Approvals").
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeldApproval {
  #[serde(default = "held_kind")]
  kind: ApprovalKind,
  #[serde(default)]
  caller_name: Option<String>,
  #[serde(default)]
  account: Option<i64>,
  at: i64,
}

fn held_kind() -> ApprovalKind {
  ApprovalKind::Approval
}

fn approvals_from(text: &str) -> Result<Vec<Approval>, Refusal> {
  let held: Vec<HeldApproval> = from_json(text)?;
  Ok(
    held
      .into_iter()
      .map(|held| Approval {
        kind: held.kind,
        caller_name: held.caller_name,
        account: held.account,
        at: held.at,
      })
      .collect(),
  )
}

/// An item's hold as its columns keep it: a reason and a time where it is held, and what it waits for.
fn hold_from(row: &SqliteRow) -> Result<Option<ItemHold>, Refusal> {
  let reason: Option<String> = row.try_get("hold_reason")?;
  let caller_name: Option<String> = row.try_get("hold_caller_name")?;
  let at: Option<i64> = row.try_get("hold_at")?;
  let waits_for = from_json(row.try_get::<&str, _>("hold_waits")?)?;
  Ok(reason.zip(at).map(|(reason, at)| ItemHold {
    reason,
    caller_name,
    at,
    waits_for,
  }))
}

/// An item's notices switched off as its columns keep it: a reason and a time where they are off.
fn notices_off_from(row: &SqliteRow) -> Result<Option<NoticesOff>, Refusal> {
  let reason: Option<String> = row.try_get("notices_off_reason")?;
  let caller_name: Option<String> = row.try_get("notices_off_caller_name")?;
  let at: Option<i64> = row.try_get("notices_off_at")?;
  Ok(reason.zip(at).map(|(reason, at)| NoticesOff {
    reason,
    caller_name,
    at,
  }))
}

pub(super) fn item_from(row: &SqliteRow) -> Result<Item, Refusal> {
  Ok(Item {
    id: row.try_get("id")?,
    title: row.try_get("title")?,
    brief: row.try_get("brief")?,
    background: row.try_get("background")?,
    goal: row.try_get("goal")?,
    found: row.try_get("found")?,
    conversation: from_json(row.try_get::<&str, _>("conversation")?)?,
    state: stored(row.try_get("state")?, ItemState::parse)?,
    queue_name: row.try_get("queue_name")?,
    position: row.try_get("position")?,
    priority: row.try_get("priority")?,
    assignee_name: row.try_get("assignee_name")?,
    requester_name: row.try_get("requester_name")?,
    scope: row.try_get("scope")?,
    room_id: row.try_get("room_id")?,
    labels: from_json(row.try_get::<&str, _>("labels")?)?,
    approvals: approvals_from(row.try_get::<&str, _>("approvals")?)?,
    close_record: from_json(row.try_get::<&str, _>("close_record")?)?,
    rejections: row.try_get("rejections")?,
    merged_into: row.try_get("merged_into")?,
    raised_by: row.try_get("raised_by")?,
    account: row.try_get("account")?,
    lease_id: row.try_get("lease_id")?,
    hold: hold_from(row)?,
    notices_off: notices_off_from(row)?,
    created_at: row.try_get("created_at")?,
    changed_at: row.try_get("changed_at")?,
    ended_at: row.try_get("ended_at")?,
    running_work: None,
  })
}

/// Narrows a selection of items to those carrying `label`, a key or a `key=value`.
pub(super) fn filter_label(select: &mut QueryBuilder<Sqlite>, label: &str) {
  let (key, value) = match label.split_once('=') {
    Some((key, value)) => (key.to_owned(), Some(value.to_owned())),
    None => (label.to_owned(), None),
  };
  select
    .push(" AND EXISTS (SELECT 1 FROM json_each(items.labels) WHERE json_each.key = ")
    .push_bind(key);
  if let Some(value) = value {
    select.push(" AND json_each.value = ").push_bind(value);
  }
  select.push(")");
}

/// The item at `id`, or none.
pub(crate) async fn find_item(tx: &mut Tx, id: i64) -> Result<Option<Item>, Refusal> {
  let row = sqlx::query(&format!("SELECT {ITEM_COLUMNS} FROM items WHERE id = $1"))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
  row.as_ref().map(item_from).transpose()
}

/// The item at `id`, or a refusal saying there is none.
pub(crate) async fn item_at(tx: &mut Tx, id: i64) -> Result<Item, Refusal> {
  find_item(tx, id)
    .await?
    .ok_or_else(|| Refusal::not_found(format!("There is no item {id}.")))
}

/// Writes every field of `item` back.
pub(crate) async fn save_item(tx: &mut Tx, item: &Item) -> Result<(), Refusal> {
  sqlx::query(
    "UPDATE items SET title = $1, brief = $2, background = $3, goal = $4, conversation = $5, state = $6, \
     queue_name = $7, position = $8, priority = $9, \
     assignee_name = $10, requester_name = $11, scope = $12, labels = $13, approvals = $14, \
     merged_into = $15, lease_id = $16, changed_at = $17, ended_at = $18, hold_reason = $19, \
     hold_caller_name = $20, hold_at = $21, notices_off_reason = $22, notices_off_caller_name = $23, \
     notices_off_at = $24, close_record = $25, hold_waits = $26, found = $27 WHERE id = $28",
  )
  .bind(&item.title)
  .bind(&item.brief)
  .bind(&item.background)
  .bind(&item.goal)
  .bind(to_json(&item.conversation))
  .bind(item.state.as_str())
  .bind(&item.queue_name)
  .bind(item.position)
  .bind(item.priority)
  .bind(&item.assignee_name)
  .bind(&item.requester_name)
  .bind(&item.scope)
  .bind(to_json(&item.labels))
  .bind(to_json(&item.approvals))
  .bind(item.merged_into)
  .bind(item.lease_id)
  .bind(item.changed_at)
  .bind(item.ended_at)
  .bind(item.hold.as_ref().map(|hold| &hold.reason))
  .bind(item.hold.as_ref().and_then(|hold| hold.caller_name.as_ref()))
  .bind(item.hold.as_ref().map(|hold| hold.at))
  .bind(item.notices_off.as_ref().map(|off| &off.reason))
  .bind(item.notices_off.as_ref().and_then(|off| off.caller_name.as_ref()))
  .bind(item.notices_off.as_ref().map(|off| off.at))
  .bind(to_json(&item.close_record))
  .bind(to_json(item.hold.as_ref().map_or(&[][..], |hold| &hold.waits_for[..])))
  .bind(&item.found)
  .bind(item.id)
  .execute(&mut **tx)
  .await?;
  Ok(())
}

/// What an event about the item, or a member of it, is narrowed by.
pub(crate) fn item_keys(item: &Item) -> EventKeys {
  EventKeys {
    queue_name: Some(item.queue_name.clone()),
    scope: item.scope.clone(),
    item_id: Some(item.id),
  }
}

/// Tells that the item changed from the state `previous`, by `changed_by` (docs/api.md, "Events").
pub(crate) async fn told_changed(
  tx: &mut Tx,
  at: i64,
  item: &Item,
  previous: ItemState,
  changed_by: Option<&str>,
) -> Result<(), Refusal> {
  let told = ItemEvent {
    item: item.clone(),
    previous_state: (previous != item.state).then_some(previous),
    changed_by: changed_by.map(str::to_owned),
  };
  emit(tx, at, EventKind::ItemChanged.as_str(), &told, &item_keys(item)).await?;
  Ok(())
}

/// The item a raise names as `raisedBy`: the one it carries, which must stand, or else the item of the one lease
/// its caller holds (docs/api.md, "Raised from an item").
async fn raised_from(tx: &mut Tx, given: Option<i64>, caller: &Caller) -> Result<Option<i64>, Refusal> {
  match (given, &caller.name) {
    (Some(id), _) => match find_item(tx, id).await? {
      Some(_) => Ok(Some(id)),
      None => Err(Refusal::new(
        Code::UnknownItem,
        format!("There is no item {id} to raise this one from."),
      )),
    },
    (None, Some(name)) => held_lease_item(tx, name).await,
    (None, None) => Ok(None),
  }
}

fn reason_required(sentence: &str) -> Refusal {
  Refusal::new(Code::ReasonRequired, sentence)
}

/// A reason a hold or a switch-off carries, which may not be blank.
fn reason_given(reason: &str) -> Result<(), Refusal> {
  if reason.trim().is_empty() {
    return Err(reason_required("The reason is blank; say why in it."));
  }
  Ok(())
}

/// The label an item standing in the queue keeps its waiting reason under (docs/api.md, "Its waiting reason"):
/// the event that put the item in the queue keeps a code here, and a screen words the code in its own language.
pub(crate) const WAIT_REASON_LABEL: &str = "wait-reason";

/// The label a hold given on a direct instruction keeps, its value the moment of the hold, `hold.at` in epoch
/// milliseconds (docs/api.md, "A hold given on a direct instruction"). Only the service writes it, in the change that holds the item or
/// marks the hold, and it falls off with the hold.
pub(crate) const HELD_BY_OWNER_LABEL: &str = "held-by-owner";

/// The reasons the service writes itself at the moments an item comes to the queue by one of its own roads: a
/// raise opened by its unattended label, a draft opened by an approval, a hold taken off, a lease given back,
/// and a lease run out. The queue's other writers keep their own codes under the same label: agency writes
/// `close-wait` and `job-stopped` at a job's end, and the console writes `hold-released` at its release.
pub(crate) const REASON_RAISED: &str = "raised";
pub(crate) const REASON_APPROVED: &str = "approved";
pub(crate) const REASON_HOLD_RELEASED: &str = "hold-released";
pub(crate) const REASON_LEASE_RELEASED: &str = "lease-released";
pub(crate) const REASON_LEASE_EXPIRED: &str = "lease-expired";

/// The waiting reason `labels` hold, where they hold one that is not blank.
fn reason_in(labels: &Labels) -> Option<&str> {
  labels
    .get(WAIT_REASON_LABEL)
    .map(String::as_str)
    .map(str::trim)
    .filter(|said| !said.is_empty())
}

/// Puts the waiting reason `code` into `labels`, where they hold none: a reason a change carries in the same
/// change stands, and none is ever written over one.
fn set_wait_reason(labels: &mut Labels, code: &str) {
  if reason_in(labels).is_none() {
    labels.insert(WAIT_REASON_LABEL.to_owned(), code.to_owned());
  }
}

/// Puts the waiting reason `code` on an item whose lease has just ended: the end of the lease is the event
/// that put the item back in the queue, and its reason stands on the item, except where a job's end wrote one
/// before the lease ended — `close-wait` and `job-stopped`, the codes agency keeps at a job's end
/// (docs/api.md of agency, 「item states」), which describe the item across the end and stand as they were
/// written.
pub(crate) fn set_lease_end_reason(labels: &mut Labels, code: &str) {
  let a_job_end_reason = matches!(reason_in(labels), Some("close-wait") | Some("job-stopped"));

  if !a_job_end_reason {
    labels.insert(WAIT_REASON_LABEL.to_owned(), code.to_owned());
  }
}

/// The refusal of a change that would leave an item standing in the queue without its waiting reason.
fn wait_reason_required() -> Refusal {
  reason_required(
    "An item in the queue carries its waiting reason; keep the label or name a reason in the change.",
  )
}

/// Whether a state may move to another by a change (docs/api.md, "States and moves"); `leased` is reached
/// only by a lease.
fn may_move(from: ItemState, to: ItemState) -> bool {
  use ItemState::*;
  match to {
    Open => matches!(from, Draft | Held),
    Draft => matches!(from, Open | Held),
    Held => matches!(from, Open | Leased),
    Done => from == Leased,
    Dropped | Merged => !from.is_final(),
    Leased => false,
  }
}

/// How a raised item opens (docs/api.md, "Approvals" and "Unattended labels").
enum Opening<'a> {
  /// As a draft, waiting on an approval.
  Draft,
  /// Open by itself, carrying a label the settings name unattended.
  Unattended(&'a str),
  /// Open on the word of the person it is for, whose raise is their approval.
  OwnersWord(i64),
}

impl Opening<'_> {
  fn state(&self) -> ItemState {
    match self {
      Self::Draft => ItemState::Draft,
      Self::Unattended(_) | Self::OwnersWord(_) => ItemState::Open,
    }
  }
}

impl Store {
  /// Raises an item for `caller` (docs/api.md, "Access", "Approvals" and "Unattended labels"). Its owner is the
  /// account the raise names, else the person the call acts for, else the owner of the item it is raised from,
  /// else the platform; `own` writes that owner in the account service before the raise is kept, so an item whose
  /// owner is not written is not raised; one `own` answers as kept nowhere, as in standalone mode, waits in
  /// `owners_unwritten`. A raise a person makes for themselves is their approval and opens at once; one
  /// carrying `unattended`, a label the settings name unattended, opens by itself; any other is a draft. Each
  /// that opens says why in a note.
  pub async fn create_item(
    &self,
    new: NewItem,
    unattended: Option<&str>,
    caller: &Caller,
    own: impl AsyncFnOnce(i64, Option<i64>) -> Result<bool, Refusal>,
  ) -> Result<Item, Refusal> {
    filled("title", &new.title)?;
    filled("goal", &new.goal)?;
    if let Some(background) = new.background.as_deref() {
      filled("background", background)?;
    }
    if let Some(found) = new.found.as_deref() {
      filled("found", found)?;
    }
    refuse_brief(new.brief.is_some())?;
    queue_name(&new.queue_name)?;
    let now = self.now();
    let mut tx = self.begin().await?;
    let raised_by = raised_from(&mut tx, new.raised_by, caller).await?;
    let source = match raised_by {
      Some(id) => Some(item_at(&mut tx, id).await?),
      None => None,
    };
    let owner = new.account.or(caller.acting).or(source.as_ref().and_then(|source| source.account));
    let opening = match (caller.acting, unattended) {
      (Some(person), _) if owner == Some(person) => Opening::OwnersWord(person),
      (_, Some(label)) => Opening::Unattended(label),
      _ => Opening::Draft,
    };
    let approvals = match opening {
      Opening::OwnersWord(person) => vec![Approval {
        kind: ApprovalKind::Approval,
        caller_name: caller.name.clone(),
        account: Some(person),
        at: now,
      }],
      _ => Vec::new(),
    };
    // A raise that opens the item puts it in the queue, and the raise keeps its waiting reason on it:
    // `raised`, where the raise names none of its own (docs/api.md, "Its waiting reason").
    let mut labels = new.labels.clone();
    if opening.state() == ItemState::Open {
      set_wait_reason(&mut labels, REASON_RAISED);
    }
    refuse_unknown_label_values(&mut tx, None, &labels).await?;
    let list = GoalList::of_item(new.scope.as_deref(), owner);
    let standing = Standing {
      list: list.as_ref(),
      assignee: new.assignee_name.as_deref(),
      labels: &labels,
      state: opening.state(),
    };
    refuse_goal_label(&mut tx, None, standing).await?;
    refuse_tag_label(&mut tx, None, &labels, list.as_ref()).await?;
    if let Some(source) = &source
      && let Some(goal) = inherited(&mut tx, &source.labels, standing).await?
    {
      inherit(&mut labels, goal);
    }
    ensure_queue(&mut tx, &new.queue_name, now).await?;
    let position: i64 =
      sqlx::query_scalar("SELECT COALESCE(MAX(position), 0) + 1 FROM items WHERE queue_name = $1")
        .bind(&new.queue_name)
        .fetch_one(&mut *tx)
        .await?;
    let id: i64 = sqlx::query_scalar(
      "INSERT INTO items (title, brief, background, goal, conversation, state, queue_name, position, priority, \
       assignee_name, requester_name, scope, \
       labels, approvals, raised_by, account, created_at, changed_at, found) \
       VALUES ($1, '', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $16, $17) RETURNING id",
    )
    .bind(&new.title)
    .bind(&new.background)
    .bind(&new.goal)
    .bind(to_json(&pieces_into(new.conversation, now)))
    .bind(opening.state().as_str())
    .bind(&new.queue_name)
    .bind(position)
    .bind(new.priority.unwrap_or(0))
    .bind(&new.assignee_name)
    .bind(&new.requester_name)
    .bind(&new.scope)
    .bind(to_json(&labels))
    .bind(to_json(&approvals))
    .bind(raised_by)
    .bind(owner)
    .bind(now)
    .bind(&new.found)
    .fetch_one(&mut *tx)
    .await?;
    let item = item_at(&mut tx, id).await?;
    let told = ItemEvent {
      item: item.clone(),
      previous_state: None,
      changed_by: caller.name.clone(),
    };
    emit(&mut tx, now, EventKind::ItemCreated.as_str(), &told, &item_keys(&item)).await?;
    match opening {
      Opening::Draft => {}
      Opening::Unattended(label) => {
        super::notes::opened_unattended(&mut tx, now, &item, label).await?;
      }
      Opening::OwnersWord(person) => {
        super::notes::opened_on_owners_word(&mut tx, now, &item, person).await?;
      }
    }
    if !own(item.id, item.account).await? {
      sqlx::query("INSERT OR IGNORE INTO owners_unwritten (item_id) VALUES ($1)")
        .bind(item.id)
        .execute(&mut *tx)
        .await?;
    }
    self.commit(tx).await?;
    Ok(item)
  }

  pub async fn item(&self, id: i64) -> Result<Item, Refusal> {
    let mut tx = self.begin().await?;
    let item = item_at(&mut tx, id).await?;
    tx.commit().await?;
    Ok(item)
  }

  /// Items in queue order, filtered as the query asks.
  pub async fn items(&self, query: &ItemQuery) -> Result<Page<Item>, Refusal> {
    let limit = page_limit(query.limit)?;
    let states = listed("state", query.state.as_deref(), ItemState::parse)?;
    let ids = listed("id", query.ids.as_deref(), |id| id.parse::<i64>().ok())?;
    let merged_into = listed("mergedInto", query.merged_into.as_deref(), |id| id.parse::<i64>().ok())?;
    let mut tx = self.begin().await?;

    let mut select: QueryBuilder<Sqlite> =
      QueryBuilder::new(format!("SELECT {ITEM_COLUMNS} FROM items WHERE 1 = 1"));
    if !states.is_empty() {
      select.push(" AND state IN (");
      let mut list = select.separated(", ");
      for state in &states {
        list.push_bind(state.as_str());
      }
      select.push(")");
    }
    if !ids.is_empty() {
      select.push(" AND id IN (");
      let mut list = select.separated(", ");
      for id in &ids {
        list.push_bind(*id);
      }
      select.push(")");
    }
    if let Some(queue) = &query.queue_name {
      select.push(" AND queue_name = ").push_bind(queue.clone());
    }
    if let Some(assignee) = &query.assignee_name {
      select.push(" AND assignee_name = ").push_bind(assignee.clone());
    }
    if let Some(raised_by) = query.raised_by {
      select.push(" AND raised_by = ").push_bind(raised_by);
    }
    if let Some(scope) = &query.scope {
      select.push(" AND scope = ").push_bind(scope.clone());
    }
    if let Some(label) = &query.label {
      filter_label(&mut select, label);
    }
    if !merged_into.is_empty() {
      select.push(" AND merged_into IN (");
      let mut list = select.separated(", ");
      for id in &merged_into {
        list.push_bind(*id);
      }
      select.push(")");
    }
    let phases = listed("close", query.close.as_deref(), ClosePhase::parse)?;
    if !phases.is_empty() {
      select.push(
        " AND EXISTS (SELECT 1 FROM json_each(items.close_record) WHERE \
         json_extract(json_each.value, '$.phase') IN (",
      );
      let mut list = select.separated(", ");
      for phase in &phases {
        list.push_bind(phase.as_str());
      }
      select.push("))");
    }
    if let Some(words) = &query.q {
      for word in words.split_whitespace() {
        let word = word.to_lowercase();
        select
          .push(" AND (instr(lower(title), ")
          .push_bind(word.clone())
          .push(") > 0 OR instr(lower(brief), ")
          .push_bind(word.clone())
          .push(") > 0 OR instr(lower(goal), ")
          .push_bind(word)
          .push(") > 0)");
      }
    }
    if let Some(after) = query.after {
      let Some(last) = find_item(&mut tx, after).await? else {
        return Err(Refusal::bad_request(format!("The cursor names no item: {after}.")));
      };
      select
        .push(" AND (priority > ")
        .push_bind(last.priority)
        .push(" OR (priority = ")
        .push_bind(last.priority)
        .push(" AND (position > ")
        .push_bind(last.position)
        .push(" OR (position = ")
        .push_bind(last.position)
        .push(" AND id > ")
        .push_bind(last.id)
        .push("))))");
    }
    select.push(" ORDER BY priority, position, id LIMIT ").push_bind(limit + 1);
    let rows = select.build().fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let items = rows.iter().map(item_from).collect::<Result<Vec<_>, _>>()?;
    Ok(paged(items, limit))
  }

  /// The items not done, dropped, merged or held, oldest first.
  pub async fn open_items(&self) -> Result<Vec<Item>, Refusal> {
    let mut tx = self.begin().await?;
    let rows = sqlx::query(&format!(
      "SELECT {ITEM_COLUMNS} FROM items WHERE state NOT IN ($1, $2, $3, $4) ORDER BY id"
    ))
    .bind(ItemState::Done.as_str())
    .bind(ItemState::Dropped.as_str())
    .bind(ItemState::Merged.as_str())
    .bind(ItemState::Held.as_str())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    rows.iter().map(item_from).collect()
  }

  /// How many items under `scope` have not ended: not done, dropped or merged.
  pub async fn items_in_scope(&self, scope: &str) -> Result<i64, Refusal> {
    let mut tx = self.begin().await?;
    let count =
      sqlx::query_scalar("SELECT count(*) FROM items WHERE scope = $1 AND state NOT IN ($2, $3, $4)")
        .bind(scope)
        .bind(ItemState::Done.as_str())
        .bind(ItemState::Dropped.as_str())
        .bind(ItemState::Merged.as_str())
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(count)
  }

  /// Several items' labels changed at once (docs/api.md, Items, `PATCH /items`): each item as a change of its labels
  /// alone would change it, its keys merged with those given, and one refused does not hold back the rest. Refused
  /// whole where no item or more than 200 are named, or an item is named twice.
  pub async fn relabel_items(
    &self,
    relabel: ItemsRelabel,
    caller: &Caller,
  ) -> Result<ItemsRelabeled, Refusal> {
    let mut seen = relabel.ids.clone();

    seen.sort_unstable();
    seen.dedup();

    if relabel.ids.is_empty() || relabel.ids.len() > 200 || seen.len() != relabel.ids.len() {
      return Err(Refusal::bad_request(
        "ids names 1 to 200 items, each once; job_items lists them by a filter",
      ));
    }

    if relabel.labels.is_empty() {
      return Err(Refusal::bad_request(
        "labels names at least one key, set to a value or to null to take it off",
      ));
    }

    let mut answered = ItemsRelabeled::default();

    for id in relabel.ids {
      let merged = match self.item(id).await {
        Ok(item) => {
          // A null on a record of where the item was asked is refused here: the change below would keep the label.
          let taken_off = ASKED_LABELS
            .into_iter()
            .find(|&key| matches!(relabel.labels.get(key), Some(None)) && item.labels.contains_key(key));

          if let Some(key) = taken_off {
            answered.refused.push(refused(id, asked_label_kept(id, key)));
            continue;
          }

          let mut labels = item.labels.clone();

          for (key, value) in &relabel.labels {
            match value {
              Some(value) => labels.insert(key.clone(), value.clone()),
              None => labels.remove(key),
            };
          }

          // A merge that takes the waiting reason off an item standing in the queue, given null or given blank,
          // is refused for that item, as its own change would be refused (docs/api.md, "Its waiting reason").
          if item.state == ItemState::Open
            && relabel.labels.contains_key(WAIT_REASON_LABEL)
            && reason_in(&labels).is_none()
          {
            answered.refused.push(refused(id, wait_reason_required()));
            continue;
          }

          labels
        }
        Err(refusal) => {
          answered.refused.push(refused(id, refusal));
          continue;
        }
      };
      let change = ItemChange {
        labels: Some(merged),
        ..ItemChange::default()
      };

      match self.change_item(id, change, caller).await {
        Ok(item) => answered.changed.push(item),
        Err(refusal) => answered.refused.push(refused(id, refusal)),
      }
    }

    Ok(answered)
  }

  /// Changes an item as a merge patch, its state by the moves allowed; an approval it carries is `caller`'s. Its
  /// own three texts are not changed here: they move only with a rewrite (docs/api.md, Items, 「Its three texts」).
  pub async fn change_item(&self, id: i64, change: ItemChange, caller: &Caller) -> Result<Item, Refusal> {
    refuse_text_change(
      change.background.is_some() || change.goal.is_some() || change.conversation.is_some(),
    )?;
    let now = self.now();
    let mut tx = self.begin().await?;
    let mut item = item_at(&mut tx, id).await?;
    let before = item.clone();
    let previous = item.state;
    if change.state == Some(ItemState::Draft) {
      refuse_withdrawal(&mut tx, &item, change.approval.is_some()).await?;
    }

    // Whether the change carries a waiting reason of its own, read before its labels are applied.
    let carried_reason = change.labels.as_ref().is_some_and(|labels| reason_in(labels).is_some());
    let words = Words {
      title: change.title,
      brief: change.brief,
      queue_name: change.queue_name,
      priority: change.priority,
      position: change.position,
      assignee_name: change.assignee_name,
      requester_name: change.requester_name,
      scope: change.scope,
      labels: change.labels,
    };
    apply_words(&mut tx, &mut item, words, now).await?;
    refuse_asked_change(id, &before.labels, &item.labels)?;
    refuse_frozen_change(&mut tx, &before, &item).await?;
    refuse_unknown_label_values(&mut tx, Some(&before.labels), &item.labels).await?;
    let list = GoalList::of_item(item.scope.as_deref(), item.account);
    refuse_goal_label(&mut tx, Some(&before.labels), Standing::of(&item, list.as_ref())).await?;
    refuse_tag_label(&mut tx, Some(&before.labels), &item.labels, list.as_ref()).await?;
    match change.notices_off {
      Some(Some(off)) => {
        reason_given(&off.reason)?;
        item.notices_off = Some(NoticesOff {
          reason: off.reason,
          caller_name: caller.name.clone(),
          at: now,
        });
      }
      Some(None) => item.notices_off = None,
      None => {}
    }

    let kind = caller.approval_kind();
    let approved = change.approval.is_some() && kind == ApprovalKind::Approval;
    if let Some(approval) = change.approval {
      item.approvals.push(Approval {
        kind,
        caller_name: caller.name.clone(),
        account: caller.acting,
        at: approval.at.unwrap_or(now),
      });
    }

    let target = match change.state {
      Some(state) => Some(state),
      None if approved && item.state == ItemState::Draft => Some(ItemState::Open),
      None => None,
    };
    if change.merged_into.is_some() && target != Some(ItemState::Merged) {
      return Err(Refusal::bad_request("A mergedInto goes with the state merged."));
    }
    let HoldGiven {
      holding,
      reason: hold_reason,
      waits,
    } = judged_hold(&mut tx, &item, target, change.reason, change.waits_for, change.held_by_owner).await?;
    if let Some(target) = target
      && target != item.state
    {
      move_state(&mut tx, &mut item, target, change.merged_into, carried_reason, now).await?;
    }
    if let Some(reason) = hold_reason {
      let held = NewReport {
        kind: ReportKind::Held,
        body: reason.clone(),
        actor_name: caller.name.clone().unwrap_or_else(|| OWN_NAME.to_owned()),
        labels: Default::default(),
      };
      write_report(&mut tx, now, &item, held).await?;
      item.hold = Some(ItemHold {
        reason,
        caller_name: caller.name.clone(),
        at: now,
        waits_for: waits.unwrap_or_default(),
      });
    } else if let (Some(waits), Some(hold)) = (waits, item.hold.as_mut()) {
      hold.waits_for = waits;
    }

    mark_held_by_owner(&mut item, &before.labels, change.held_by_owner, holding);

    item.changed_at = now;
    save_item(&mut tx, &item).await?;
    told_changed(&mut tx, now, &item, previous, caller.name.as_deref()).await?;
    settle_waits_on(&mut tx, now, &item).await?;
    pass_on(&mut tx, now, &item, &before.labels, &[]).await?;
    self.commit(tx).await?;

    // The work a lease stood for runs on to its end, unless this change is its close (docs/api.md, Items, "While
    // leased").
    if previous == ItemState::Leased && item.state != ItemState::Done {
      item.running_work = Some(RunningWork::RunToEnd);
    }

    Ok(item)
  }
}

// The words, place and labels a change names, each applied where it is named.
struct Words {
  title: Option<String>,
  brief: Option<String>,
  queue_name: Option<String>,
  priority: Option<i64>,
  position: Option<i64>,
  assignee_name: Option<Option<String>>,
  requester_name: Option<Option<String>>,
  scope: Option<Option<String>>,
  labels: Option<Labels>,
}

async fn apply_words(tx: &mut Tx, item: &mut Item, words: Words, now: i64) -> Result<(), Refusal> {
  if let Some(title) = words.title {
    filled("title", &title)?;
    item.title = title;
  }
  if let Some(brief) = words.brief {
    item.brief = brief;
  }
  if let Some(queue) = words.queue_name
    && queue != item.queue_name
  {
    queue_name(&queue)?;
    if item.state == ItemState::Leased {
      return Err(Refusal::conflict("A leased item stays in its queue until its lease ends."));
    }
    ensure_queue(tx, &queue, now).await?;
    item.queue_name = queue;
  }
  if let Some(priority) = words.priority {
    item.priority = priority;
  }
  if let Some(position) = words.position {
    item.position = position;
  }
  if let Some(assignee) = words.assignee_name {
    item.assignee_name = assignee;
  }
  if let Some(requester) = words.requester_name {
    item.requester_name = requester;
  }
  if let Some(scope) = words.scope {
    item.scope = scope;
  }
  if let Some(labels) = words.labels {
    // The waiting reason of an item standing in the queue survives a replacement of its labels: a
    // replacement naming no reason of its own keeps the reason the item stands on (docs/api.md, "Its waiting
    // reason"). So do the records of where it was asked (docs/api.md, "Where it was asked").
    let kept = reason_in(&item.labels).map(|said| (WAIT_REASON_LABEL.to_owned(), said.to_owned()));
    let asked: Vec<(String, String)> = ASKED_LABELS
      .into_iter()
      .filter_map(|key| item.labels.get_key_value(key))
      .map(|(key, value)| (key.clone(), value.clone()))
      .collect();
    item.labels = labels;
    for (key, value) in asked {
      item.labels.entry(key).or_insert(value);
    }
    if let Some((key, value)) = kept.filter(|_| reason_in(&item.labels).is_none()) {
      item.labels.insert(key, value);
    }
  }
  Ok(())
}

// What a change asks of the item's hold: whether it moves the item to held, the reason it gives for that, and what
// the hold is to wait for.
struct HoldGiven {
  holding: bool,
  reason: Option<String>,
  waits: Option<Vec<HoldWait>>,
}

// Judges the hold of a change moving `item` to `target`, refusing a reason, a wait or a mark it has no place for.
async fn judged_hold(
  tx: &mut Tx,
  item: &Item,
  target: Option<ItemState>,
  reason: Option<String>,
  waits_for: Option<Vec<HoldWaitGiven>>,
  held_by_owner: Option<bool>,
) -> Result<HoldGiven, Refusal> {
  let holding = target == Some(ItemState::Held) && item.state != ItemState::Held;
  let reason = match (holding, reason) {
    (true, Some(reason)) => {
      reason_given(&reason)?;
      Some(reason)
    }
    (true, None) => return Err(reason_required("A hold carries its reason, as reason.")),
    (false, Some(_)) => {
      return Err(Refusal::new(
        Code::ReasonWithoutHold,
        "A reason goes with a change that moves the item to held.",
      ));
    }
    (false, None) => None,
  };
  // What the hold waits for goes with the move to held, or replaces what an item standing held waits for
  // (docs/api.md, Items, "What a hold waits for").
  let stays_held = item.state == ItemState::Held && target.is_none_or(|target| target == ItemState::Held);
  let waits = match waits_for {
    Some(given) if holding || (stays_held && item.hold.is_some()) => {
      Some(waits_given(tx, item.id, given).await?)
    }
    Some(_) if stays_held => {
      return Err(
        Refusal::bad_request(
          "The item is held with no reason kept, so its hold has nowhere to keep a wait.",
        )
        .next("Open it, then hold it again with reason and waitsFor."),
      );
    }
    Some(_) => {
      return Err(Refusal::bad_request(
        "A waitsFor goes with a change that moves the item to held, or with one of an item standing held.",
      ));
    }
    None => None,
  };
  if held_by_owner.is_some() && !(holding || (stays_held && item.hold.is_some())) {
    return Err(if stays_held {
      Refusal::bad_request("The item is held with no reason kept, so its hold has nowhere to keep a mark.")
        .next("Open it, then hold it again with reason and heldByOwner.")
    } else {
      Refusal::bad_request(
        "A heldByOwner goes with a change that moves the item to held, or with one of an item standing held.",
      )
    });
  }
  Ok(HoldGiven {
    holding,
    reason,
    waits,
  })
}

// Moves `item` to `target`, another state than it stands in, with all that the move takes with it.
async fn move_state(
  tx: &mut Tx,
  item: &mut Item,
  target: ItemState,
  merged_into: Option<i64>,
  carried_reason: bool,
  now: i64,
) -> Result<(), Refusal> {
  if !may_move(item.state, target) {
    return Err(Refusal::conflict(format!("An item {} cannot move to {}.", item.state, target)));
  }
  if target == ItemState::Done {
    let finals: i64 =
      sqlx::query_scalar(r#"SELECT COUNT(*) FROM "reports" WHERE "item_id" = $1 AND "kind" = 'final'"#)
        .bind(item.id)
        .fetch_one(&mut **tx)
        .await?;
    if finals == 0 {
      return Err(Refusal::conflict(
        "An item closes with a final report; write one before it is moved to done.",
      ));
    }
  }
  if item.state == ItemState::Draft
    && target == ItemState::Open
    && !item.approvals.iter().any(|approval| approval.kind == ApprovalKind::Approval)
  {
    return Err(
      Refusal::conflict("A draft opens with the approval of a person who holds editor on it.")
        .who_may(
          "A person holding editor on the item in the account service: its owner, and whoever governs that owner.",
        )
        .next("Give the approval in a call acting for such a person, with the Acting-Account header."),
    );
  }
  if target == ItemState::Merged {
    let Some(into) = merged_into else {
      return Err(Refusal::bad_request("A merge names the item it goes into, as mergedInto."));
    };
    if into == item.id {
      return Err(Refusal::conflict("An item cannot be merged into itself."));
    }
    let Some(other) = find_item(tx, into).await? else {
      return Err(Refusal::new(Code::UnknownItem, format!("There is no item {into} to merge into.")));
    };
    if matches!(other.state, ItemState::Dropped | ItemState::Merged) {
      return Err(Refusal::conflict(format!("The item {into} is {} and takes no merge.", other.state)));
    }
    item.merged_into = Some(into);
  }
  if matches!(target, ItemState::Held | ItemState::Done | ItemState::Dropped | ItemState::Merged) {
    end_standing_lease(tx, item, now).await?;
  }
  if target.is_final() {
    item.ended_at = Some(now);
  }
  if target == ItemState::Draft {
    item.approvals.retain(|approval| approval.kind != ApprovalKind::Approval);
  }
  // The event that puts an item in the queue keeps its waiting reason on it: an approval that opened a
  // draft, or a hold taken off, names `approved` or `hold-released` over whatever reason an earlier
  // event left, where the change carries no reason of its own (docs/api.md, "Its waiting reason").
  if target == ItemState::Open && !carried_reason {
    let code = if item.state == ItemState::Draft { REASON_APPROVED } else { REASON_HOLD_RELEASED };
    item.labels.insert(WAIT_REASON_LABEL.to_owned(), code.to_owned());
  }
  item.hold = None;
  item.state = target;
  Ok(())
}

fn mark_held_by_owner(item: &mut Item, labels_before: &Labels, held_by_owner: Option<bool>, holding: bool) {
  // The label of a hold given on a direct instruction is the service's alone: whatever the change carried under
  // it is overwritten by what the hold says.
  let held_at = match (&item.hold, item.state) {
    (Some(hold), ItemState::Held) => Some(hold.at),
    _ => None,
  };
  let marked = match (item.state, held_by_owner) {
    (ItemState::Held, Some(given)) => given.then_some(held_at).flatten(),
    (ItemState::Held, None) if !holding => {
      labels_before.get(HELD_BY_OWNER_LABEL).cloned().map(|_| held_at).unwrap_or(None)
    }
    _ => None,
  };
  match marked {
    Some(at) => {
      item.labels.insert(HELD_BY_OWNER_LABEL.to_owned(), at.to_string());
    }
    None => {
      item.labels.remove(HELD_BY_OWNER_LABEL);
    }
  }
}

/// Refuses a withdrawal of `item`'s approval where it cannot be withdrawn: given with an approval in the same change,
/// on a draft, or under a lease, which names the lease, its holder and the way on (docs/api.md, "Approvals" and
/// "While leased"). Any other state is the move table's to refuse.
async fn refuse_withdrawal(tx: &mut Tx, item: &Item, approving: bool) -> Result<(), Refusal> {
  if approving {
    return Err(Refusal::bad_request(
      "A change either gives an approval or withdraws one, as state draft.",
    ));
  }
  match item.state {
    ItemState::Draft => Err(Refusal::conflict(format!(
      "The item {} is a draft already: it holds no approval to withdraw.",
      item.id
    ))),
    ItemState::Leased => Err(leased_withdrawal(tx, item).await?),
    _ => Ok(()),
  }
}

// One item a change of several left as it stood, in the refusal its own change was refused in.
pub(crate) fn refused(item_id: i64, refusal: Refusal) -> bmo_job_client::ItemRefused {
  bmo_job_client::ItemRefused {
    item_id,
    code: refusal.code.as_str().to_owned(),
    error: refusal.sentence,
    who_may: refusal.who_may,
    next: refusal.next,
  }
}
