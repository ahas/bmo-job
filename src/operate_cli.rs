//! `bmo-job queue`, `bmo-job lease`, `bmo-job work-order` and the operator's forms of `bmo-job todo` from a shell
//! (docs/cli.md, 「Operating the queue」): the queues, their holds and the leases read, and the queue operated, through
//! the same operations the queue tool's entries make. A reading is anyone's; a change is a person's shell's alone,
//! since a harness's or a job's shell names nobody the verb could judge.

use std::process::ExitCode;

use clap::Subcommand;
use serde_json::Value;
use tool_call::item_changes::{self, Change, Place};
use tool_call::work_orders::{self, OrderChange};
use tool_call::{Refused, Service, leases, operator, queues};

use crate::todo_cli;

/// `bmo-job queue`.
#[derive(Debug, Subcommand)]
pub enum QueueVerb {
  /// Every queue with its state, its counts and how many holds stand on it.
  List,
  /// One queue with each hold standing on it.
  Show {
    #[arg(value_name = "queue")]
    queue: String,
  },
  /// Pauses a queue or opens it again; its leased work runs on.
  Set {
    #[arg(value_name = "queue")]
    queue: String,
    /// `paused` or `open`.
    #[arg(long, value_name = "state")]
    state: String,
  },
  /// One hold of a queue added or released.
  Hold {
    #[command(subcommand)]
    verb: HoldVerb,
  },
}

/// `bmo-job queue hold`.
#[derive(Debug, Subcommand)]
pub enum HoldVerb {
  /// Adds one hold, so the queue gives no lease while it stands.
  Add {
    #[arg(value_name = "queue")]
    queue: String,
    /// Why the queue is held.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    reason: String,
    /// Epoch milliseconds after which the hold no longer stands; until it is released where left out.
    #[arg(long, value_name = "ms")]
    until: Option<i64>,
    /// Who holds it; the run's agent, else the user, where left out.
    #[arg(long, value_name = "name")]
    by: Option<String>,
  },
  /// Releases one hold by its number, the others standing.
  Remove {
    #[arg(value_name = "queue")]
    queue: String,
    #[arg(value_name = "hold")]
    hold: i64,
  },
}

/// `bmo-job lease`.
#[derive(Debug, Subcommand)]
pub enum LeaseVerb {
  /// The leases standing now.
  List {
    /// Only the leases this holder holds.
    #[arg(long, value_name = "name")]
    holder: Option<String>,
    /// Only the leases of this queue.
    #[arg(long, value_name = "name")]
    queue: Option<String>,
  },
  /// One lease and what it holds fixed.
  Show {
    #[arg(value_name = "lease")]
    lease: i64,
  },
  /// Breaks a lease: its item opens again, and the holder's run is not stopped.
  Remove {
    #[arg(value_name = "lease")]
    lease: i64,
  },
}

/// `bmo-job work-order`.
#[derive(Debug, Subcommand)]
pub enum WorkOrderVerb {
  /// Moves an item's work order, or changes its purpose or directive.
  Set {
    /// The item, by its number, with or without a leading `#`.
    #[arg(value_name = "item")]
    item: String,
    /// `draft`, `saved` (`save`), `running` (`resume`, `reopen`) or `done` (`close`).
    #[arg(long, value_name = "state")]
    state: Option<String>,
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    purpose: Option<String>,
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    directive: Option<String>,
  },
  /// One task of an item's work order.
  Task {
    #[command(subcommand)]
    verb: TaskVerb,
  },
}

/// `bmo-job work-order task`.
#[derive(Debug, Subcommand)]
pub enum TaskVerb {
  /// Moves one task: `skipped` (`skip`), `waiting` (`rerun`, `restore`), `current` or `done`.
  Set {
    #[arg(value_name = "item")]
    item: String,
    #[arg(value_name = "task")]
    task: i64,
    #[arg(long, value_name = "state")]
    state: String,
  },
}

