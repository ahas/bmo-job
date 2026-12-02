//! Work orders and the tasks their steps make, through the real server (docs/api.md, "Work orders and tasks").

use crate::support;

use bmo_job_client::{
  EventQuery, GivenStep, Item, LeaseAsk, LeaseWait, NewStep, Step, Task, TaskAfter, TaskChange, TaskQuery,
  TaskState, WorkOrderBody, WorkOrderChange, WorkOrderState,
};

use support::Service;

/// Leases the open item in `queue` to a holder.
async fn lease(service: &Service, queue: &str, item_id: i64) {
  service
    .client()
    .take_lease(
      &LeaseAsk {
        queue_name: queue.to_owned(),
        holder_name: "holder".to_owned(),
        ttl_ms: 60_000,
        assignee_name: None,
        item_id: Some(item_id),
        frozen: None,
      },
      &LeaseWait { wait_ms: None },
    )
    .await
    .expect("answered")
    .expect("the item is leased");
}

/// An open item in `queue`, leased by a holder.
async fn leased_item(service: &Service, queue: &str, title: &str) -> Item {
  let item = service.open_item(queue, title).await;
  lease(service, queue, item.id).await;
  item
}

fn step(title: &str) -> NewStep {
  NewStep {
    title: title.to_owned(),
    ..NewStep::default()
  }
}

fn waits_on(item_id: i64, repository: &str) -> TaskAfter {
  TaskAfter {
    item_id,
    repository: repository.to_owned(),
  }
}

fn body(steps: &[&str]) -> WorkOrderBody {
  WorkOrderBody {
    purpose: "ship the parser".to_owned(),
    directive: "write it, then test it".to_owned(),
    steps: steps.iter().map(|step| GivenStep::from(*step)).collect(),
    open: false,
    live_stage: None,
    state: None,
  }
}

/// The plan's steps as written whole: the repository each one changes and whether it is examined as it ends.
fn whole(title: &str, repository: Option<&str>, examined: bool) -> GivenStep {
  GivenStep::Work(Step {
    title: title.to_owned(),
    repository: repository.map(str::to_owned),
    examined,
  })
}

/// A step's fields as its task answers them.
fn marks(task: &Task) -> (Option<&str>, bool) {
  (task.repository.as_deref(), task.examined)
}

fn titles(tasks: &[bmo_job_client::Task]) -> Vec<(i64, &str)> {
  tasks.iter().map(|task| (task.stage, task.title.as_str())).collect()
}

#[tokio::test]
async fn saving_steps_makes_and_keeps_the_tasks() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  assert_eq!(client.work_order(item.id).await.expect_err("none yet").code(), Some("not-found"));

  let made = service
    .raw(reqwest::Method::PUT, &format!("/items/{}/work-order", item.id))
    .json(&body(&["design", "build"]))
    .send()
    .await
    .expect("answered");
  assert_eq!(made.status(), 201);
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(titles(&tasks), [(1, "design"), (2, "build")]);

  let design = tasks[0].clone();
  let current = TaskChange {
    state: Some(TaskState::Done),
    assignee_name: Some(Some("designer".to_owned())),
    ..TaskChange::default()
  };
  client.change_task(item.id, design.id, &current).await.expect("moved");

  let order = client
    .put_work_order(item.id, &body(&["review", "design", "build"]))
    .await
    .expect("replaced");
  assert_eq!(order.state, WorkOrderState::Draft);
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(titles(&tasks), [(1, "review"), (2, "design"), (3, "build")]);
  let kept = tasks.iter().find(|task| task.title == "design").expect("design stands");
  assert_eq!(
    (kept.id, kept.state, kept.assignee_name.as_deref()),
    (design.id, TaskState::Done, Some("designer"))
  );

  let under_way = TaskQuery {
    current: Some(true),
    ..TaskQuery::default()
  };
  assert_eq!(titles(&client.tasks(item.id, &under_way).await.expect("listed").items), [(1, "review")]);

  let fewer = WorkOrderChange {
    steps: Some(vec![GivenStep::from("build")]),
    ..WorkOrderChange::default()
  };
  client.change_work_order(item.id, &fewer).await.expect("changed");
  assert_eq!(
    titles(&client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items),
    [(1, "build")]
  );

  let once = client
    .put_work_order(item.id, &body(&["a", "a"]))
    .await
    .expect("the repeat is taken once");
  assert_eq!(once.steps, ["a"]);
  assert_eq!(
    titles(&client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items),
    [(1, "a")]
  );

  let repeated = WorkOrderChange {
    steps: Some(vec![GivenStep::from("a"), GivenStep::from("b"), GivenStep::from("a")]),
    ..WorkOrderChange::default()
  };
  let changed = client.change_work_order(item.id, &repeated).await.expect("the repeat is taken once");
  assert_eq!(changed.steps, ["a", "b"]);
}

