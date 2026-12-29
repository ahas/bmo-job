//! The rules of the goal label: what an item may stand under, what a follow-up takes from the item it was raised
//! from, the moves of several items, and the items of a list standing under no goal (docs/api.md, "Goals").

use std::collections::VecDeque;

use sqlx::{QueryBuilder, Sqlite};

use bmo_job_client::{
  Code, GoalMoves, GoalState, Item, ItemState, ItemsRelabeled, Labels, UnsortedItem, UnsortedQuery,
};

use super::goals::{GOAL_LABEL, GoalList, find_goal};
use super::items::{find_item, item_at, refused, save_item, told_changed};
use super::label_values::refuse_unknown_label_values;
use super::leases::refuse_frozen_change;
use super::{OWN_NAME, Store, Tx, listed};
use crate::access::Caller;
use crate::refusal::Refusal;

/// The `goal` label of an item found to fit no goal.
const NO_GOAL: &str = "none";
/// The label that says who decided where an item stands, and its value where a person did.
const PLACED_BY_LABEL: &str = "goal-by";
const PERSON: &str = "person";

/// The goal an item's labels name, none where the label is left out or blank.
fn named_goal(labels: &Labels) -> Option<&str> {
  labels.get(GOAL_LABEL).map(String::as_str).filter(|goal| !goal.trim().is_empty())
}

/// What of an item the rules read.
#[derive(Clone, Copy)]
pub(super) struct Standing<'a> {
  pub list: Option<&'a GoalList>,
  pub assignee: Option<&'a str>,
  pub labels: &'a Labels,
  pub state: ItemState,
}

impl<'a> Standing<'a> {
  pub(super) fn of(item: &'a Item, list: Option<&'a GoalList>) -> Self {
    Self {
      list,
      assignee: item.assignee_name.as_deref(),
      labels: &item.labels,
      state: item.state,
    }
  }

  /// The repositories the item is filed to.
  fn filed_to(self) -> impl Iterator<Item = &'a str> {
    let named = self.labels.get("repositories").into_iter().flat_map(|named| named.split(','));
    self.assignee.into_iter().chain(named).filter(|repository| !repository.is_empty())
  }
}

/// Whether an item may be put under `goal`: the goal stands in the item's own list, concerns the repositories it
/// is filed to, and is not done unless the item has ended.
async fn may_stand_under(tx: &mut Tx, goal: &str, item: Standing<'_>, ended: bool) -> Result<(), Refusal> {
  let held = find_goal(tx, goal)
    .await?
    .filter(|held| item.list.is_some() && GoalList::of_goal(held).as_ref() == item.list)
    .ok_or_else(|| {
      Refusal::new(Code::UnknownGoal, format!("No goal {goal:?} stands in the item's list."))
    })?;
  if !held.repositories.is_empty()
    && let Some(outside) = item.filed_to().find(|one| !held.repositories.iter().any(|chose| chose == one))
  {
    return Err(
      Refusal::new(Code::NotInGoal, format!("The goal does not concern the repository {outside}."))
        .next("Choose a goal that concerns the item's repositories, or add the repository to the goal."),
    );
  }
  if held.state == GoalState::Done && !ended {
    return Err(
      Refusal::new(Code::GoalDone, format!("The goal {goal} is done and takes no unfinished item."))
        .next("Where its work starts again, set the goal `active`, then send this again."),
    );
  }
  Ok(())
}

async fn holds_goals(tx: &mut Tx, list: &GoalList) -> Result<bool, Refusal> {
  let (scope, account) = list.columns();
  let held = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM goals WHERE scope IS $1 AND account IS $2)")
    .bind(scope)
    .bind(account)
    .fetch_one(&mut **tx)
    .await?;
  Ok(held)
}

/// Judges a `goal` label newly set or changed from what `before` held. `none`, and a list holding no goal at all,
/// are not judged.
pub(super) async fn refuse_goal_label(
  tx: &mut Tx,
  before: Option<&Labels>,
  item: Standing<'_>,
) -> Result<(), Refusal> {
  let Some(goal) = named_goal(item.labels).filter(|goal| *goal != NO_GOAL) else {
    return Ok(());
  };
  let Some(list) = item.list else {
    return Ok(());
  };
  if before.and_then(named_goal) == Some(goal) || !holds_goals(tx, list).await? {
    return Ok(());
  }
  may_stand_under(tx, goal, item, item.state.is_final()).await
}

