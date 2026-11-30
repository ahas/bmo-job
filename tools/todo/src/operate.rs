//! The entries that read the queues and the leases, and those that operate the queue: an item's state, place, words
//! and notices, a note taken back, a work order and its tasks moved, a queue paused or opened, a hold added or
//! released, and a lease broken (docs/tools.md, 「Items, work orders and tasks」 and 「The queue, its holds and its
//! leases」). Each change is judged by the session's record first (`tool_call::operator`), then made through the
//! shared operations `bmo-job` also makes.

use serde::Deserialize;
use serde_json::Value;

use tool_call::item_changes::{self, Change, Place};
use tool_call::work_orders::{self, OrderChange};
use tool_call::{Answer, Handed, Refused, Service, item_named, leases, operator, queues, turn_agent};

/// The entries this module answers, as the manifest declares them.
pub const ENTRIES: [&str; 11] = [
  "queue_list",
  "queue_show",
  "queue_set",
  "queue_hold_add",
  "queue_hold_remove",
  "lease_list",
  "lease_show",
  "lease_remove",
  "todo_note_remove",
  "work_order_set",
  "work_order_task_set",
];

#[derive(Debug, Deserialize)]
struct QueueArgs {
  queue: String,
}

#[derive(Debug, Deserialize)]
struct QueueSetArgs {
  queue: String,
  state: String,
}

#[derive(Debug, Deserialize)]
struct HoldAddArgs {
  queue: String,
  reason: String,
  #[serde(default)]
  until: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct HoldRemoveArgs {
  queue: String,
  hold: i64,
}

#[derive(Debug, Default, Deserialize)]
struct LeaseListArgs {
  #[serde(default)]
  holder: Option<String>,
  #[serde(default)]
  queue: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LeaseArgs {
  lease: i64,
}

#[derive(Debug, Deserialize)]
struct NoteRemoveArgs {
  item: String,
  note: i64,
}

#[derive(Debug, Deserialize)]
struct OrderArgs {
  item: String,
  #[serde(default)]
  state: Option<String>,
  #[serde(default)]
  purpose: Option<String>,
  #[serde(default)]
  directive: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TaskArgs {
  item: String,
  task: i64,
  state: String,
}

/// What `bmo/todo_set` changes of one item beyond its labels (docs/tools.md, `bmo/todo_set`).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemArgs {
  #[serde(default)]
  pub state: Option<String>,
  #[serde(default)]
  pub reason: Option<String>,
  #[serde(default)]
  pub merged_into: Option<i64>,
  #[serde(default)]
  pub title: Option<String>,
  #[serde(default)]
  pub brief: Option<String>,
  #[serde(default)]
  pub place: Option<String>,
  #[serde(default)]
  pub position: Option<i64>,
  #[serde(default)]
  pub priority: Option<i64>,
  #[serde(default)]
  pub notices_off: Option<String>,
  #[serde(default)]
  pub notices_on: Option<bool>,
}

impl ItemArgs {
  /// The change these arguments name.
  pub fn change(self) -> Result<Change, Refused> {
    Ok(Change {
      state: self.state,
      reason: self.reason,
      merged_into: self.merged_into,
      title: self.title,
      brief: self.brief,
      place: self.place.as_deref().map(Place::named).transpose()?,
      position: self.position,
      priority: self.priority,
      notices_off: self.notices_off,
      notices_on: self.notices_on == Some(true),
    })
  }
}

fn args<T: for<'de> Deserialize<'de>>(name: &str, arguments: &Value) -> Result<T, Refused> {
  serde_json::from_value(arguments.clone()).map_err(|why| Refused::unanswered(format!("{name}: {why}")))
}

fn answered(result: Result<Vec<String>, Refused>) -> Answer {
  match result {
    Ok(lines) => Answer::lines(lines),
    Err(refused) => Answer::refusal(refused.to_string()),
  }
}

/// The number of the item a call names, read from the job service.
async fn item_id(service: &Service, said: &str) -> Result<i64, Refused> {
  Ok(item_named(service, said).await?.get("id").and_then(Value::as_i64).unwrap_or(0))
}

/// One of this module's entries answered.
pub async fn answer(service: &Service, name: &str, handed: &Handed) -> Answer {
  answered(run(service, name, handed).await)
}

async fn run(service: &Service, name: &str, handed: &Handed) -> Result<Vec<String>, Refused> {
  let arguments = &handed.arguments;
  let operating = |what: &str| operator::session_may(&handed.session, what);

  match name {
    "queue_list" => queues::list(service).await,
    "queue_show" => queues::show(service, &args::<QueueArgs>(name, arguments)?.queue).await,
    "queue_set" => {
      let args: QueueSetArgs = args(name, arguments)?;
      operating("pausing or opening a queue")?;
      queues::set_state(service, &args.queue, &args.state).await
    }
    "queue_hold_add" => {
      let args: HoldAddArgs = args(name, arguments)?;
      operating("holding a queue")?;
      let actor = turn_agent(&handed.session).unwrap_or_else(|| "agent-session".to_owned());
      queues::add_hold(service, &args.queue, &args.reason, &actor, args.until).await
    }
    "queue_hold_remove" => {
      let args: HoldRemoveArgs = args(name, arguments)?;
      operating("releasing a queue's hold")?;
      queues::remove_hold(service, &args.queue, args.hold).await
    }
    "lease_list" => {
      let args: LeaseListArgs = args(name, arguments)?;
      leases::list(service, args.holder.as_deref(), args.queue.as_deref()).await
    }
    "lease_show" => leases::show(service, args::<LeaseArgs>(name, arguments)?.lease).await,
    "lease_remove" => {
      let args: LeaseArgs = args(name, arguments)?;
      operating("breaking a lease")?;
      leases::remove(service, args.lease).await
    }
    "todo_note_remove" => {
      let args: NoteRemoveArgs = args(name, arguments)?;
      operating("taking a note back")?;
      item_changes::remove_note(service, item_id(service, &args.item).await?, args.note).await
    }
    "work_order_set" => {
      let args: OrderArgs = args(name, arguments)?;
      operating("moving a work order")?;
      let change = OrderChange {
        state: args.state,
        purpose: args.purpose,
        directive: args.directive,
      };
      work_orders::set_order(service, item_id(service, &args.item).await?, &change).await
    }
    "work_order_task_set" => {
      let args: TaskArgs = args(name, arguments)?;
      operating("moving a task")?;
      work_orders::set_task(service, item_id(service, &args.item).await?, args.task, &args.state).await
    }
    other => Err(Refused::unanswered(format!("this executable holds no entry {other}"))),
  }
}