#[tokio::test]
async fn a_build_list_written_twice_makes_its_steps_once() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  let build = [
    "Correct the deletion set",
    "Delete dead TS and port callers",
    "Move tests into tests/",
    "Split bmo-server into layered crates",
    "Teach readers both layouts",
    "Move the layout",
  ];

  let made = client.put_work_order(item.id, &body(&build)).await.expect("made");
  assert_eq!(made.steps.iter().map(String::as_str).collect::<Vec<_>>(), build);
  let first = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(
    titles(&first),
    build.iter().enumerate().map(|(at, title)| (at as i64 + 1, *title)).collect::<Vec<_>>()
  );
  let keys = first.iter().map(|task| task.id).collect::<Vec<_>>();

  let written_twice: Vec<&str> = build.iter().chain(build.iter()).copied().collect();
  let again = client
    .put_work_order(item.id, &body(&written_twice))
    .await
    .expect("the repeat is taken once");
  assert_eq!(again.steps.iter().map(String::as_str).collect::<Vec<_>>(), build);

  let after = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(titles(&after), titles(&first));
  assert_eq!(after.iter().map(|task| task.id).collect::<Vec<_>>(), keys);
}

#[tokio::test]
async fn a_work_order_moves_by_its_moves_and_a_done_one_holds_its_tasks() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  client.put_work_order(item.id, &body(&["design"])).await.expect("made");
  let to = |state| WorkOrderChange {
    state: Some(state),
    ..WorkOrderChange::default()
  };
  assert_eq!(
    client
      .change_work_order(item.id, &to(WorkOrderState::Running))
      .await
      .expect_err("from draft")
      .code(),
    Some("conflict")
  );
  for state in [WorkOrderState::Saved, WorkOrderState::Running, WorkOrderState::Done] {
    assert_eq!(client.change_work_order(item.id, &to(state)).await.expect("moved").state, state);
  }
  let task = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items[0].clone();
  let skip = TaskChange {
    state: Some(TaskState::Skipped),
    ..TaskChange::default()
  };
  assert_eq!(
    client.change_task(item.id, task.id, &skip).await.expect_err("done").code(),
    Some("conflict")
  );
  client.change_work_order(item.id, &to(WorkOrderState::Running)).await.expect("reopened");
  let moved = TaskChange {
    stage: Some(4),
    ..skip
  };
  let task = client.change_task(item.id, task.id, &moved).await.expect("moved");
  assert_eq!((task.stage, task.state), (4, TaskState::Skipped));
  assert_eq!(client.task(item.id, task.id).await.expect("read"), task);
}

#[tokio::test]
async fn a_step_is_added_behind_a_leased_item_s_plan() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  client
    .put_work_order(item.id, &body(&["investigate", "implement"]))
    .await
    .expect("made");
  lease(&service, "build", item.id).await;

  let added = service
    .raw(reqwest::Method::POST, &format!("/items/{}/work-order/steps", item.id))
    .json(&step("lexer"))
    .send()
    .await
    .expect("answered");
  assert_eq!(added.status(), 201);
  let task: Task = added.json().await.expect("a task");
  assert_eq!(
    (task.item_id, task.stage, task.title.as_str(), task.state, task.after.clone()),
    (item.id, 3, "lexer", TaskState::Waiting, None)
  );

  let order = client.work_order(item.id).await.expect("read");
  assert_eq!(order.steps, ["investigate", "implement", "lexer"]);
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(titles(&tasks), [(1, "investigate"), (2, "implement"), (3, "lexer")]);
  assert_eq!(tasks[2], task);

  let told = client
    .events_page(&EventQuery {
      kinds: Some("task.changed,work-order.changed".to_owned()),
      limit: Some(500),
      ..EventQuery::default()
    })
    .await
    .expect("read")
    .items;
  let last: Vec<(&str, Option<&str>)> = told
    .iter()
    .rev()
    .take(2)
    .rev()
    .map(|event| (event.kind.as_str(), event.data.get("title").and_then(|title| title.as_str())))
    .collect();
  assert_eq!(last, [("task.changed", Some("lexer")), ("work-order.changed", None)]);
  assert_eq!(
    told.last().expect("told").data["steps"],
    serde_json::json!(["investigate", "implement", "lexer"])
  );

  assert_eq!(
    client.add_step(item.id, &step("implement")).await.expect_err("already a step").code(),
    Some("conflict")
  );
  assert_eq!(
    client.add_step(item.id, &step("  ")).await.expect_err("blank").code(),
    Some("bad-request")
  );
  client
    .put_work_order(item.id, &body(&["investigate", "implement", "lexer"]))
    .await
    .expect("the same steps again, the added one among them");
  let refused = client
    .put_work_order(item.id, &body(&["investigate", "implement"]))
    .await
    .expect_err("a holder does not rewrite the plan its own lease runs on");
  assert_eq!((refused.code(), refused.status()), (Some("steps-supervisor"), Some(403)));
  assert_eq!(
    client.work_order(item.id).await.expect("read").steps,
    ["investigate", "implement", "lexer"]
  );
}