/// The goal the item names, where its own list still holds it.
async fn held_goal(tx: &mut Tx, item: Standing<'_>) -> Result<Option<bmo_job_client::Goal>, Refusal> {
  let Some(goal) = named_goal(item.labels) else {
    return Ok(None);
  };
  Ok(find_goal(tx, goal).await?.filter(|held| GoalList::of_goal(held).as_ref() == item.list))
}

/// Whether a person placed the item and that still holds: a goal deleted since holds nothing.
async fn placed_by_person(tx: &mut Tx, item: Standing<'_>) -> Result<bool, Refusal> {
  if item.labels.get(PLACED_BY_LABEL).map(String::as_str) != Some(PERSON) {
    return Ok(false);
  }
  match named_goal(item.labels) {
    Some(goal) if goal != NO_GOAL => Ok(held_goal(tx, item).await?.is_some()),
    _ => Ok(true),
  }
}

/// Whether the rules may place the item by themselves: it is neither dropped nor merged, not found to fit no
/// goal, and not where a person placed it.
async fn may_be_sorted(tx: &mut Tx, item: Standing<'_>) -> Result<bool, Refusal> {
  Ok(
    !matches!(item.state, ItemState::Dropped | ItemState::Merged)
      && named_goal(item.labels) != Some(NO_GOAL)
      && !placed_by_person(tx, item).await?,
  )
}

/// The goal a follow-up naming none takes from the item it was raised from, whose labels are `source`.
pub(super) async fn inherited(
  tx: &mut Tx,
  source: &Labels,
  item: Standing<'_>,
) -> Result<Option<String>, Refusal> {
  let Some(goal) = named_goal(source).filter(|goal| *goal != NO_GOAL) else {
    return Ok(None);
  };
  if named_goal(item.labels).is_some() || !may_be_sorted(tx, item).await? {
    return Ok(None);
  }
  match may_stand_under(tx, goal, item, false).await {
    Ok(()) => Ok(Some(goal.to_owned())),
    Err(refusal) if matches!(refusal.code, Code::UnknownGoal | Code::NotInGoal | Code::GoalDone) => {
      Ok(None)
    }
    Err(failed) => Err(failed),
  }
}

/// Puts `goal` on the labels as the rules' own placing, which no person decided.
pub(super) fn inherit(labels: &mut Labels, goal: String) {
  labels.insert(GOAL_LABEL.to_owned(), goal);
  labels.remove(PLACED_BY_LABEL);
}

/// Where the item `source` was newly put under a goal from what `before` held, puts the items raised from it that
/// name none under it too, and theirs in turn. Those in `left` are moved by the same call and are left to it, and
/// one whose lease holds the label fixed stays as it is.
pub(super) async fn pass_on(
  tx: &mut Tx,
  now: i64,
  source: &Item,
  before: &Labels,
  left: &[i64],
) -> Result<(), Refusal> {
  if named_goal(&source.labels) == named_goal(before) {
    return Ok(());
  }
  let mut sources = VecDeque::from([(source.id, source.labels.clone())]);
  while let Some((source, labels)) = sources.pop_front() {
    let raised: Vec<i64> = sqlx::query_scalar("SELECT id FROM items WHERE raised_by = $1 ORDER BY id")
      .bind(source)
      .fetch_all(&mut **tx)
      .await?;
    for id in raised.into_iter().filter(|id| !left.contains(id)) {
      let mut item = item_at(tx, id).await?;
      let list = GoalList::of_item(item.scope.as_deref(), item.account);
      let Some(goal) = inherited(tx, &labels, Standing::of(&item, list.as_ref())).await? else {
        continue;
      };
      let before = item.clone();
      inherit(&mut item.labels, goal);
      match refuse_frozen_change(tx, &before, &item).await {
        Err(refusal) if refusal.code == Code::ItemFrozen => continue,
        judged => judged?,
      }
      item.changed_at = now;
      save_item(tx, &item).await?;
      told_changed(tx, now, &item, item.state, Some(OWN_NAME)).await?;
      sources.push_back((id, item.labels));
    }
  }
  Ok(())
}

