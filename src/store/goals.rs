//! Goals: each stands in one list, a scope's or an account's, and the items of that list naming it in their
//! `goal` label are the ones under it (docs/api.md, "Goals").

use bmo_job_client::{
  EventKind, Goal, GoalChange, GoalItem, GoalProgress, GoalQuery, GoalState, GoalWhole, ItemState, Labels,
  NewGoal,
};
use serde_json::json;
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite};

use super::events::{EventKeys, emit};
use super::{Store, Tx, filled, from_json, stored, to_json, well_named};
use crate::access::Caller;
use crate::refusal::Refusal;

/// The label of an item that names its goal.
pub(super) const GOAL_LABEL: &str = "goal";

const GOAL_COLUMNS: &str =
  "id, scope, account, title, why, due_at, state, position, repositories, set_by, set_at, changed_at";

/// Whether a scope is written `<service>:<id>`.
pub(super) fn service_scoped(scope: &str) -> bool {
  scope.split_once(':').is_some_and(|(service, _)| {
    service.starts_with(|c: char| c.is_ascii_lowercase())
      && service.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
  })
}

/// The list a goal or an item stands in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GoalList {
  Scope(String),
  Account(i64),
}

impl GoalList {
  /// The list an item belongs to: its scope's where the scope is written `<service>:<id>`, else its account's,
  /// and none for an item with neither.
  pub(super) fn of_item(scope: Option<&str>, account: Option<i64>) -> Option<Self> {
    match scope.filter(|scope| service_scoped(scope)) {
      Some(scope) => Some(Self::Scope(scope.to_owned())),
      None => account.map(Self::Account),
    }
  }

  pub(super) fn of_goal(goal: &Goal) -> Option<Self> {
    goal.scope.clone().map(Self::Scope).or(goal.account.map(Self::Account))
  }

  /// The list as the `scope` and `account` columns of a goal hold it.
  pub(super) fn columns(&self) -> (Option<&str>, Option<i64>) {
    match self {
      Self::Scope(scope) => (Some(scope), None),
      Self::Account(account) => (None, Some(*account)),
    }
  }

  /// The list a body names, which is exactly one of a scope and an account.
  pub(super) fn named(scope: Option<&str>, account: Option<i64>) -> Result<Self, Refusal> {
    match (scope, account) {
      (Some(scope), None) => {
        filled("scope", scope)?;
        Ok(Self::Scope(scope.to_owned()))
      }
      (None, Some(account)) => Ok(Self::Account(account)),
      _ => Err(Refusal::bad_request("A goal names a scope or an account, one of the two.")),
    }
  }
}

/// A title or a why, its runs of space made one, held to its length.
fn words(field: &str, text: &str, least: usize, most: usize) -> Result<String, Refusal> {
  if text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')) {
    return Err(Refusal::bad_request(format!("The {field} holds control characters.")));
  }
  let kept = text.split_whitespace().collect::<Vec<_>>().join(" ");
  let count = kept.chars().count();
  if count < least {
    return Err(Refusal::bad_request(format!("The {field} is empty.")));
  }
  if count > most {
    return Err(Refusal::bad_request(format!("The {field} is over {most} characters.")));
  }
  Ok(kept)
}

fn title_of(text: &str) -> Result<String, Refusal> {
  words("title", text, 1, 200)
}

fn why_of(text: &str) -> Result<String, Refusal> {
  words("why", text, 0, 1000)
}

/// The repositories chosen, each once and in the order given.
fn chosen(repositories: Vec<String>) -> Result<Vec<String>, Refusal> {
  let mut kept = Vec::new();
  for repository in repositories {
    filled("repository", &repository)?;
    if !kept.contains(&repository) {
      kept.push(repository);
    }
  }
  Ok(kept)
}