#[tokio::test]
async fn standing_makes_the_work_order_of_an_item_that_has_none() {
  let service = Service::start().await;
  let client = service.client();
  let item = leased_item(&service, "build", "parser").await;

  let refused = client.add_step(item.id, &step("lexer")).await.expect_err("no work order, no standing");
  assert_eq!((refused.code(), refused.status()), (Some("standing_required"), Some(422)));
  assert!(
    refused
      .refusal()
      .and_then(|refusal| refusal.next.as_deref())
      .is_some_and(|next| next.contains("standing"))
  );
  assert_eq!(client.work_order(item.id).await.expect_err("none made").code(), Some("not-found"));

  let task = client
    .add_step(
      item.id,
      &NewStep {
        standing: Some("the parser".to_owned()),
        ..step("lexer")
      },
    )
    .await
    .expect("added");
  assert_eq!((task.stage, task.title.as_str(), task.state), (2, "lexer", TaskState::Waiting));

  let order = client.work_order(item.id).await.expect("made");
  assert_eq!(
    (order.purpose.as_str(), order.directive.as_str(), order.state),
    ("parser", "the brief of parser", WorkOrderState::Draft)
  );
  assert_eq!(order.steps, ["the parser", "lexer"]);
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(titles(&tasks), [(1, "the parser"), (2, "lexer")]);
  assert!(tasks.iter().all(|task| task.state == TaskState::Waiting));

  let later = client
    .add_step(
      item.id,
      &NewStep {
        standing: Some("not read where a work order stands".to_owned()),
        ..step("tests")
      },
    )
    .await
    .expect("added");
  assert_eq!(later.stage, 3);
  assert_eq!(client.work_order(item.id).await.expect("read").steps, ["the parser", "lexer", "tests"]);

  let missing = client.add_step(i64::MAX, &step("lexer")).await.expect_err("no item");
  assert_eq!(missing.code(), Some("not-found"));
}

#[tokio::test]
async fn a_step_added_to_a_done_work_order_is_refused() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  client.put_work_order(item.id, &body(&["design"])).await.expect("made");
  for state in [WorkOrderState::Saved, WorkOrderState::Running, WorkOrderState::Done] {
    let to = WorkOrderChange {
      state: Some(state),
      ..WorkOrderChange::default()
    };
    client.change_work_order(item.id, &to).await.expect("moved");
  }

  assert_eq!(
    client.add_step(item.id, &step("build")).await.expect_err("done").code(),
    Some("conflict")
  );
  assert_eq!(client.work_order(item.id).await.expect("read").steps, ["design"]);
}

#[tokio::test]
async fn a_step_waits_on_another_item_s_work_until_a_move_clears_it() {
  let service = Service::start().await;
  let client = service.client();
  let other = service.open_item("build", "schema").await;
  let item = leased_item(&service, "build", "parser").await;
  let standing = |title: &str| NewStep {
    standing: Some("the parser".to_owned()),
    ..step(title)
  };

  let task = client
    .add_step(
      item.id,
      &NewStep {
        after: Some(waits_on(other.id, "web")),
        ..standing("wire it in")
      },
    )
    .await
    .expect("added");
  assert_eq!(task.after, Some(waits_on(other.id, "web")));
  assert_eq!(
    client.task(item.id, task.id).await.expect("read").after,
    Some(waits_on(other.id, "web"))
  );

  let moved = TaskChange {
    after: Some(Some(waits_on(other.id, "api"))),
    ..TaskChange::default()
  };
  assert_eq!(
    client.change_task(item.id, task.id, &moved).await.expect("moved").after,
    Some(waits_on(other.id, "api"))
  );
  let current = TaskChange {
    state: Some(TaskState::Current),
    ..TaskChange::default()
  };
  let kept = client.change_task(item.id, task.id, &current).await.expect("moved");
  assert_eq!((kept.state, kept.after.clone()), (TaskState::Current, Some(waits_on(other.id, "api"))));

  let cleared = service
    .raw(reqwest::Method::PATCH, &format!("/items/{}/work-order/tasks/{}", item.id, task.id))
    .json(&serde_json::json!({ "after": null }))
    .send()
    .await
    .expect("answered");
  assert_eq!(cleared.status(), 200);
  assert_eq!(client.task(item.id, task.id).await.expect("read").after, None);

  let refusals = [
    (waits_on(i64::MAX, "web"), "unknown-item"),
    (waits_on(item.id, "web"), "conflict"),
    (waits_on(other.id, "  "), "bad-request"),
  ];
  for (after, code) in refusals {
    let added = client
      .add_step(
        item.id,
        &NewStep {
          after: Some(after.clone()),
          ..standing("another")
        },
      )
      .await
      .expect_err("refused");
    assert_eq!(added.code(), Some(code), "{after:?}");
    let moved = TaskChange {
      after: Some(Some(after.clone())),
      ..TaskChange::default()
    };
    let refused = client.change_task(item.id, task.id, &moved).await.expect_err("refused");
    assert_eq!(refused.code(), Some(code), "{after:?}");
  }
  assert_eq!(client.work_order(item.id).await.expect("read").steps, ["the parser", "wire it in"]);
  assert_eq!(client.task(item.id, task.id).await.expect("read").after, None);
}