impl Store {
  /// Moves several items to one goal, each judged and written by itself, so one refused does not hold back the
  /// rest. A place a person decided is changed only by a person's move.
  pub async fn move_to_goal(&self, moves: GoalMoves, caller: &Caller) -> Result<ItemsRelabeled, Refusal> {
    let mut seen = moves.ids.clone();
    seen.sort_unstable();
    seen.dedup();
    if moves.ids.is_empty() || moves.ids.len() > 200 || seen.len() != moves.ids.len() {
      return Err(Refusal::bad_request("ids names 1 to 200 items, each once."));
    }
    let Some(goal) = &moves.goal else {
      return Err(Refusal::bad_request("A move names its goal, or null for none."));
    };
    let mut answered = ItemsRelabeled::default();
    for &id in &moves.ids {
      match self.move_one(id, goal.as_deref(), &moves, caller).await {
        Ok(item) => answered.changed.push(item),
        Err(refusal) => answered.refused.push(refused(id, refusal)),
      }
    }
    Ok(answered)
  }

  async fn move_one(
    &self,
    id: i64,
    goal: Option<&str>,
    moves: &GoalMoves,
    caller: &Caller,
  ) -> Result<Item, Refusal> {
    let now = self.now();
    let mut tx = self.begin().await?;
    let mut item = item_at(&mut tx, id).await?;
    let before = item.clone();
    if before.labels.get(GOAL_LABEL).map(String::as_str) == goal {
      return Ok(item);
    }
    let list = GoalList::of_item(item.scope.as_deref(), item.account);
    let standing = Standing::of(&item, list.as_ref());
    if !moves.by_person && placed_by_person(&mut tx, standing).await? {
      return Err(
        Refusal::new(Code::PlacedByPerson, "A person decided where this item stands.")
          .who_may("A move made as a person's.")
          .next("Leave it there. Where a person asked for the move, send it with byPerson true."),
      );
    }
    if let Some(goal) = goal.filter(|goal| *goal != NO_GOAL) {
      may_stand_under(&mut tx, goal, standing, item.state.is_final()).await?;
    }
    match goal {
      Some(goal) => item.labels.insert(GOAL_LABEL.to_owned(), goal.to_owned()),
      None => item.labels.remove(GOAL_LABEL),
    };
    if moves.by_person {
      item.labels.insert(PLACED_BY_LABEL.to_owned(), PERSON.to_owned());
    } else {
      item.labels.remove(PLACED_BY_LABEL);
    }
    refuse_frozen_change(&mut tx, &before, &item).await?;
    refuse_unknown_label_values(&mut tx, Some(&before.labels), &item.labels).await?;
    item.changed_at = now;
    save_item(&mut tx, &item).await?;
    told_changed(&mut tx, now, &item, item.state, caller.name.as_deref()).await?;
    pass_on(&mut tx, now, &item, &before.labels, &moves.ids).await?;
    self.commit(tx).await?;
    Ok(item)
  }

  /// The items of one list that should stand under a goal and do not: those naming none or a goal the list does
  /// not hold, and those not ended that were raised under a goal after it was done.
  pub async fn unsorted_items(&self, query: &UnsortedQuery) -> Result<Vec<UnsortedItem>, Refusal> {
    let list = GoalList::named(query.scope.as_deref(), query.account)?;
    let states = listed("state", query.state.as_deref(), ItemState::parse)?;
    let (scope, account) = list.columns();
    let mut tx = self.begin().await?;
    let mut select: QueryBuilder<Sqlite> = QueryBuilder::new("SELECT id FROM items WHERE ");
    match scope {
      Some(scope) => select.push("scope = ").push_bind(scope.to_owned()),
      None => select.push("account = ").push_bind(account),
    };
    if !states.is_empty() {
      select.push(" AND state IN (");
      let mut list = select.separated(", ");
      for state in &states {
        list.push_bind(state.as_str());
      }
      select.push(")");
    }
    select.push(" ORDER BY priority, position, id");
    let ids: Vec<i64> = select.build_query_scalar().fetch_all(&mut *tx).await?;
    let mut unsorted = Vec::new();
    for id in ids {
      let Some(item) = find_item(&mut tx, id).await? else {
        continue;
      };
      if GoalList::of_item(item.scope.as_deref(), item.account).as_ref() != Some(&list) {
        continue;
      }
      let standing = Standing::of(&item, Some(&list));
      if !may_be_sorted(&mut tx, standing).await? {
        continue;
      }
      // A done goal's last change stands for when it was done.
      let stands = held_goal(&mut tx, standing).await?.is_some_and(|goal| {
        goal.state != GoalState::Done || item.state.is_final() || item.created_at <= goal.changed_at
      });
      if !stands {
        unsorted.push(UnsortedItem {
          id: item.id,
          title: item.title,
          state: item.state,
          assignee_name: item.assignee_name,
        });
      }
    }
    tx.commit().await?;
    Ok(unsorted)
  }
}