fn goal_from(row: &SqliteRow) -> Result<Goal, Refusal> {
  Ok(Goal {
    id: row.try_get("id")?,
    scope: row.try_get("scope")?,
    account: row.try_get("account")?,
    title: row.try_get("title")?,
    why: row.try_get("why")?,
    due_at: row.try_get("due_at")?,
    state: stored(row.try_get("state")?, GoalState::parse)?,
    position: row.try_get("position")?,
    repositories: from_json(row.try_get("repositories")?)?,
    set_by: row.try_get("set_by")?,
    set_at: row.try_get("set_at")?,
    changed_at: row.try_get("changed_at")?,
    progress: GoalProgress::default(),
    items: None,
  })
}

pub(super) async fn find_goal(tx: &mut Tx, id: &str) -> Result<Option<Goal>, Refusal> {
  sqlx::query(&format!("SELECT {GOAL_COLUMNS} FROM goals WHERE id = $1"))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .map(|row| goal_from(&row))
    .transpose()
}

fn missing(id: &str) -> Refusal {
  Refusal::not_found(format!("No goal {id:?} stands."))
}

/// Writes a goal's row, over the one of its key where one stands.
async fn save_goal(tx: &mut Tx, goal: &Goal) -> Result<(), Refusal> {
  sqlx::query(&format!(
    "INSERT OR REPLACE INTO goals ({GOAL_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"
  ))
  .bind(&goal.id)
  .bind(&goal.scope)
  .bind(goal.account)
  .bind(&goal.title)
  .bind(&goal.why)
  .bind(goal.due_at)
  .bind(goal.state.as_str())
  .bind(goal.position)
  .bind(to_json(&goal.repositories))
  .bind(&goal.set_by)
  .bind(goal.set_at)
  .bind(goal.changed_at)
  .execute(&mut **tx)
  .await?;
  Ok(())
}

/// Counts each goal's progress over the items of its own list that name it, and lists them where `listed`.
async fn with_items(tx: &mut Tx, goals: &mut [Goal], listed: bool) -> Result<(), Refusal> {
  if goals.is_empty() {
    return Ok(());
  }
  let mut select: QueryBuilder<Sqlite> = QueryBuilder::new(format!(
    "SELECT id, title, state, labels, scope, account FROM items WHERE json_extract(labels, '$.{GOAL_LABEL}') IN ("
  ));
  let mut ids = select.separated(", ");
  for goal in goals.iter() {
    ids.push_bind(goal.id.clone());
  }
  select.push(") ORDER BY priority, position, id");
  let mut held = Vec::new();
  for row in select.build().fetch_all(&mut **tx).await? {
    let list = GoalList::of_item(row.try_get("scope")?, row.try_get("account")?);
    let item = GoalItem {
      id: row.try_get("id")?,
      title: row.try_get("title")?,
      state: stored(row.try_get("state")?, ItemState::parse)?,
      labels: from_json::<Labels>(row.try_get("labels")?)?,
    };
    held.push((list, item));
  }
  for goal in goals {
    let list = GoalList::of_goal(goal);
    let own: Vec<&GoalItem> = held
      .iter()
      .filter(|(of, item)| *of == list && item.labels.get(GOAL_LABEL) == Some(&goal.id))
      .map(|(_, item)| item)
      .collect();
    goal.progress = GoalProgress {
      done: own.iter().filter(|item| item.state == ItemState::Done).count() as i64,
      total: own
        .iter()
        .filter(|item| !matches!(item.state, ItemState::Dropped | ItemState::Merged))
        .count() as i64,
    };
    goal.items = listed.then(|| own.into_iter().cloned().collect());
  }
  Ok(())
}

/// Tells a goal as it stands, under its scope where it has one.
async fn told(tx: &mut Tx, now: i64, kind: EventKind, goal: &Goal) -> Result<(), Refusal> {
  let keys = EventKeys {
    scope: goal.scope.clone(),
    ..EventKeys::default()
  };
  emit(tx, now, kind.as_str(), goal, &keys).await?;
  Ok(())
}