#[tokio::test]
async fn a_task_keeps_what_it_waits_on_when_its_steps_are_saved_again() {
  let service = Service::start().await;
  let client = service.client();
  let other = service.open_item("build", "schema").await;
  let item = service.open_item("build", "parser").await;
  client.put_work_order(item.id, &body(&["design", "build"])).await.expect("made");
  let build = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items[1].clone();
  let moved = TaskChange {
    after: Some(Some(waits_on(other.id, "web"))),
    ..TaskChange::default()
  };
  client.change_task(item.id, build.id, &moved).await.expect("moved");

  client
    .put_work_order(item.id, &body(&["design", "build"]))
    .await
    .expect("the same steps");
  client
    .put_work_order(item.id, &body(&["review", "design", "build"]))
    .await
    .expect("re-made");
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(titles(&tasks), [(1, "review"), (2, "design"), (3, "build")]);
  let kept = &tasks[2];
  assert_eq!((kept.id, kept.after.clone()), (build.id, Some(waits_on(other.id, "web"))));
  assert!(tasks[..2].iter().all(|task| task.after.is_none()));
}

/// The plan's mark of the first stage working on the live system, with nothing else of the plan changed.
fn marked(steps: &[&str], live_stage: i64) -> WorkOrderBody {
  WorkOrderBody {
    live_stage: Some(live_stage),
    ..body(steps)
  }
}

/// The plan's mark, moved or cleared.
fn mark(live_stage: Option<i64>) -> WorkOrderChange {
  WorkOrderChange {
    live_stage: Some(live_stage),
    ..WorkOrderChange::default()
  }
}

#[tokio::test]
async fn a_step_says_the_repository_it_changes_and_whether_it_is_examined() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "smaller steps").await;

  let order = client
    .put_work_order(
      item.id,
      &WorkOrderBody {
        steps: vec![
          whole("read the plan", Some("bmo-job"), true),
          whole("mend the store", Some("bmo-job"), false),
          GivenStep::from("check it live"),
        ],
        open: true,
        ..body(&[])
      },
    )
    .await
    .expect("saved");

  // The plan answers its titles; what a step carries is answered on its task.
  assert_eq!(order.steps, ["read the plan", "mend the store", "check it live"]);
  assert!(order.open, "the plan says steps are still to be written after the last");

  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;

  assert_eq!(
    tasks.iter().map(marks).collect::<Vec<_>>(),
    [(Some("bmo-job"), true), (Some("bmo-job"), false), (None, true)],
    "a step written as a line changes no repository and is examined"
  );
}

#[tokio::test]
async fn a_task_takes_the_marks_of_the_step_it_answers_to_and_keeps_what_it_holds() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "marks").await;
  client.put_work_order(item.id, &body(&["read", "build"])).await.expect("saved");
  let first = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items.remove(0);
  let worked = TaskChange {
    state: Some(TaskState::Done),
    assignee_name: Some(Some("worker-a".to_owned())),
    ..TaskChange::default()
  };
  client.change_task(item.id, first.id, &worked).await.expect("moved");

  let again = WorkOrderBody {
    steps: vec![whole("read", Some("bmo-job"), false), GivenStep::from("build")],
    ..body(&[])
  };
  let order = client.put_work_order(item.id, &again).await.expect("resaved");

  assert_eq!(order.steps, ["read", "build"]);
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;

  assert_eq!(
    (tasks[0].id, tasks[0].state, tasks[0].assignee_name.as_deref()),
    (first.id, TaskState::Done, Some("worker-a")),
    "the task the step answers to is the one that stood"
  );
  assert_eq!(marks(&tasks[0]), (Some("bmo-job"), false), "the task takes the step's marks");
  assert_eq!(marks(&tasks[1]), (None, true));
}

#[tokio::test]
async fn a_step_naming_several_repositories_is_refused_saying_to_split_it() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "one repository").await;
  client.put_work_order(item.id, &body(&["read"])).await.expect("saved");

  let several = WorkOrderBody {
    steps: vec![whole("both", Some("bmo-job, bmo-agency"), true)],
    ..body(&[])
  };
  let refused = client.put_work_order(item.id, &several).await.expect_err("refused");

  assert_eq!(refused.code(), Some("bad-request"));
  assert!(refused.refusal().expect("a refusal").error.contains("Split the step"), "{refused}");

  for repository in ["bmo-job bmo-agency", " "] {
    let added = NewStep {
      repository: Some(repository.to_owned()),
      ..step("another")
    };
    let refused = client.add_step(item.id, &added).await.expect_err("refused");

    assert_eq!(refused.code(), Some("bad-request"), "{repository:?}");
    assert!(refused.refusal().expect("a refusal").error.contains("Split the step"), "{refused}");
  }

  assert_eq!(client.work_order(item.id).await.expect("read").steps, ["read"], "nothing was written");
}

