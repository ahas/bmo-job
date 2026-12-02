//! The queue operated through the operations the queue tool's entries and the command line share, against the real
//! server, and the command line's judgement of whose shell it runs in (docs/tools.md, 「Who may operate the queue」,
//! 「Items, work orders and tasks」 and 「The queue, its holds and its leases」; docs/cli.md, 「Operating the queue」).

use crate::support;

use bmo_job_client::{
  GivenStep, ItemState, LeaseAsk, LeaseWait, NewNote, NoticesOff, QueueState, TaskQuery, TaskState,
  WaitQuery, WorkOrderBody, WorkOrderState,
};
use serde_json::Value;
use tool_call::item_changes::{self, Change, Place};
use tool_call::work_orders::{self, OrderChange};
use tool_call::{Service as Reached, leases, operator, queues};

use support::{START, Service, TOKEN};

fn reached(service: &Service) -> Reached {
  Reached {
    url: service.url.clone(),
    token: TOKEN.to_owned(),
  }
}

async fn read(service: &Reached, id: i64) -> Value {
  tool_call::get(service, &format!("/items/{id}"), &[]).await.expect("read")
}

async fn leased(service: &Service, queue: &str, item: i64) -> i64 {
  let ask = LeaseAsk {
    queue_name: queue.to_owned(),
    holder_name: "runner".to_owned(),
    ttl_ms: 60_000,
    assignee_name: None,
    item_id: Some(item),
    frozen: None,
  };

  service
    .client()
    .take_lease(&ask, &LeaseWait { wait_ms: None })
    .await
    .unwrap()
    .expect("leased")
    .id
}

// A hold, a release, a drop and a merge each name only the state; a leased item's hold says its run goes on, and a
// move to done, or a merge with another state, is refused before anything is asked.
#[tokio::test]
async fn an_item_is_held_released_dropped_and_merged_naming_only_its_state() {
  let service = Service::start().await;
  let reach = reached(&service);
  let client = service.client();
  let item = service.open_item("todo", "held one").await;
  let other = service.open_item("todo", "kept one").await;
  leased(&service, "todo", item.id).await;

  let hold = Change {
    state: Some("held".to_owned()),
    reason: Some("waits for the disk".to_owned()),
    ..Change::default()
  };
  let lines = item_changes::change(&reach, &read(&reach, item.id).await, &hold).await.expect("held");
  assert!(lines[0].starts_with(&format!("#{} [held] held one", item.id)), "{lines:?}");
  assert_eq!(lines[1], "held: waits for the disk");
  assert!(
    lines[2].contains("its run goes on to its end"),
    "a leased item's run is not stopped: {lines:?}"
  );
  assert_eq!(client.item(item.id).await.unwrap().title, "held one", "nothing else changed");

  let open = Change {
    state: Some("open".to_owned()),
    ..Change::default()
  };
  item_changes::change(&reach, &read(&reach, item.id).await, &open)
    .await
    .expect("released");
  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Open);

  let merge = Change {
    merged_into: Some(other.id),
    ..Change::default()
  };
  let lines = item_changes::change(&reach, &read(&reach, item.id).await, &merge)
    .await
    .expect("merged");
  assert!(lines[0].contains(&format!("merged into #{}", other.id)), "{lines:?}");

  let drop = Change {
    state: Some("dropped".to_owned()),
    ..Change::default()
  };
  item_changes::change(&reach, &read(&reach, other.id).await, &drop)
    .await
    .expect("dropped");
  assert_eq!(client.item(other.id).await.unwrap().state, ItemState::Dropped);

  let done = Change {
    state: Some("done".to_owned()),
    ..Change::default()
  };
  let refused = item_changes::change(&reach, &read(&reach, other.id).await, &done)
    .await
    .expect_err("done");
  assert!(refused.who_may.is_some() && refused.next.is_some(), "{refused}");
  let crossed = Change {
    state: Some("open".to_owned()),
    merged_into: Some(item.id),
    ..Change::default()
  };
  let refused = item_changes::change(&reach, &read(&reach, other.id).await, &crossed)
    .await
    .expect_err("crossed");
  assert!(refused.sentence.contains("mergedInto goes with a move to merged"), "{refused}");
}