async fn delete_goal_row(tx: &mut Tx, id: &str, scope: Option<String>, now: i64) -> Result<(), Refusal> {
  sqlx::query("DELETE FROM goals WHERE id = $1").bind(id).execute(&mut **tx).await?;
  let keys = EventKeys {
    scope,
    ..EventKeys::default()
  };
  emit(tx, now, EventKind::GoalDeleted.as_str(), &json!({ "id": id }), &keys).await?;
  Ok(())
}

/// Deletes every goal of the scope's list, each told as deleted.
pub(super) async fn delete_goals_of(tx: &mut Tx, scope: &str, now: i64) -> Result<(), Refusal> {
  let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM goals WHERE scope = $1 ORDER BY position, id")
    .bind(scope)
    .fetch_all(&mut **tx)
    .await?;
  for id in ids {
    delete_goal_row(tx, &id, Some(scope.to_owned()), now).await?;
  }
  Ok(())
}

impl Store {
  /// The goals the filters pick out, in their lists' order.
  pub async fn goals(&self, query: &GoalQuery) -> Result<Vec<Goal>, Refusal> {
    let mut select: QueryBuilder<Sqlite> =
      QueryBuilder::new(format!("SELECT {GOAL_COLUMNS} FROM goals WHERE 1 = 1"));
    if let Some(scope) = &query.scope {
      select.push(" AND scope = ").push_bind(scope.clone());
    }
    if let Some(account) = query.account {
      select.push(" AND account = ").push_bind(account);
    }
    if let Some(state) = query.state {
      select.push(" AND state = ").push_bind(state.as_str());
    }
    select.push(" ORDER BY position, id");
    let mut tx = self.begin().await?;
    let rows = select.build().fetch_all(&mut *tx).await?;
    let mut goals = rows.iter().map(goal_from).collect::<Result<Vec<_>, _>>()?;
    with_items(&mut tx, &mut goals, query.items.unwrap_or(false)).await?;
    tx.commit().await?;
    Ok(goals)
  }

  /// One goal, with the items naming it where `listed`.
  pub async fn goal(&self, id: &str, listed: bool) -> Result<Goal, Refusal> {
    let mut tx = self.begin().await?;
    let mut goal = find_goal(&mut tx, id).await?.ok_or_else(|| missing(id))?;
    with_items(&mut tx, std::slice::from_mut(&mut goal), listed).await?;
    tx.commit().await?;
    Ok(goal)
  }

  /// Sets a new goal. An account's is kept only once `own` has written the account's person as its owner.
  pub async fn create_goal(
    &self,
    new: NewGoal,
    caller: &Caller,
    own: impl AsyncFnOnce(&str, i64) -> Result<(), Refusal>,
  ) -> Result<Goal, Refusal> {
    let list = GoalList::named(new.scope.as_deref(), new.account)?;
    let title = title_of(&new.title)?;
    let why = why_of(&new.why)?;
    let repositories = chosen(new.repositories)?;
    let now = self.now();
    let mut tx = self.begin().await?;
    let id: String = sqlx::query_scalar("SELECT lower(hex(randomblob(10)))").fetch_one(&mut *tx).await?;
    let position = match new.position {
      Some(position) => position,
      None => {
        sqlx::query_scalar(
          "SELECT COALESCE(MAX(position), 0.0) + 1.0 FROM goals WHERE scope IS $1 AND account IS $2",
        )
        .bind(&new.scope)
        .bind(new.account)
        .fetch_one(&mut *tx)
        .await?
      }
    };
    let goal = Goal {
      id,
      scope: new.scope,
      account: new.account,
      title,
      why,
      due_at: new.due_at,
      state: GoalState::Planned,
      position,
      repositories,
      set_by: new.set_by.or_else(|| caller.name.clone()).unwrap_or_default(),
      set_at: now,
      changed_at: now,
      progress: GoalProgress::default(),
      items: None,
    };
    save_goal(&mut tx, &goal).await?;
    told(&mut tx, now, EventKind::GoalCreated, &goal).await?;
    if let GoalList::Account(account) = list {
      own(&goal.id, account).await?;
    }
    self.commit(tx).await?;
    Ok(goal)
  }