#[tokio::test]
async fn a_plan_that_does_not_end_where_its_work_is_examined_names_the_step() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "examination").await;

  let ends_unexamined = WorkOrderBody {
    steps: vec![GivenStep::from("read"), whole("build", Some("bmo-job"), false)],
    ..body(&[])
  };
  let refused = client.put_work_order(item.id, &ends_unexamined).await.expect_err("refused");

  assert_eq!(refused.code(), Some("bad-request"));
  assert!(
    refused.refusal().expect("a refusal").error.contains("last step, 2 (build)"),
    "{refused}"
  );

  // The same step mid-plan runs on by itself, which is what a plan without a mark at every step is for.
  client
    .put_work_order(
      item.id,
      &WorkOrderBody {
        steps: vec![whole("build", Some("bmo-job"), false), GivenStep::from("check")],
        ..body(&[])
      },
    )
    .await
    .expect("saved");

  // The step before the one that works on the live system is where the change is looked at whole.
  let marked = WorkOrderBody {
    steps: vec![whole("build", Some("bmo-job"), false), GivenStep::from("check it live")],
    live_stage: Some(2),
    ..body(&[])
  };
  let refused = client.put_work_order(item.id, &marked).await.expect_err("refused");

  assert_eq!(refused.code(), Some("bad-request"));
  assert!(refused.refusal().expect("a refusal").error.contains("Step 1 (build)"), "{refused}");

  // The mark alone, on the plan that stands, is refused the same way.
  let refused = client.change_work_order(item.id, &mark(Some(2))).await.expect_err("refused");

  assert_eq!(refused.code(), Some("bad-request"));
  assert!(refused.refusal().expect("a refusal").error.contains("Step 1 (build)"), "{refused}");

  // A plan whose last step is examined, and whose mark stands behind an examined step, is saved.
  client
    .put_work_order(
      item.id,
      &WorkOrderBody {
        steps: vec![whole("build", Some("bmo-job"), true), GivenStep::from("check it live")],
        live_stage: Some(2),
        ..body(&[])
      },
    )
    .await
    .expect("marked");
}

#[tokio::test]
async fn open_says_whether_the_plan_is_finished_with_and_a_patch_leaves_it_standing() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "an open plan").await;

  let made = client.put_work_order(item.id, &body(&["read"])).await.expect("saved");
  assert!(!made.open, "a save naming no mark leaves the plan finished with");

  let written = WorkOrderBody {
    open: true,
    ..body(&["read"])
  };
  client.put_work_order(item.id, &written).await.expect("opened");
  assert!(client.work_order(item.id).await.expect("read").open);

  let other = WorkOrderChange {
    purpose: Some("another purpose".to_owned()),
    ..WorkOrderChange::default()
  };
  client.change_work_order(item.id, &other).await.expect("changed");
  assert!(
    client.work_order(item.id).await.expect("read").open,
    "a patch naming no mark leaves it standing"
  );

  let ended = WorkOrderChange {
    open: Some(false),
    ..WorkOrderChange::default()
  };
  assert!(!client.change_work_order(item.id, &ended).await.expect("closed").open);
}

#[tokio::test]
async fn an_added_step_becomes_the_last_of_the_plan_and_ends_it_examined() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("todo", "a step behind the plan").await;
  client.put_work_order(item.id, &body(&["read"])).await.expect("saved");

  let unexamined = NewStep {
    examined: false,
    ..step("more")
  };
  let refused = client.add_step(item.id, &unexamined).await.expect_err("refused");

  assert_eq!(refused.code(), Some("bad-request"));
  assert!(refused.refusal().expect("a refusal").error.contains("last step"), "{refused}");

  let given = NewStep {
    repository: Some("bmo-job".to_owned()),
    ..step("more")
  };
  let task = client.add_step(item.id, &given).await.expect("added");

  assert_eq!((task.stage, marks(&task)), (2, (Some("bmo-job"), true)));
  assert_eq!(client.work_order(item.id).await.expect("read").steps, ["read", "more"]);
}