// A move to draft withdraws an open item's approval; on a leased item the service's refusal comes back with the
// lease, its holder and its next step.
#[tokio::test]
async fn an_approval_is_withdrawn_and_a_leased_item_refuses_it_with_the_next_step() {
  let service = Service::start().await;
  let reach = reached(&service);
  let client = service.client();
  let withdrawal = Change {
    state: Some("draft".to_owned()),
    ..Change::default()
  };

  let open = service.open_item("todo", "withdrawn one").await;
  let lines = item_changes::change(&reach, &read(&reach, open.id).await, &withdrawal)
    .await
    .expect("withdrawn");
  assert!(lines[0].starts_with(&format!("#{} [draft] withdrawn one", open.id)), "{lines:?}");
  assert!(client.item(open.id).await.unwrap().approvals.is_empty());

  let item = service.open_item("todo", "leased one").await;
  leased(&service, "todo", item.id).await;
  let refused = item_changes::change(&reach, &read(&reach, item.id).await, &withdrawal)
    .await
    .expect_err("leased");
  assert!(refused.sentence.contains("held by runner"), "{refused}");
  assert!(refused.next.as_deref().is_some_and(|next| next.contains("hold the item")), "{refused}");
  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Leased);
}

// The top and the bottom are read from the other unfinished items of the queue and priority; a position, a
// priority, the title, the brief and the notices are set as named, and a refusal of the service keeps its next step.
#[tokio::test]
async fn an_item_is_placed_reworded_and_its_notices_switched_off_and_on() {
  let service = Service::start().await;
  let reach = reached(&service);
  let client = service.client();
  let first = service.open_item("todo", "first").await;
  let second = service.open_item("todo", "second").await;
  let moved = service.open_item("todo", "moved").await;

  let top = Change {
    place: Some(Place::Top),
    ..Change::default()
  };
  item_changes::change(&reach, &read(&reach, moved.id).await, &top).await.expect("top");
  let position = client.item(moved.id).await.unwrap().position;
  assert!(position < first.position.min(second.position).min(0), "{position}");

  let bottom = Change {
    place: Some(Place::Bottom),
    ..Change::default()
  };
  item_changes::change(&reach, &read(&reach, moved.id).await, &bottom)
    .await
    .expect("bottom");
  assert_eq!(
    client.item(moved.id).await.unwrap().position,
    first.position.max(second.position).max(0) + 1
  );

  let words = Change {
    title: Some("renamed".to_owned()),
    brief: Some("a new brief".to_owned()),
    priority: Some(3),
    position: Some(7),
    notices_off: Some("too loud".to_owned()),
    ..Change::default()
  };
  let lines = item_changes::change(&reach, &read(&reach, moved.id).await, &words)
    .await
    .expect("reworded");
  assert!(lines[0].contains("renamed · queue todo · priority 3 · position 7"), "{lines:?}");
  assert_eq!(lines[1], "notices off: too loud");
  let now = client.item(moved.id).await.unwrap();
  assert_eq!(now.brief, "a new brief");
  assert!(matches!(now.notices_off, Some(NoticesOff { ref reason, .. }) if reason == "too loud"));

  let on = Change {
    notices_on: true,
    ..Change::default()
  };
  item_changes::change(&reach, &read(&reach, moved.id).await, &on).await.expect("on");
  assert!(client.item(moved.id).await.unwrap().notices_off.is_none());

  let reasonless = Change {
    state: Some("held".to_owned()),
    ..Change::default()
  };
  let refused = item_changes::change(&reach, &read(&reach, moved.id).await, &reasonless)
    .await
    .expect_err("no reason");
  assert!(refused.is("reason_required"), "{refused}");
}

#[tokio::test]
async fn a_note_is_taken_back_by_its_number() {
  let service = Service::start().await;
  let reach = reached(&service);
  let client = service.client();
  let item = service.open_item("todo", "noted").await;
  let note = client
    .add_note(
      item.id,
      &NewNote {
        text: "a word too many".to_owned(),
        actor_name: "tester".to_owned(),
        labels: Default::default(),
      },
    )
    .await
    .unwrap();

  item_changes::remove_note(&reach, item.id, note.id).await.expect("taken back");
  assert!(client.notes(item.id, &WaitQuery::default()).await.unwrap().items.is_empty());
}