  /// Writes a goal whole under `id`, as it is given; one that stands so already is left as it is.
  pub async fn put_goal(
    &self,
    id: &str,
    whole: GoalWhole,
    own: impl AsyncFnOnce(&str, i64) -> Result<(), Refusal>,
  ) -> Result<Goal, Refusal> {
    if !well_named(id) {
      return Err(Refusal::bad_request(format!(
        "The goal id {id:?} is not 1 to 64 letters, digits, dots, underscores and hyphens."
      )));
    }
    let list = GoalList::named(whole.scope.as_deref(), whole.account)?;
    title_of(&whole.title)?;
    why_of(&whole.why)?;
    let mut goal = Goal {
      id: id.to_owned(),
      scope: whole.scope,
      account: whole.account,
      title: whole.title,
      why: whole.why,
      due_at: whole.due_at,
      state: whole.state,
      position: whole.position,
      repositories: whole.repositories,
      set_by: whole.set_by,
      set_at: whole.set_at,
      changed_at: whole.changed_at,
      progress: GoalProgress::default(),
      items: None,
    };
    let now = self.now();
    let mut tx = self.begin().await?;
    let standing = find_goal(&mut tx, id).await?;
    if standing.as_ref().and_then(GoalList::of_goal).is_some_and(|of| of != list) {
      return Err(Refusal::conflict(format!("The goal {id:?} stands in another list.")));
    }
    if let GoalList::Account(account) = list {
      own(id, account).await?;
    }
    let kind = match &standing {
      None => Some(EventKind::GoalCreated),
      Some(standing) if *standing != goal => Some(EventKind::GoalChanged),
      Some(_) => None,
    };
    if kind.is_some() {
      save_goal(&mut tx, &goal).await?;
    }
    with_items(&mut tx, std::slice::from_mut(&mut goal), false).await?;
    if let Some(kind) = kind {
      told(&mut tx, now, kind, &goal).await?;
    }
    self.commit(tx).await?;
    Ok(goal)
  }

  pub async fn change_goal(&self, id: &str, change: GoalChange) -> Result<Goal, Refusal> {
    let title = change.title.as_deref().map(title_of).transpose()?;
    let why = change.why.as_deref().map(why_of).transpose()?;
    let repositories = change.repositories.map(|given| chosen(given.unwrap_or_default())).transpose()?;
    let now = self.now();
    let mut tx = self.begin().await?;
    let mut goal = find_goal(&mut tx, id).await?.ok_or_else(|| missing(id))?;
    goal.title = title.unwrap_or(goal.title);
    goal.why = why.unwrap_or(goal.why);
    goal.due_at = change.due_at.unwrap_or(goal.due_at);
    goal.state = change.state.unwrap_or(goal.state);
    goal.position = change.position.unwrap_or(goal.position);
    goal.repositories = repositories.unwrap_or(goal.repositories);
    goal.changed_at = now;
    save_goal(&mut tx, &goal).await?;
    with_items(&mut tx, std::slice::from_mut(&mut goal), false).await?;
    told(&mut tx, now, EventKind::GoalChanged, &goal).await?;
    self.commit(tx).await?;
    Ok(goal)
  }

  /// Deletes a goal; the items naming it keep their label and stand on their own.
  pub async fn delete_goal(&self, id: &str) -> Result<(), Refusal> {
    let now = self.now();
    let mut tx = self.begin().await?;
    let goal = find_goal(&mut tx, id).await?.ok_or_else(|| missing(id))?;
    delete_goal_row(&mut tx, id, goal.scope, now).await?;
    self.commit(tx).await
  }
}