#[tokio::test]
async fn the_live_mark_names_a_stage_the_plan_holds() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  let steps = ["Investigate", "Implement", "Verify on the live system"];

  let stood = client.put_work_order(item.id, &marked(&steps, 3)).await.expect("the mark stands");
  assert_eq!(stood.live_stage, Some(3));

  // A mark is judged as data: a stage the plan holds stands, one it holds no step for is refused, and the
  // words of the steps are read by nothing here.
  for beyond in [0, 4, i64::MAX] {
    let refused = client
      .put_work_order(item.id, &marked(&steps, beyond))
      .await
      .expect_err("no such stage");
    assert_eq!(refused.code(), Some("bad-request"), "{beyond}");
    assert_eq!(
      client.work_order(item.id).await.expect("read").live_stage,
      Some(3),
      "a refusal writes nothing: {beyond}"
    );
  }

  let reworded = client
    .put_work_order(item.id, &marked(&["Investigate", "Mend", "Verify at the console"], 2))
    .await
    .expect("a plan of other words keeps its standing");
  assert_eq!(reworded.live_stage, Some(2));

  client.change_work_order(item.id, &mark(Some(3))).await.expect("the mark moves");
  client.change_work_order(item.id, &mark(None)).await.expect("the mark is cleared");
  assert_eq!(client.work_order(item.id).await.expect("read").live_stage, None);
}

#[tokio::test]
async fn a_leased_item_takes_and_loses_its_live_mark() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  client
    .put_work_order(item.id, &body(&["Investigate", "Implement"]))
    .await
    .expect("the plan is saved before the job takes it");
  lease(&service, "build", item.id).await;

  // The plan is a supervising caller's to change while the lease stands: the holder's own save of it is refused.
  let held = client
    .put_work_order(item.id, &body(&["Investigate", "Implement", "Verify"]))
    .await
    .expect_err("the steps are the supervisor's");
  assert_eq!(held.code(), Some("steps-supervisor"));

  // The mark is not the plan's words, so a supervisor sets it on a work order its own job is running, which is
  // how a plan written before the shape was known takes one and how it loses it again.
  let took = client.change_work_order(item.id, &mark(Some(2))).await.expect("the mark is taken");
  assert_eq!(took.live_stage, Some(2));

  let refused = client.change_work_order(item.id, &mark(Some(3))).await.expect_err("no third step");
  assert_eq!(refused.code(), Some("bad-request"));
  assert_eq!(client.work_order(item.id).await.expect("read").live_stage, Some(2));

  client.change_work_order(item.id, &mark(None)).await.expect("the mark is cleared");
  assert_eq!(client.work_order(item.id).await.expect("read").live_stage, None);
}

/// The plan whole, each step as an object of its words, its repository and its examination.
fn written(steps: &[GivenStep]) -> WorkOrderBody {
  WorkOrderBody {
    steps: steps.to_vec(),
    ..body(&[])
  }
}

/// Says where the work has reached by moving the task of one step.
async fn reach(service: &Service, item_id: i64, task: &Task, state: TaskState) {
  service
    .client()
    .change_task(
      item_id,
      task.id,
      &TaskChange {
        state: Some(state),
        ..TaskChange::default()
      },
    )
    .await
    .expect("the task is moved");
}

#[tokio::test]
async fn a_supervisor_splits_the_steps_ahead_of_the_work_while_the_item_is_leased() {
  let service = Service::start().await;
  let client = service.client();
  let supervisor = service.supervisor();
  let item = service.open_item("build", "parser").await;
  supervisor
    .put_work_order(
      item.id,
      &written(&[
        whole("investigate", Some("web"), true),
        whole("implement", Some("web"), true),
        whole("release", None, true),
      ]),
    )
    .await
    .expect("the plan is saved before the job takes it");
  lease(&service, "build", item.id).await;

  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  reach(&service, item.id, &tasks[0], TaskState::Done).await;
  reach(&service, item.id, &tasks[1], TaskState::Current).await;
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  let (investigate, implement) = (tasks[0].clone(), tasks[1].clone());

  // The work stands at stage 2, so the plan up to it is the plan the job runs in and every step after it is free
  // to be cut up, with the plan's two marks written in the same save (docs/api.md, "Work orders and tasks").
  let saved = supervisor
    .put_work_order(
      item.id,
      &WorkOrderBody {
        open: true,
        live_stage: Some(5),
        steps: vec![
          whole("investigate", Some("web"), true),
          whole("implement", Some("web"), true),
          whole("test the parser", Some("web"), false),
          whole("review the change", Some("api"), true),
          whole("ship it", Some("api"), true),
        ],
        ..body(&[])
      },
    )
    .await
    .expect("the steps ahead of the work change, and its marks with them");
  assert!(saved.open, "the plan says steps are still to come");
  assert_eq!(saved.live_stage, Some(5));
  assert_eq!(
    saved.steps,
    ["investigate", "implement", "test the parser", "review the change", "ship it"]
  );

  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(
    titles(&tasks),
    [
      (1, "investigate"),
      (2, "implement"),
      (3, "test the parser"),
      (4, "review the change"),
      (5, "ship it")
    ]
  );
  assert_eq!(tasks[0], investigate, "the step the work passed keeps its task whole");
  assert_eq!(tasks[1], implement, "the step the work stands on keeps its task whole");
  assert_eq!(marks(&tasks[2]), (Some("web"), false), "a step that runs straight on");
  assert_eq!(marks(&tasks[4]), (Some("api"), true));
  assert_eq!(client.work_order(item.id).await.expect("read").steps.len(), 5);
}