// The console's words move a work order as its own states do, and a task is skipped and run again.
#[tokio::test]
async fn a_work_order_and_its_task_move_by_the_console_s_words() {
  let service = Service::start().await;
  let reach = reached(&service);
  let client = service.client();
  let item = service.open_item("todo", "planned").await;
  let body = WorkOrderBody {
    purpose: "plan".to_owned(),
    directive: "do it".to_owned(),
    steps: vec![GivenStep::from("first step"), GivenStep::from("second step")],
    open: false,
    live_stage: None,
    state: Some(WorkOrderState::Saved),
  };
  client.put_work_order(item.id, &body).await.unwrap();

  let resume = OrderChange {
    state: Some("resume".to_owned()),
    ..OrderChange::default()
  };
  let lines = work_orders::set_order(&reach, item.id, &resume).await.expect("resumed");
  assert_eq!(lines, [format!("#{} work order [running] · plan", item.id)]);

  let close = OrderChange {
    state: Some("close".to_owned()),
    purpose: Some("the plan".to_owned()),
    ..OrderChange::default()
  };
  work_orders::set_order(&reach, item.id, &close).await.expect("closed");
  let reopen = OrderChange {
    state: Some("reopen".to_owned()),
    ..OrderChange::default()
  };
  work_orders::set_order(&reach, item.id, &reopen).await.expect("reopened");
  let order = client.work_order(item.id).await.unwrap();
  assert_eq!((order.state, order.purpose.as_str()), (WorkOrderState::Running, "the plan"));

  let saved_again = OrderChange {
    state: Some("draft".to_owned()),
    ..OrderChange::default()
  };
  let refused = work_orders::set_order(&reach, item.id, &saved_again)
    .await
    .expect_err("running to draft");
  assert!(refused.is("conflict"), "{refused}");

  let task = client.tasks(item.id, &TaskQuery::default()).await.unwrap().items[0].id;
  work_orders::set_task(&reach, item.id, task, "skip").await.expect("skipped");
  assert_eq!(client.task(item.id, task).await.unwrap().state, TaskState::Skipped);
  work_orders::set_task(&reach, item.id, task, "rerun").await.expect("run again");
  assert_eq!(client.task(item.id, task).await.unwrap().state, TaskState::Waiting);
  assert!(work_orders::set_task(&reach, item.id, task, "later").await.is_err());
}

// A queue is paused and opened, a hold added and released by its number as the reading shows it, and a lease is
// read and broken, its item open again and its run told it goes on.
#[tokio::test]
async fn a_queue_is_paused_held_and_released_and_a_lease_is_broken() {
  let service = Service::start().await;
  let reach = reached(&service);
  let client = service.client();
  let item = service.open_item("todo", "leased").await;
  let lease = leased(&service, "todo", item.id).await;

  let paused = queues::set_state(&reach, "todo", "paused").await.expect("paused");
  assert_eq!(paused[0], "todo [paused] · 0 open · 1 leased · 0 holds");
  assert!(paused[1].contains("work runs to its end"), "{paused:?}");
  queues::set_state(&reach, "todo", "open").await.expect("opened");
  assert_eq!(client.queue("todo").await.unwrap().state, QueueState::Open);

  let held = queues::add_hold(&reach, "todo", "a release goes out", "tester", None)
    .await
    .expect("held");
  assert_eq!(held[1], "- hold 1: a release goes out · tester · until released");
  queues::add_hold(&reach, "todo", "the disk is full", "tester", Some(START + 60_000))
    .await
    .expect("held again");
  let shown = queues::show(&reach, "todo").await.expect("shown");
  assert_eq!(shown[2], format!("- hold 2: the disk is full · tester · until {}", START + 60_000));
  queues::remove_hold(&reach, "todo", 1).await.expect("released");
  let holds = client.queue("todo").await.unwrap().holds;
  assert_eq!(holds.iter().map(|hold| hold.id).collect::<Vec<_>>(), [2]);
  assert_eq!(
    queues::list(&reach).await.expect("listed"),
    ["todo [open] · 0 open · 1 leased · 1 holds"]
  );

  let listed = leases::list(&reach, Some("runner"), None).await.expect("listed");
  assert!(
    listed[0].starts_with(&format!("lease {lease} · #{} leased · held by runner", item.id)),
    "{listed:?}"
  );
  assert!(leases::list(&reach, Some("nobody"), None).await.expect("listed").is_empty());
  assert_eq!(leases::show(&reach, lease).await.expect("shown").len(), 1, "it holds nothing fixed");

  let broken = leases::remove(&reach, lease).await.expect("broken");
  assert!(
    broken[0].contains("is open again") && broken[0].contains("goes on to its end"),
    "{broken:?}"
  );
  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Open);
  assert!(leases::remove(&reach, lease).await.expect_err("ended").is("gone"));
}

// A harness's shell and a job's run are refused a change with who may and the next step, and a person's shell is not.
#[test]
fn a_harness_or_a_job_shell_is_refused_a_change_and_a_person_s_is_not() {
  for variable in ["CLAUDE_PID", "BMO_RUN_NAME"] {
    let refused = operator::shell_may_with("queue_set", |name| (name == variable).then(|| "7".to_owned()))
      .expect_err("refused");

    assert!(refused.sentence.contains(variable));
    assert_eq!(refused.who_may.as_deref(), Some(operator::WHO_MAY));
    assert!(refused.next.as_deref().is_some_and(|next| next.contains("bmo/queue_set")));
  }

  assert!(operator::shell_may_with("queue_set", |_| None).is_ok());
}