/// `bmo-job todo note`.
#[derive(Debug, Subcommand)]
pub enum NoteVerb {
  /// Takes one note of an item back.
  Remove {
    #[arg(value_name = "item")]
    item: String,
    #[arg(value_name = "note")]
    note: i64,
  },
}

/// What `bmo-job todo set` changes of one item beyond its labels.
#[derive(Clone, Debug, Default, clap::Args)]
pub struct ItemFlags {
  /// `open`, `draft` (its approval withdrawn), `held` (with `--reason`), `dropped` or `merged` (with `--merged-into`).
  #[arg(long, value_name = "state")]
  pub state: Option<String>,
  /// Why the item is held.
  #[arg(long, value_name = "words", allow_hyphen_values = true)]
  pub reason: Option<String>,
  /// The item it is merged into.
  #[arg(long = "merged-into", value_name = "item")]
  pub merged_into: Option<String>,
  #[arg(long, value_name = "words", allow_hyphen_values = true)]
  pub title: Option<String>,
  #[arg(long, value_name = "words", allow_hyphen_values = true)]
  pub brief: Option<String>,
  /// First among the unfinished items of its queue and priority.
  #[arg(long, conflicts_with_all = ["bottom", "position"])]
  pub top: bool,
  /// Last among them.
  #[arg(long, conflicts_with = "position")]
  pub bottom: bool,
  #[arg(long, value_name = "n", allow_negative_numbers = true)]
  pub position: Option<i64>,
  #[arg(long, value_name = "n", allow_negative_numbers = true)]
  pub priority: Option<i64>,
  /// Switches the item's notices off, for this reason.
  #[arg(
    long = "notices-off",
    value_name = "words",
    allow_hyphen_values = true,
    conflicts_with = "notices_on"
  )]
  pub notices_off: Option<String>,
  /// Switches its notices back on.
  #[arg(long = "notices-on")]
  pub notices_on: bool,
}

impl ItemFlags {
  /// The change these flags name.
  pub fn change(&self) -> Result<Change, Refused> {
    let merged_into = match &self.merged_into {
      Some(said) => Some(
        numbered(said)
          .ok_or_else(|| Refused::unanswered(format!("--merged-into {said:?} is not an item number")))?,
      ),
      None => None,
    };
    let place = match (self.top, self.bottom) {
      (true, _) => Some(Place::Top),
      (_, true) => Some(Place::Bottom),
      _ => None,
    };

    Ok(Change {
      state: self.state.clone(),
      reason: self.reason.clone(),
      merged_into,
      title: self.title.clone(),
      brief: self.brief.clone(),
      place,
      position: self.position,
      priority: self.priority,
      notices_off: self.notices_off.clone(),
      notices_on: self.notices_on,
    })
  }
}

fn numbered(said: &str) -> Option<i64> {
  said.trim().trim_start_matches('#').parse().ok()
}

fn item_number(said: &str) -> Result<i64, Refused> {
  numbered(said).ok_or_else(|| Refused::unanswered(format!("{said:?} is not an item number")))
}

fn service() -> Result<Service, Refused> {
  todo_cli::service().map_err(Refused::unanswered)
}

/// A verb's lines printed, or its refusal said on standard error under the verb's name.
pub fn ended(verb: &str, result: Result<Vec<String>, Refused>) -> ExitCode {
  match result {
    Ok(lines) => {
      for line in lines {
        println!("{line}");
      }

      ExitCode::SUCCESS
    }
    Err(refused) => {
      eprintln!("{verb}: refused — {refused}");
      ExitCode::FAILURE
    }
  }
}

/// `bmo-job queue`.
pub async fn queue(verb: QueueVerb, by: impl FnOnce(Option<String>) -> String) -> ExitCode {
  let (name, result) = match verb {
    QueueVerb::List => ("queue list", queues_list().await),
    QueueVerb::Show { queue } => ("queue show", queue_show(&queue).await),
    QueueVerb::Set { queue, state } => ("queue set", queue_set(&queue, &state).await),
    QueueVerb::Hold {
      verb: HoldVerb::Add {
        queue,
        reason,
        until,
        by: named,
      },
    } => ("queue hold add", hold_add(&queue, &reason, &by(named), until).await),
    QueueVerb::Hold {
      verb: HoldVerb::Remove { queue, hold },
    } => ("queue hold remove", hold_remove(&queue, hold).await),
  };

  ended(name, result)
}