#[tokio::test]
async fn a_plan_change_that_passes_the_step_the_work_reached_names_that_step() {
  let service = Service::start().await;
  let client = service.client();
  let supervisor = service.supervisor();
  let item = service.open_item("build", "parser").await;
  supervisor
    .put_work_order(
      item.id,
      &written(&[
        whole("design", Some("web"), true),
        whole("build", Some("web"), true),
        whole("check", Some("web"), true),
      ]),
    )
    .await
    .expect("the plan is saved");
  lease(&service, "build", item.id).await;
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  reach(&service, item.id, &tasks[1], TaskState::Current).await;

  // The words of the step the work stands on.
  let rewritten = supervisor
    .put_work_order(
      item.id,
      &written(&[
        whole("design", Some("web"), true),
        whole("build it fast", Some("web"), true),
        whole("check", Some("web"), true),
      ]),
    )
    .await
    .expect_err("the step the work reached keeps its words");
  assert_eq!((rewritten.code(), rewritten.status()), (Some("conflict"), Some(409)));
  assert!(
    rewritten
      .refusal()
      .is_some_and(|refusal| refusal.error.contains("step 2") && refusal.error.contains("build")),
    "the refusal names the step"
  );

  // A field of it, which is the repository the examined work already stands on.
  let refielded = supervisor
    .put_work_order(
      item.id,
      &written(&[
        whole("design", Some("web"), true),
        whole("build", Some("api"), true),
        whole("check", Some("web"), true),
      ]),
    )
    .await
    .expect_err("the step the work reached keeps its repository");
  assert_eq!(refielded.code(), Some("conflict"));

  // A plan ending before it, which would take the step the work stands on out of the plan.
  let shortened = supervisor
    .put_work_order(item.id, &written(&[whole("design", Some("web"), true)]))
    .await
    .expect_err("the plan cannot end behind the work");
  assert_eq!(shortened.code(), Some("conflict"));

  // Nothing of the three was written, and the steps ahead of the work are still the supervisor's to change.
  assert_eq!(client.work_order(item.id).await.expect("read").steps, ["design", "build", "check"]);
  supervisor
    .put_work_order(
      item.id,
      &written(&[
        whole("design", Some("web"), true),
        whole("build", Some("web"), true),
        whole("test the parser", Some("web"), true),
      ]),
    )
    .await
    .expect("the step ahead of the work is taken out and another put in its place");
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(titles(&tasks), [(1, "design"), (2, "build"), (3, "test the parser")]);
  assert_eq!(tasks[1].state, TaskState::Current, "the task the work stands on is the same one");
}

#[tokio::test]
async fn a_worker_leaves_a_leased_plan_to_its_supervisor() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  client
    .put_work_order(item.id, &body(&["read", "build", "ship"]))
    .await
    .expect("the plan is saved");
  lease(&service, "build", item.id).await;

  // The tail of an unbegun plan is as much the supervisor's as any other part of it.
  let refused = client
    .put_work_order(item.id, &body(&["read", "build", "ship", "polish"]))
    .await
    .expect_err("no worker rewrites the plan of leased work");
  assert_eq!((refused.code(), refused.status()), (Some("steps-supervisor"), Some(403)));
  assert!(
    refused
      .refusal()
      .and_then(|refusal| refusal.next.as_deref())
      .is_some_and(|next| next.contains("behind the plan")),
    "the refusal says the way on"
  );

  // The plan written again exactly as it stands is no change and goes through, with every other field.
  let stood = client
    .put_work_order(
      item.id,
      &WorkOrderBody {
        purpose: "the parser, in whole".to_owned(),
        ..body(&["read", "build", "ship"])
      },
    )
    .await
    .expect("written as it stands");
  assert_eq!((stood.purpose.as_str(), stood.steps.len()), ("the parser, in whole", 3));

  // A patch of the steps is refused alike, while a patch of any other field is not.
  let patched = client
    .change_work_order(
      item.id,
      &WorkOrderChange {
        steps: Some(vec![GivenStep::from("read"), GivenStep::from("build tests")]),
        ..WorkOrderChange::default()
      },
    )
    .await
    .expect_err("a patch is no way round the rule");
  assert_eq!(patched.code(), Some("steps-supervisor"));
  let worded = client
    .change_work_order(
      item.id,
      &WorkOrderChange {
        directive: Some("write it, then test it".to_owned()),
        ..WorkOrderChange::default()
      },
    )
    .await
    .expect("the directive moves");
  assert_eq!(worded.directive, "write it, then test it");

  // The supervisor rewrites the whole of an unbegun plan, and the worker still adds one step behind the plan.
  service
    .supervisor()
    .change_work_order(
      item.id,
      &WorkOrderChange {
        steps: Some(vec![
          GivenStep::from("read the parser"),
          GivenStep::from("build it"),
          GivenStep::from("ship it"),
        ]),
        open: Some(true),
        ..WorkOrderChange::default()
      },
    )
    .await
    .expect("the plan is rewritten ahead of the work");
  let added = client.add_step(item.id, &step("package it")).await.expect("added behind the plan");
  assert_eq!(
    client.work_order(item.id).await.expect("read").steps,
    ["read the parser", "build it", "ship it", "package it"]
  );
  assert_eq!((added.stage, added.title.as_str()), (4, "package it"));
}

