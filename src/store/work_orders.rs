//! Work orders and the tasks their steps make (docs/api.md, "Work orders and tasks").

use std::collections::HashSet;

use bmo_job_client::{
  Code, EventKind, GivenStep, Item, ItemState, NewStep, Page, Step, Task, TaskAfter, TaskChange, TaskQuery,
  TaskState, WorkOrder, WorkOrderBody, WorkOrderChange, WorkOrderState,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use super::events::{EventKeys, emit, key_alone};
use super::items::{find_item, item_at, item_keys};
use super::{Store, Tx, filled, from_json, page_limit, paged, stored, to_json};
use crate::access::Caller;
use crate::refusal::Refusal;

const TASK_COLUMNS: &str = "id, item_id, stage, title, repository, examined, state, assignee_name, after_item_id, after_repository, changed_at";

/// The work order's own columns, in the order `work_order_from` reads them.
const ORDER_COLUMNS: &str = "item_id, purpose, directive, steps, live_stage, open, state, changed_at";

/// The plan's steps whole, which the work order's answer carries on its tasks instead (docs/api.md, "Work orders
/// and tasks"): a save rewrites the column whole, so every change of an order reads the plan it leaves alone, and
/// an item with no work order of its own has no plan at all.
async fn steps_whole(tx: &mut Tx, item_id: i64) -> Result<Vec<Step>, Refusal> {
  let Some(raw) = sqlx::query_scalar::<_, String>("SELECT steps FROM work_orders WHERE item_id = $1")
    .bind(item_id)
    .fetch_optional(&mut **tx)
    .await?
  else {
    return Ok(Vec::new());
  };
  from_json(&raw)
}

/// Why a plan is refused as the work order saves it, judged once on the steps and the mark a save leaves
/// together: either may be given without the other, and the order keeps the mark that stood where a save names
/// none. The mark must name a stage the plan holds, and the plan must end where its work is examined — its last
/// step, and the step before the first one that works on the live system, are where somebody looks at the work,
/// since a step left unexamined runs on by itself and an unexamined change would go live (docs/api.md, "Work
/// orders and tasks").
fn refuse_the_plan_as_saved(steps: &[Step], live_stage: Option<i64>) -> Result<(), Refusal> {
  if let Some(stage) = live_stage
    && (stage < 1 || stage as u64 > steps.len() as u64)
  {
    return Err(Refusal::bad_request(format!(
      "The plan holds {} step{}, so no stage {stage} of it works on the live system.",
      steps.len(),
      if steps.len() == 1 { "" } else { "s" }
    )));
  }

  if let Some(last) = steps.last().filter(|step| !step.examined) {
    return Err(Refusal::bad_request(format!(
      "The plan's last step, {} ({}), is not examined, so nothing would look at the work where the plan ends. Examine it, or end the plan at an examined step.",
      steps.len(),
      last.title
    )));
  }

  // The step before the one that works on the live system, where the plan has one: a plan whose first step is
  // the live one has nothing before it to examine and is taken as it stands.
  let Some(previous) = live_stage.map(|stage| stage - 1).filter(|previous| *previous >= 1) else {
    return Ok(());
  };
  let place = usize::try_from(previous - 1).expect("a stage counts from one");
  if steps.get(place).is_some_and(|step| !step.examined) {
    return Err(Refusal::bad_request(format!(
      "Step {previous} ({}), the step before the one that works on the live system, is not examined, so the change would go live unexamined. Examine it.",
      steps[place].title
    )));
  }

  Ok(())
}

fn work_order_from(row: &SqliteRow) -> Result<WorkOrder, Refusal> {
  let steps: Vec<Step> = from_json(row.try_get::<&str, _>("steps")?)?;
  Ok(WorkOrder {
    item_id: row.try_get("item_id")?,
    purpose: row.try_get("purpose")?,
    directive: row.try_get("directive")?,
    steps: steps.into_iter().map(|step| step.title).collect(),
    live_stage: row.try_get("live_stage")?,
    open: row.try_get("open")?,
    state: stored(row.try_get("state")?, WorkOrderState::parse)?,
    changed_at: row.try_get("changed_at")?,
  })
}

fn task_from(row: &SqliteRow) -> Result<Task, Refusal> {
  Ok(Task {
    id: row.try_get("id")?,
    item_id: row.try_get("item_id")?,
    stage: row.try_get("stage")?,
    title: row.try_get("title")?,
    repository: row.try_get("repository")?,
    examined: row.try_get("examined")?,
    state: stored(row.try_get("state")?, TaskState::parse)?,
    assignee_name: row.try_get("assignee_name")?,
    after: after_from(row)?,
    changed_at: row.try_get("changed_at")?,
  })
}

/// The work a task's step waits on, kept as its item and repository, both null where it waits on none.
fn after_from(row: &SqliteRow) -> Result<Option<TaskAfter>, Refusal> {
  let item_id: Option<i64> = row.try_get("after_item_id")?;
  let repository: Option<String> = row.try_get("after_repository")?;
  Ok(item_id.zip(repository).map(|(item_id, repository)| TaskAfter {
    item_id,
    repository,
  }))
}

/// The work a task of `item_id` is given to wait on: a repository named, and another item that stands
/// (docs/api.md, "Work orders and tasks").
async fn after_read(tx: &mut Tx, item_id: i64, after: &TaskAfter) -> Result<(), Refusal> {
  filled("repository", &after.repository)?;
  if after.item_id == item_id {
    return Err(Refusal::conflict(format!(
      "A step of item {item_id} cannot wait on item {item_id} itself."
    )));
  }
  if find_item(tx, after.item_id).await?.is_none() {
    return Err(Refusal::new(
      Code::UnknownItem,
      format!("There is no item {} for the step to wait on.", after.item_id),
    ));
  }
  Ok(())
}

async fn find_work_order(tx: &mut Tx, item_id: i64) -> Result<Option<WorkOrder>, Refusal> {
  let row = sqlx::query(&format!("SELECT {ORDER_COLUMNS} FROM work_orders WHERE item_id = $1"))
    .bind(item_id)
    .fetch_optional(&mut **tx)
    .await?;
  row.as_ref().map(work_order_from).transpose()
}

/// The item and its work order, or a refusal saying which is missing.
async fn work_order_at(tx: &mut Tx, item_id: i64) -> Result<(Item, WorkOrder), Refusal> {
  let item = item_at(tx, item_id).await?;
  let order = find_work_order(tx, item_id)
    .await?
    .ok_or_else(|| Refusal::not_found(format!("The item {item_id} has no work order.")))?;
  Ok((item, order))
}

async fn tasks_of(tx: &mut Tx, item_id: i64) -> Result<Vec<Task>, Refusal> {
  let rows =
    sqlx::query(&format!("SELECT {TASK_COLUMNS} FROM tasks WHERE item_id = $1 ORDER BY stage, id"))
      .bind(item_id)
      .fetch_all(&mut **tx)
      .await?;
  rows.iter().map(task_from).collect()
}

async fn task_at(tx: &mut Tx, item_id: i64, task_id: i64) -> Result<Task, Refusal> {
  let row = sqlx::query(&format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = $1 AND item_id = $2"))
    .bind(task_id)
    .bind(item_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| Refusal::not_found(format!("The item {item_id} has no task {task_id}.")))?;
  task_from(&row)
}

/// Steps as a work order takes them, written as lines or whole: none with empty words, a title taken once at its
/// first place since a step's title names its task, and no step naming several repositories, since one step
/// changes one repository or none (docs/api.md, "Work orders and tasks").
fn steps_taken(given: Vec<GivenStep>) -> Result<Vec<Step>, Refusal> {
  let mut seen = HashSet::new();
  let mut taken = Vec::with_capacity(given.len());
  for given in given {
    let step = given.step();
    filled("title", &step.title)?;
    if let Some(repository) = &step.repository {
      refuse_several_repositories(repository)?;
    }
    if seen.insert(step.title.clone()) {
      taken.push(step);
    }
  }
  Ok(taken)
}

/// Why a step's repository is refused where it names more than one: the examination of a bundle of steps says
/// what it covers, which holds only while one step changes one repository.
fn refuse_several_repositories(repository: &str) -> Result<(), Refusal> {
  let one = !repository.chars().any(|name| name == ',' || name.is_whitespace());
  if repository.trim().is_empty() || !one {
    return Err(Refusal::bad_request(format!(
      "A step changes one repository or none; {repository:?} names several. Split the step."
    )));
  }
  Ok(())
}

/// Why a plan is refused from a caller that does not supervise the work while the item is leased: the holder
/// works in the plan it was given, so only the caller that examines the work rewrites it (docs/api.md, "Work
/// orders and tasks"). A plan written again exactly as it stands asks for no change and is not refused.
fn refuse_an_unsupervised_plan(
  item: &Item,
  caller: &Caller,
  given: &[Step],
  standing: &[Step],
) -> Result<(), Refusal> {
  if item.state != ItemState::Leased || caller.supervises || given == standing {
    return Ok(());
  }

  Err(
    Refusal::new(
      Code::StepsSupervisor,
      format!(
        "Item {}'s work is under way on the plan it was given, so its steps are not this caller's to rewrite.",
        item.id
      ),
    )
    .who_may("a caller the settings mark as supervising the work")
    .next("Add one step behind the plan, which any caller may, or leave the plan to the supervisor."),
  )
}

/// The stage of the last step of the plan the work has reached: the highest stage of the plan holding a task
/// that is done, skipped or current, or none where the work has reached nothing. A task standing at a stage the
/// plan holds no step for is no step of the plan and reaches nothing.
fn reached_through(standing: &[Task], plan: &[Step]) -> i64 {
  let begun: HashSet<i64> = standing
    .iter()
    .filter(|task| task.state != TaskState::Waiting)
    .map(|task| task.stage)
    .collect();
  plan
    .iter()
    .enumerate()
    .map(|(place, _)| i64::try_from(place + 1).expect("a plan of usize steps counts into an i64 stage"))
    .filter(|stage| begun.contains(stage))
    .max()
    .unwrap_or(0)
}

/// Why a plan is refused where it reaches past the work: while the item is leased, every step up to the last one
/// the work has reached keeps its place, its words and its fields (docs/api.md, "Work orders and tasks"). Every
/// step after it is not begun and is free to change.
fn refuse_passing_a_reached_step(
  item: &Item,
  standing: &[Task],
  given: &[Step],
  plan: &[Step],
) -> Result<(), Refusal> {
  let reached = reached_through(standing, plan);

  for stage in 1..=reached {
    let Some(task) = standing.iter().find(|task| task.stage == stage) else {
      continue;
    };
    let place = usize::try_from(stage - 1).expect("a stage counts from one");
    let stands = |what: &str| {
      Refusal::conflict(format!(
        "Item {}'s step {stage} ({}) is {}, so the plan stands up to it while the item is leased. {}",
        item.id, task.title, task.state, what
      ))
      .next(format!("Change the steps after stage {reached} only."))
    };
    match given.get(place) {
      Some(step)
        if step.title == task.title
          && step.repository == task.repository
          && step.examined == task.examined => {}
      Some(step) => {
        return Err(stands(&format!(
          "The plan given would put ({}, {}) there.",
          step.title,
          step.repository.as_deref().unwrap_or("no repository")
        )));
      }
      None => {
        return Err(stands(&format!(
          "The plan given holds {} step{}, ending before it.",
          given.len(),
          if given.len() == 1 { "" } else { "s" }
        )));
      }
    }
  }

  Ok(())
}

/// Makes the tasks match the steps: a task whose title stands among them keeps its key, state, assignee and what
/// it waits on and takes the step's stage, repository and examination, a new step makes a waiting task, and a
/// task whose title is gone goes.
async fn rebuild_tasks(
  tx: &mut Tx,
  item: &Item,
  caller: &Caller,
  given: &[Step],
  standing_plan: &[Step],
  now: i64,
) -> Result<(), Refusal> {
  let keys = item_keys(item);
  let tasks = tasks_of(tx, item.id).await?;
  // The plan its job runs in is held while a job holds the item: a leased item's steps are a supervising
  // caller's to change, and only ahead of the work (docs/api.md, "Work orders and tasks"). Both judgements are
  // made before anything is written, so a refused save leaves the plan and its tasks as they stood.
  if item.state == ItemState::Leased {
    refuse_an_unsupervised_plan(item, caller, given, standing_plan)?;
    refuse_passing_a_reached_step(item, &tasks, given, standing_plan)?;
  }
  for (place, step) in given.iter().enumerate() {
    let stage = place as i64 + 1;
    match tasks.iter().find(|task| task.title == step.title) {
      Some(task)
        if task.stage == stage && task.repository == step.repository && task.examined == step.examined => {}
      Some(task) => {
        sqlx::query(
          "UPDATE tasks SET stage = $1, repository = $2, examined = $3, changed_at = $4 WHERE id = $5",
        )
        .bind(stage)
        .bind(&step.repository)
        .bind(step.examined)
        .bind(now)
        .bind(task.id)
        .execute(&mut **tx)
        .await?;
        let moved = Task {
          stage,
          repository: step.repository.clone(),
          examined: step.examined,
          changed_at: now,
          ..task.clone()
        };
        emit(tx, now, EventKind::TaskChanged.as_str(), &moved, &keys).await?;
      }
      None => {
        make_task(tx, item.id, stage, step, None, now, &keys).await?;
      }
    }
  }
  let titles: HashSet<&str> = given.iter().map(|step| step.title.as_str()).collect();
  for task in tasks.iter().filter(|task| !titles.contains(task.title.as_str())) {
    sqlx::query("DELETE FROM tasks WHERE id = $1").bind(task.id).execute(&mut **tx).await?;
    emit(tx, now, EventKind::TaskChanged.as_str(), &key_alone(task.id, Some(item.id)), &keys).await?;
  }
  Ok(())
}

/// Makes a waiting task of a step and tells it.
async fn make_task(
  tx: &mut Tx,
  item_id: i64,
  stage: i64,
  step: &Step,
  after: Option<TaskAfter>,
  now: i64,
  keys: &EventKeys,
) -> Result<Task, Refusal> {
  let id: i64 = sqlx::query_scalar(
    "INSERT INTO tasks (item_id, stage, title, repository, examined, state, after_item_id, after_repository, \
     changed_at) VALUES ($1, $2, $3, $4, $5, 'waiting', $6, $7, $8) RETURNING id",
  )
  .bind(item_id)
  .bind(stage)
  .bind(&step.title)
  .bind(&step.repository)
  .bind(step.examined)
  .bind(after.as_ref().map(|after| after.item_id))
  .bind(after.as_ref().map(|after| after.repository.as_str()))
  .bind(now)
  .fetch_one(&mut **tx)
  .await?;
  let made = Task {
    id,
    item_id,
    stage,
    title: step.title.clone(),
    repository: step.repository.clone(),
    examined: step.examined,
    state: TaskState::Waiting,
    assignee_name: None,
    after,
    changed_at: now,
  };
  emit(tx, now, EventKind::TaskChanged.as_str(), &made, keys).await?;
  Ok(made)
}

/// What the directive of an order made for `item` says: the item's own goal, or the brief of an item raised
/// before the goal was a field of its own (docs/api.md, Items, "Its three texts").
fn order_directive(item: &Item) -> String {
  item.goal.clone().unwrap_or_else(|| item.brief.clone())
}

/// Saves the plan a rewrite of an item carries, inside `tx`, with every judgement a save of the work order makes
/// and none of its own: the order is made where the item has none, its purpose the item's title and its directive
/// the item's own words, and its state stands where it stands. Answers the order as it now stands.
pub(crate) async fn save_plan_in(
  tx: &mut Tx,
  item: &Item,
  caller: &Caller,
  steps: Vec<GivenStep>,
  open: Option<bool>,
  live_stage: Option<Option<i64>>,
  now: i64,
) -> Result<WorkOrder, Refusal> {
  let steps = steps_taken(steps)?;
  // The plan as it stands, whole, which is what a leased item's caller is asked to leave alone.
  let standing = steps_whole(tx, item.id).await?;
  let titles: Vec<String> = steps.iter().map(|step| step.title.clone()).collect();
  let order = match find_work_order(tx, item.id).await? {
    Some(order) => WorkOrder {
      steps: titles,
      open: open.unwrap_or(order.open),
      live_stage: live_stage.unwrap_or(order.live_stage),
      changed_at: now,
      ..order
    },
    None => WorkOrder {
      item_id: item.id,
      purpose: item.title.clone(),
      directive: order_directive(item),
      steps: titles,
      open: open.unwrap_or(false),
      live_stage: live_stage.flatten(),
      state: WorkOrderState::Draft,
      changed_at: now,
    },
  };
  refuse_the_plan_as_saved(&steps, order.live_stage)?;
  save_work_order(tx, &order, &steps).await?;
  rebuild_tasks(tx, item, caller, &steps, &standing, now).await?;
  emit(tx, now, EventKind::WorkOrderChanged.as_str(), &order, &item_keys(item)).await?;
  Ok(order)
}

/// Writes the order whole with the plan whole: the answer's `steps` are the titles, while the column keeps what
/// each step carries.
async fn save_work_order(tx: &mut Tx, order: &WorkOrder, steps: &[Step]) -> Result<(), Refusal> {
  sqlx::query(
    "INSERT INTO work_orders (item_id, purpose, directive, steps, live_stage, open, state, changed_at) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
     ON CONFLICT (item_id) DO UPDATE SET purpose = excluded.purpose, directive = excluded.directive, \
     steps = excluded.steps, live_stage = excluded.live_stage, open = excluded.open, state = excluded.state, \
     changed_at = excluded.changed_at",
  )
  .bind(order.item_id)
  .bind(&order.purpose)
  .bind(&order.directive)
  .bind(to_json(steps))
  .bind(order.live_stage)
  .bind(order.open)
  .bind(order.state.as_str())
  .bind(order.changed_at)
  .execute(&mut **tx)
  .await?;
  Ok(())
}

impl Store {
  pub async fn work_order(&self, item_id: i64) -> Result<WorkOrder, Refusal> {
    let mut tx = self.begin().await?;
    let (_, order) = work_order_at(&mut tx, item_id).await?;
    tx.commit().await?;
    Ok(order)
  }

  /// Saves the item's work order whole; answers it and whether it is new. On a leased item the steps are a
  /// supervising caller's to change, and only ahead of the work.
  pub async fn put_work_order(
    &self,
    item_id: i64,
    body: WorkOrderBody,
    caller: &Caller,
  ) -> Result<(WorkOrder, bool), Refusal> {
    let WorkOrderBody {
      purpose,
      directive,
      steps,
      open,
      state: asked,
      live_stage,
    } = body;
    let steps = steps_taken(steps)?;
    let now = self.now();
    let mut tx = self.begin().await?;
    let item = item_at(&mut tx, item_id).await?;
    // The plan as it stands, whole, which is what a leased item's caller is asked to leave alone.
    let standing = steps_whole(&mut tx, item_id).await?;
    let stood = find_work_order(&mut tx, item_id).await?;
    let made = stood.is_none();
    let stood = stood.map(|order| (order.state, order.live_stage));
    let state = asked.or(stood.map(|(state, _)| state)).unwrap_or(WorkOrderState::Draft);
    let order = WorkOrder {
      item_id,
      purpose,
      directive,
      steps: steps.iter().map(|step| step.title.clone()).collect(),
      open,
      // The mark of the stage that works on the live system is the plan's, not its words: a save that names
      // none keeps the one that stood, which is how a mark set on a saved order survives a re-save.
      live_stage: live_stage.or(stood.and_then(|(_, live_stage)| live_stage)),
      state,
      changed_at: now,
    };
    // Judged on the plan and the mark as this save leaves them, which is where a save naming no mark keeps the
    // one that stood.
    refuse_the_plan_as_saved(&steps, order.live_stage)?;
    save_work_order(&mut tx, &order, &steps).await?;
    rebuild_tasks(&mut tx, &item, caller, &steps, &standing, now).await?;
    emit(&mut tx, now, EventKind::WorkOrderChanged.as_str(), &order, &item_keys(&item)).await?;
    self.commit(tx).await?;
    Ok((order, made))
  }

  /// Changes the item's work order, its state by the moves allowed. Its steps, on a leased item, are a
  /// supervising caller's to change, and only ahead of the work.
  pub async fn change_work_order(
    &self,
    item_id: i64,
    change: WorkOrderChange,
    caller: &Caller,
  ) -> Result<WorkOrder, Refusal> {
    let asked = change.steps.map(steps_taken).transpose()?;
    let open = change.open;
    // The plan and its mark are judged once, together, as this change leaves them: either may be given without
    // the other, and the order keeps the mark standing where this change names none.
    let marks_given = asked.is_some() || change.live_stage.is_some();
    let now = self.now();
    let mut tx = self.begin().await?;
    let (item, mut order) = work_order_at(&mut tx, item_id).await?;
    // The plan whole, which the answer's titles do not carry: the save writes it again even where this change
    // leaves the steps alone.
    let standing = steps_whole(&mut tx, item_id).await?;
    let mut steps = standing.clone();
    if let Some(state) = change.state
      && state != order.state
    {
      if !order.state.may_move_to(state) {
        return Err(Refusal::conflict(format!("A work order {} cannot move to {}.", order.state, state)));
      }
      order.state = state;
    }
    if let Some(purpose) = change.purpose {
      order.purpose = purpose;
    }
    if let Some(directive) = change.directive {
      order.directive = directive;
    }
    if let Some(given) = asked {
      steps = given;
      order.steps = steps.iter().map(|step| step.title.clone()).collect();
      rebuild_tasks(&mut tx, &item, caller, &steps, &standing, now).await?;
    }
    if let Some(open) = open {
      order.open = open;
    }
    // The mark is the plan's, not its words, so any caller moves it at any time, while its steps move only ahead
    // of the work and from a supervising caller: it is how a plan written without one takes it, and how one
    // written with it loses it.
    if let Some(live_stage) = change.live_stage {
      order.live_stage = live_stage;
    }
    if marks_given {
      refuse_the_plan_as_saved(&steps, order.live_stage)?;
    }
    order.changed_at = now;
    save_work_order(&mut tx, &order, &steps).await?;
    emit(&mut tx, now, EventKind::WorkOrderChanged.as_str(), &order, &item_keys(&item)).await?;
    self.commit(tx).await?;
    Ok(order)
  }

  /// Adds one step behind the item's plan, whether or not the item is leased, and answers its task. Where the item
  /// has no work order, one is made of its title, its brief and the standing work as the first step.
  pub async fn add_step(&self, item_id: i64, step: NewStep) -> Result<Task, Refusal> {
    let NewStep {
      title,
      repository,
      examined,
      after,
      standing,
    } = step;
    let step = Step {
      title,
      repository,
      examined,
    };
    filled("title", &step.title)?;
    if let Some(repository) = &step.repository {
      refuse_several_repositories(repository)?;
    }
    // The step is added behind the plan, so it becomes its last: a plan still ends where its work is examined.
    if !step.examined {
      return Err(Refusal::bad_request(format!(
        "The plan's last step, {}, would be unexamined, so nothing would look at the work where the plan ends. \
         Examine it, or end the plan at an examined step.",
        step.title
      )));
    }
    let now = self.now();
    let mut tx = self.begin().await?;
    let item = item_at(&mut tx, item_id).await?;
    let keys = item_keys(&item);
    let (mut order, standing) = match find_work_order(&mut tx, item_id).await? {
      Some(order) => (order, None),
      None => {
        let standing = standing.ok_or_else(|| {
          Refusal::new(Code::StandingRequired, format!("Item {item_id} has no work order.")).next(
            "Send the step again with standing, the work already under way, which becomes the first step.",
          )
        })?;
        filled("standing", &standing)?;
        let order = WorkOrder {
          item_id,
          purpose: item.title.clone(),
          directive: order_directive(&item),
          steps: vec![standing.clone()],
          open: false,
          live_stage: None,
          state: WorkOrderState::Draft,
          changed_at: now,
        };
        let standing = Step {
          title: standing,
          repository: None,
          examined: true,
        };
        (order, Some(standing))
      }
    };
    if order.state == WorkOrderState::Done {
      return Err(Refusal::conflict("The work order is done; reopen it to add a step."));
    }
    let made = standing.is_some();
    let mut steps = match standing {
      Some(standing) => vec![standing],
      None => steps_whole(&mut tx, item_id).await?,
    };
    if steps.iter().any(|held| held.title == step.title) {
      return Err(Refusal::conflict(format!("The step {:?} stands among the steps already.", step.title)));
    }
    if let Some(after) = &after {
      after_read(&mut tx, item_id, after).await?;
    }
    if made {
      make_task(
        &mut tx,
        item_id,
        1,
        steps.first().expect("the standing step is the first of the plan"),
        None,
        now,
        &keys,
      )
      .await?;
    }
    let stage = steps.len() as i64 + 1;
    let task = make_task(&mut tx, item_id, stage, &step, after, now, &keys).await?;
    steps.push(step);
    order.steps = steps.iter().map(|step| step.title.clone()).collect();
    order.changed_at = now;
    save_work_order(&mut tx, &order, &steps).await?;
    emit(&mut tx, now, EventKind::WorkOrderChanged.as_str(), &order, &keys).await?;
    self.commit(tx).await?;
    Ok(task)
  }

  /// The work order's tasks by stage and key, or only the stage under way.
  pub async fn tasks(&self, item_id: i64, query: &TaskQuery) -> Result<Page<Task>, Refusal> {
    let limit = page_limit(query.limit)?;
    let mut tx = self.begin().await?;
    work_order_at(&mut tx, item_id).await?;
    let mut tasks = tasks_of(&mut tx, item_id).await?;
    tx.commit().await?;
    if query.current == Some(true) {
      let under_way = tasks
        .iter()
        .filter(|task| matches!(task.state, TaskState::Waiting | TaskState::Current))
        .map(|task| task.stage)
        .min();
      tasks.retain(|task| Some(task.stage) == under_way);
    }
    if let Some(after) = query.after {
      let Some(place) = tasks.iter().position(|task| task.id == after) else {
        return Err(Refusal::bad_request(format!("The cursor names no task of this list: {after}.")));
      };
      tasks.drain(..=place);
    }
    tasks.truncate(limit as usize + 1);
    Ok(paged(tasks, limit))
  }

  pub async fn task(&self, item_id: i64, task_id: i64) -> Result<Task, Refusal> {
    let mut tx = self.begin().await?;
    let task = task_at(&mut tx, item_id, task_id).await?;
    tx.commit().await?;
    Ok(task)
  }

  /// Moves a task, unless its work order is done.
  pub async fn change_task(&self, item_id: i64, task_id: i64, change: TaskChange) -> Result<Task, Refusal> {
    if change.stage.is_some_and(|stage| stage < 1) {
      return Err(Refusal::bad_request("A stage is 1 or more."));
    }
    let now = self.now();
    let mut tx = self.begin().await?;
    let (item, order) = work_order_at(&mut tx, item_id).await?;
    let mut task = task_at(&mut tx, item_id, task_id).await?;
    if order.state == WorkOrderState::Done {
      return Err(Refusal::conflict("The work order is done; reopen it to move its tasks."));
    }
    if let Some(state) = change.state {
      task.state = state;
    }
    if let Some(stage) = change.stage {
      task.stage = stage;
    }
    if let Some(assignee) = change.assignee_name {
      task.assignee_name = assignee;
    }
    if let Some(after) = change.after {
      if let Some(given) = &after {
        after_read(&mut tx, item_id, given).await?;
      }
      task.after = after;
    }
    task.changed_at = now;
    sqlx::query(
      "UPDATE tasks SET state = $1, stage = $2, assignee_name = $3, after_item_id = $4, after_repository = $5, \
       changed_at = $6 WHERE id = $7",
    )
    .bind(task.state.as_str())
    .bind(task.stage)
    .bind(&task.assignee_name)
    .bind(task.after.as_ref().map(|after| after.item_id))
    .bind(task.after.as_ref().map(|after| after.repository.as_str()))
    .bind(now)
    .bind(task.id)
    .execute(&mut *tx)
    .await?;
    emit(&mut tx, now, EventKind::TaskChanged.as_str(), &task, &item_keys(&item)).await?;
    self.commit(tx).await?;
    Ok(task)
  }
}