async fn queues_list() -> Result<Vec<String>, Refused> {
  queues::list(&service()?).await
}

async fn queue_show(queue: &str) -> Result<Vec<String>, Refused> {
  queues::show(&service()?, queue).await
}

async fn queue_set(queue: &str, state: &str) -> Result<Vec<String>, Refused> {
  operator::shell_may("queue_set")?;
  queues::set_state(&service()?, queue, state).await
}

async fn hold_add(queue: &str, reason: &str, by: &str, until: Option<i64>) -> Result<Vec<String>, Refused> {
  operator::shell_may("queue_hold_add")?;
  queues::add_hold(&service()?, queue, reason, by, until).await
}

async fn hold_remove(queue: &str, hold: i64) -> Result<Vec<String>, Refused> {
  operator::shell_may("queue_hold_remove")?;
  queues::remove_hold(&service()?, queue, hold).await
}

/// `bmo-job lease`.
pub async fn lease(verb: LeaseVerb) -> ExitCode {
  let (name, result) = match verb {
    LeaseVerb::List { holder, queue } => ("lease list", lease_list(holder, queue).await),
    LeaseVerb::Show { lease } => ("lease show", lease_show(lease).await),
    LeaseVerb::Remove { lease } => ("lease remove", lease_remove(lease).await),
  };

  ended(name, result)
}

async fn lease_list(holder: Option<String>, queue: Option<String>) -> Result<Vec<String>, Refused> {
  leases::list(&service()?, holder.as_deref(), queue.as_deref()).await
}

async fn lease_show(lease: i64) -> Result<Vec<String>, Refused> {
  leases::show(&service()?, lease).await
}

async fn lease_remove(lease: i64) -> Result<Vec<String>, Refused> {
  operator::shell_may("lease_remove")?;
  leases::remove(&service()?, lease).await
}

/// `bmo-job work-order`.
pub async fn work_order(verb: WorkOrderVerb) -> ExitCode {
  match verb {
    WorkOrderVerb::Set {
      item,
      state,
      purpose,
      directive,
    } => {
      let change = OrderChange {
        state,
        purpose,
        directive,
      };

      ended("work-order set", order_set(&item, &change).await)
    }
    WorkOrderVerb::Task {
      verb: TaskVerb::Set { item, task, state },
    } => ended("work-order task set", task_set(&item, task, &state).await),
  }
}

async fn order_set(item: &str, change: &OrderChange) -> Result<Vec<String>, Refused> {
  let item = item_number(item)?;
  operator::shell_may("work_order_set")?;
  work_orders::set_order(&service()?, item, change).await
}

async fn task_set(item: &str, task: i64, state: &str) -> Result<Vec<String>, Refused> {
  let item = item_number(item)?;
  operator::shell_may("work_order_task_set")?;
  work_orders::set_task(&service()?, item, task, state).await
}

/// `bmo-job todo note`.
pub async fn note(verb: NoteVerb) -> ExitCode {
  let NoteVerb::Remove { item, note } = verb;

  ended("todo note remove", note_remove(&item, note).await)
}

async fn note_remove(item: &str, note: i64) -> Result<Vec<String>, Refused> {
  let item = item_number(item)?;
  operator::shell_may("todo_note_remove")?;
  item_changes::remove_note(&service()?, item, note).await
}

/// `bmo-job todo set <item>` changing one item beyond its labels; its labels, where also named, are set after by the
/// caller.
pub async fn item_set(item: &str, change: &Change) -> Result<Vec<String>, Refused> {
  let number = item_number(item)?;
  operator::shell_may("todo_set")?;
  let service = service()?;
  let read: Value = tool_call::get(&service, &format!("/items/{number}"), &[]).await?;

  item_changes::change(&service, &read, change).await
}