#[tokio::test]
async fn a_saving_moves_the_plan_and_its_mark_and_is_judged_as_one() {
  let service = Service::start().await;
  let client = service.client();
  let supervisor = service.supervisor();
  let item = service.open_item("build", "parser").await;
  supervisor
    .put_work_order(item.id, &marked(&["read", "build", "check", "ship"], 4))
    .await
    .expect("the plan is saved with the stage that works on the live system");
  lease(&service, "build", item.id).await;

  // The plan given and the mark of the same saving are judged together: the step that comes to stand before the
  // live stage runs straight on, and the step before the mark as it moves is examined (docs/api.md, "Work orders
  // and tasks").
  let moved = supervisor
    .change_work_order(
      item.id,
      &WorkOrderChange {
        steps: Some(vec![
          whole("read", None, true),
          whole("build", None, true),
          whole("test it", None, false),
          whole("review it", Some("web"), true),
          whole("ship it", Some("web"), true),
        ]),
        live_stage: Some(Some(5)),
        ..WorkOrderChange::default()
      },
    )
    .await
    .expect("the plan is cut up and its mark moved in one saving");
  assert_eq!((moved.live_stage, moved.steps.len()), (Some(5), 5));
  assert_eq!(moved.steps, ["read", "build", "test it", "review it", "ship it"]);
  let tasks = client.tasks(item.id, &TaskQuery::default()).await.expect("listed").items;
  assert_eq!(marks(&tasks[2]), (None, false), "the step that runs straight on");

  // The other direction: a mark moved so that the step before it runs straight on is refused, and the plan and
  // the mark that stood are left as they were.
  let refused = supervisor
    .change_work_order(
      item.id,
      &WorkOrderChange {
        steps: Some(vec![
          whole("read", None, true),
          whole("build it", None, false),
          whole("ship it", Some("web"), true),
        ]),
        live_stage: Some(Some(3)),
        ..WorkOrderChange::default()
      },
    )
    .await
    .expect_err("the step before the live stage would go live unexamined");
  assert_eq!(refused.code(), Some("bad-request"));
  let stood = client.work_order(item.id).await.expect("read");
  assert_eq!((stood.live_stage, stood.steps.len()), (Some(5), 5));
}

#[tokio::test]
async fn a_save_that_names_no_mark_is_judged_against_the_one_that_stands() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;
  client
    .put_work_order(item.id, &marked(&["read", "build", "ship"], 3))
    .await
    .expect("the plan is saved with its mark");

  // A plan shorter than the mark the save leaves standing.
  let too_short = client
    .put_work_order(item.id, &body(&["read", "build"]))
    .await
    .expect_err("the mark that stands names no step of the plan given");
  assert_eq!(too_short.code(), Some("bad-request"));

  // A plan whose step before the mark that stands runs straight on.
  let unexamined = client
    .put_work_order(
      item.id,
      &written(&[whole("read", None, true), whole("build", None, false), whole("ship", None, true)]),
    )
    .await
    .expect_err("the change would go live unexamined");
  assert_eq!(unexamined.code(), Some("bad-request"));

  // Neither was written, and a plan that is right with the mark that stands is taken with it.
  let stood = client.work_order(item.id).await.expect("read");
  assert_eq!((stood.live_stage, stood.steps.len()), (Some(3), 3));
  let kept = client
    .put_work_order(item.id, &body(&["read", "build", "check", "ship"]))
    .await
    .expect("the mark that stands names the third step of the plan given");
  assert_eq!((kept.live_stage, kept.steps.len()), (Some(3), 4));
}

#[tokio::test]
async fn a_plan_whose_first_step_is_the_live_one_has_no_step_before_it() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "parser").await;

  let made = client
    .put_work_order(item.id, &marked(&["ship it"], 1))
    .await
    .expect("the live stage is the plan's first step");
  assert_eq!((made.live_stage, made.steps.len()), (Some(1), 1));

  // The same mark moved onto the first step of a longer plan, which is where a plan grows a live stage of its own.
  client
    .put_work_order(item.id, &marked(&["build", "ship it"], 2))
    .await
    .expect("a longer plan");
  let moved = client
    .change_work_order(item.id, &mark(Some(1)))
    .await
    .expect("the mark moves onto the first step");
  assert_eq!((moved.live_stage, moved.steps.len()), (Some(1), 2));
}