fn command(service: &Service) -> tokio::process::Command {
  let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"));

  command
    .env("BMO_JOB_URL", &service.url)
    .env("BMO_JOB_TOKEN", TOKEN)
    .env_remove("CLAUDE_PID")
    .env_remove("BMO_RUN_NAME");
  command
}

// From a person's shell the verbs change what they name and print it; from a job's run the change is refused before
// anything is asked, and a reading still answers.
#[tokio::test]
async fn the_command_operates_from_a_person_s_shell_and_refuses_a_job_s_run() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "commanded").await;

  let output = command(&service)
    .args([
      "todo",
      "set",
      &item.id.to_string(),
      "--state",
      "held",
      "--reason",
      "waits",
      "--label",
      "lane=x",
    ])
    .output()
    .await
    .unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  let held = client.item(item.id).await.unwrap();
  assert_eq!(held.state, ItemState::Held);
  assert_eq!(held.labels.get("lane").map(String::as_str), Some("x"), "the labels are merged after");

  let output = command(&service)
    .args(["queue", "hold", "add", "todo", "--reason", "a release", "--by", "tester"])
    .output()
    .await
    .unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert!(String::from_utf8_lossy(&output.stdout).contains("- hold 1: a release · tester"));

  let output = command(&service)
    .args(["queue", "hold", "remove", "todo", "1"])
    .env("BMO_RUN_NAME", "job-1")
    .output()
    .await
    .unwrap();
  assert!(!output.status.success());
  let said = String::from_utf8_lossy(&output.stderr);
  assert!(said.starts_with("queue hold remove: refused — ") && said.contains("Who may:"), "{said}");
  assert_eq!(client.queue("todo").await.unwrap().holds.len(), 1, "nothing was changed");

  let output = command(&service)
    .args(["queue", "show", "todo"])
    .env("BMO_RUN_NAME", "job-1")
    .output()
    .await
    .unwrap();
  assert!(output.status.success(), "a reading is anyone's");
}

// Every other form of the command answers from a person's shell: the readings, a pause, a work order and its task
// moved, a note taken back and a lease broken, each printing what now stands.
#[tokio::test]
async fn every_other_form_of_the_command_reads_and_changes_what_it_names() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "worked").await;
  let body = WorkOrderBody {
    purpose: "plan".to_owned(),
    directive: "do it".to_owned(),
    steps: vec![GivenStep::from("one step")],
    open: false,
    live_stage: None,
    state: Some(WorkOrderState::Saved),
  };
  client.put_work_order(item.id, &body).await.unwrap();
  let task = client.tasks(item.id, &TaskQuery::default()).await.unwrap().items[0].id;
  let note = client
    .add_note(
      item.id,
      &NewNote {
        text: "a word".to_owned(),
        actor_name: "tester".to_owned(),
        labels: Default::default(),
      },
    )
    .await
    .unwrap();
  let lease = leased(&service, "todo", item.id).await;
  let id = item.id.to_string();

  let forms: [(Vec<String>, &str); 8] = [
    (vec!["queue".into(), "list".into()], "todo [open]"),
    (
      vec!["queue".into(), "set".into(), "todo".into(), "--state".into(), "paused".into()],
      "todo [paused]",
    ),
    (
      vec!["lease".into(), "list".into(), "--queue".into(), "todo".into()],
      &format!("lease {lease} "),
    ),
    (vec!["lease".into(), "show".into(), lease.to_string()], "held by runner"),
    (
      vec!["work-order".into(), "set".into(), id.clone(), "--state".into(), "resume".into()],
      "[running]",
    ),
    (
      vec![
        "work-order".into(),
        "task".into(),
        "set".into(),
        id.clone(),
        task.to_string(),
        "--state".into(),
        "skip".into(),
      ],
      "[skipped]",
    ),
    (
      vec!["todo".into(), "note".into(), "remove".into(), id.clone(), note.id.to_string()],
      "Took note",
    ),
    (vec!["lease".into(), "remove".into(), lease.to_string()], "is open again"),
  ];

  for (args, printed) in forms {
    let output = command(&service).args(&args).output().await.unwrap();
    let said = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    assert!(said.contains(printed), "{args:?}: {said}");
  }

  assert_eq!(client.queue("todo").await.unwrap().state, QueueState::Paused);
  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Open);
}
