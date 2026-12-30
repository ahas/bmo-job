//! The item's verbs from a shell (docs/cli.md): a run leaves its account and what it could not reach on its item,
//! and a step for a later stage of it, through the service's own routes; it moves none of its item's state.

use crate::support;

use std::collections::BTreeMap;

use bmo_job::item_cli::{AccountArgs, AddArgs, StopHereArgs, add, close, stop_here};
use bmo_job::job_close::{Standing, waiting_commit, waiting_commits, write_standings};
use bmo_job_client::{
  Close, ClosePhase, ItemChange, ItemQuery, ItemState, LabelValuesBody, LeaseAsk, LeaseWait, NewItem,
  NewReview, PageQuery, ReportKind, ReviewKind,
};

use support::Service;

// One entry of an item's record of closes.
fn closed(repository: &str, phase: ClosePhase, commit: Option<&str>) -> Close {
  Close {
    repository: Some(repository.to_owned()),
    phase,
    commit: commit.map(str::to_owned),
  }
}

#[tokio::test]
async fn a_closing_leaves_its_reports_and_moves_no_state() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      title: "a closing item".to_owned(),
      goal: "close it".to_owned(),
      queue_name: "todo".to_owned(),
      labels: BTreeMap::from([("lane".to_owned(), "todo".to_owned())]),
      ..NewItem::default()
    })
    .await
    .unwrap();

  assert_eq!(item.state, ItemState::Open);

  let lease = client
    .take_lease(
      &LeaseAsk {
        queue_name: "todo".to_owned(),
        holder_name: "worker".to_owned(),
        ttl_ms: 60_000,
        assignee_name: None,
        item_id: Some(item.id),
        frozen: None,
      },
      &LeaseWait { wait_ms: None },
    )
    .await
    .unwrap()
    .expect("the item is leased");

  assert_eq!(lease.item_id, item.id);

  let lines = close(
    &client,
    &AccountArgs {
      done: item.id,
      report: Some("The work is done.".to_owned()),
      unfinished: Some("No hardware to reach.".to_owned()),
      by: "helper".to_owned(),
    },
  )
  .await
  .unwrap();

  assert_eq!(lines.len(), 3, "two reports and the line naming what it waits on");
  assert!(lines[2].contains("\"waitsOn\":\"orderer\""), "{}", lines[2]);

  let kept = client.item(item.id).await.unwrap();

  assert_eq!(kept.state, ItemState::Leased, "its orderer moves it");

  let reports = client.reports(item.id, &PageQuery::default()).await.unwrap();

  assert_eq!(reports.items.len(), 2);
  assert_eq!(reports.items[0].kind, ReportKind::Held);
  assert_eq!(reports.items[0].body, "No hardware to reach.");
  assert_eq!(reports.items[0].actor_name, "helper");
  assert_eq!(
    reports.items[0].labels,
    BTreeMap::from([("account".to_owned(), "unfinished".to_owned())]),
    "the note is labelled the unfinished one"
  );
  assert_eq!(reports.items[1].kind, ReportKind::Final);
  assert_eq!(reports.items[1].body, "The work is done.");
  assert_eq!(reports.items[1].actor_name, "helper");
  assert!(reports.items[1].labels.is_empty(), "the account carries no label");
}

#[tokio::test]
async fn each_repository_s_close_is_written_on_the_item_and_a_closing_names_every_commit_it_waits_on() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      title: "a waiting item".to_owned(),
      goal: "close it once it is live".to_owned(),
      queue_name: "todo".to_owned(),
      labels: BTreeMap::from([("lane".to_owned(), "todo".to_owned())]),
      ..NewItem::default()
    })
    .await
    .unwrap();

  client
    .take_lease(
      &LeaseAsk {
        queue_name: "todo".to_owned(),
        holder_name: "worker".to_owned(),
        ttl_ms: 60_000,
        assignee_name: None,
        item_id: Some(item.id),
        frozen: None,
      },
      &LeaseWait { wait_ms: None },
    )
    .await
    .unwrap()
    .expect("the item is leased");

  // A hand close, made by the caller that examines the work: it permits itself, so the record moves at once.
  let hand = service.supervisor();

  write_standings(&hand, item.id, &[("web".to_owned(), Standing::Testing)]).await.unwrap();

  let testing = client.item(item.id).await.unwrap();

  assert_eq!(testing.close_record, vec![closed("web", ClosePhase::Testing, None)]);
  assert_eq!(
    testing.labels.get("lane").map(String::as_str),
    Some("todo"),
    "its other labels are kept"
  );
  assert_eq!(waiting_commit(&testing), None);

  write_standings(&hand, item.id, &[("web".to_owned(), Standing::WaitingBatch("0123abcd".to_owned()))])
    .await
    .unwrap();
  write_standings(&hand, item.id, &[("drive".to_owned(), Standing::WaitingBatch("4567ef01".to_owned()))])
    .await
    .unwrap();

  let waiting = client.item(item.id).await.unwrap();

  assert_eq!(
    waiting_commits(&waiting.close_record),
    BTreeMap::from([
      ("drive".to_owned(), "4567ef01".to_owned()),
      ("web".to_owned(), "0123abcd".to_owned())
    ]),
    "the second repository's close keeps the first's commit"
  );
  assert_eq!(waiting_commit(&waiting), Some("4567ef01"));

  let lines = close(
    &client,
    &AccountArgs {
      done: item.id,
      report: Some("The work is done.".to_owned()),
      unfinished: None,
      by: "helper".to_owned(),
    },
  )
  .await
  .unwrap();
  let waits: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();

  assert_eq!(lines.len(), 2, "the report and the line naming what it waits on");
  assert_eq!(
    waits,
    serde_json::json!({
      "itemId": item.id,
      "state": "leased",
      "waitsOn": "deployment",
      "commit": "4567ef01",
      "commits": { "drive": "4567ef01", "web": "0123abcd" },
    })
  );

  let kept = client.item(item.id).await.unwrap();

  assert_eq!(kept.state, ItemState::Leased, "it is done once its commits are live");
  assert_eq!(client.reports(item.id, &PageQuery::default()).await.unwrap().items.len(), 1);

  write_standings(&hand, item.id, &[("drive".to_owned(), Standing::Off)]).await.unwrap();
  write_standings(&hand, item.id, &[("web".to_owned(), Standing::Off)]).await.unwrap();

  let off = client.item(item.id).await.unwrap();

  // The item stands in the queue, so it carries its waiting reason from the raise that opened it.
  assert_eq!(
    off.labels,
    BTreeMap::from([
      ("lane".to_owned(), "todo".to_owned()),
      ("wait-reason".to_owned(), "raised".to_owned())
    ])
  );

  close(
    &client,
    &AccountArgs {
      done: item.id,
      report: None,
      unfinished: None,
      by: "helper".to_owned(),
    },
  )
  .await
  .unwrap();

  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Leased);
}

#[test]
fn the_unit_declares_every_noun_bmo_finds_it_by() {
  let output = std::process::Command::new(env!("CARGO_BIN_EXE_bmo-job")).arg("nouns").output().unwrap();

  assert!(output.status.success());
  assert_eq!(String::from_utf8_lossy(&output.stdout), "job\njob ask\thome\nqueue\nlease\n");
}

#[tokio::test]
async fn the_command_leaves_the_account_with_the_address_and_token_the_run_names() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      title: "a command's item".to_owned(),
      goal: "close it".to_owned(),
      queue_name: "todo".to_owned(),
      labels: BTreeMap::from([("lane".to_owned(), "todo".to_owned())]),
      ..NewItem::default()
    })
    .await
    .unwrap();

  client
    .take_lease(
      &LeaseAsk {
        queue_name: "todo".to_owned(),
        holder_name: "worker".to_owned(),
        ttl_ms: 60_000,
        assignee_name: None,
        item_id: Some(item.id),
        frozen: None,
      },
      &LeaseWait { wait_ms: None },
    )
    .await
    .unwrap()
    .expect("the item is leased");

  let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .args([
      "job",
      "account",
      &format!("#{}", item.id),
      "--report",
      "The work is done.",
      "--unfinished",
      "No hardware to reach.",
      "--by",
      "helper",
    ])
    .env("BMO_JOB_URL", &service.url)
    .env("BMO_JOB_TOKEN", support::TOKEN)
    .env_remove("BMO_TASK_LOCKED")
    .output()
    .await
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(client.item(item.id).await.unwrap().state, ItemState::Leased);

  let reports = client.reports(item.id, &PageQuery::default()).await.unwrap();

  assert_eq!(reports.items.len(), 2);
  assert_eq!(reports.items[0].kind, ReportKind::Held);
  assert_eq!(reports.items[1].kind, ReportKind::Final);
}

async fn leased(service: &Service, title: &str) -> i64 {
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      title: title.to_owned(),
      goal: "the work".to_owned(),
      queue_name: "todo".to_owned(),
      scope: Some("56".to_owned()),
      labels: BTreeMap::from([("lane".to_owned(), "todo".to_owned())]),
      ..NewItem::default()
    })
    .await
    .unwrap();

  client
    .take_lease(
      &LeaseAsk {
        queue_name: "todo".to_owned(),
        holder_name: "worker".to_owned(),
        ttl_ms: 60_000,
        assignee_name: None,
        item_id: Some(item.id),
        frozen: None,
      },
      &LeaseWait { wait_ms: None },
    )
    .await
    .unwrap()
    .expect("the item is leased");

  item.id
}

// The command line as a shell runs it against the service, from a person's shell unless `in_job`.
async fn run(service: &Service, in_job: bool, args: &[&str]) -> std::process::Output {
  let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"));

  command
    .args(args)
    .env("BMO_JOB_URL", &service.url)
    .env("BMO_JOB_TOKEN", support::TOKEN)
    .env("BMO_RUN_AGENT", "helper")
    .env_remove("BMO_AGENT_PLACE")
    .env_remove("BMO_TASK_LOCKED")
    .env_remove("CLAUDE_PID")
    .env_remove("BMO_RUN_NAME");

  if in_job {
    command.env("BMO_TASK_LOCKED", "1");
  }

  command.output().await.unwrap()
}

#[tokio::test]
async fn a_run_in_a_place_writes_as_the_agent_the_place_names() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let item = leased(&service, "the source").await;
  let place = tempfile::tempdir().unwrap();
  std::fs::write(place.path().join("run.json"), r#"{ "env": { "BMO_RUN_AGENT": "placed" } }"#).unwrap();

  let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .args(["job", "add", "--title", "a row", "--goal", "reach it", "--raised-by", &item.to_string()])
    .env("BMO_JOB_URL", &service.url)
    .env("BMO_JOB_TOKEN", support::TOKEN)
    .env("BMO_AGENT_PLACE", place.path())
    .env("BMO_RUN_AGENT", "the-program")
    .output()
    .await
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

  let raised: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

  assert_eq!(raised["requesterName"], "placed");
}

// A run stopping short leaves its account with `job stop-here`, a person's shell leaves a finished item's account
// with `job account`, and a job closing its item is pointed at `bmo job done` (docs/cli.md,
// 「`bmo-job job stop-here`」, 「The item's verbs」).
#[tokio::test]
async fn the_verbs_a_run_ends_with_answer_where_they_stand() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = leased(&service, "verbs moved").await;
  let id = item.to_string();

  let stopped = run(&service, true, &["job", "stop-here", &id, "--report", "Half is done."]).await;

  assert!(stopped.status.success(), "{}", String::from_utf8_lossy(&stopped.stderr));

  let refused = run(&service, true, &["job", "account", &id, "--report", "All done."]).await;
  let said = String::from_utf8_lossy(&refused.stderr);

  assert!(!refused.status.success() && said.contains("bmo job done"), "{said}");

  let reports = client.reports(item, &PageQuery::default()).await.unwrap();

  assert_eq!(reports.items.len(), 1, "only the stop-here's account is kept");
  assert_eq!(reports.items[0].kind, ReportKind::Held);
  assert_eq!(reports.items[0].body, "Half is done.");

  let closed = run(&service, false, &["job", "account", &id, "--report", "All done."]).await;

  assert!(closed.status.success(), "{}", String::from_utf8_lossy(&closed.stderr));

  let reports = client.reports(item, &PageQuery::default()).await.unwrap();

  assert!(
    reports
      .items
      .iter()
      .any(|report| report.kind == ReportKind::Final && report.body == "All done."),
    "a person's closing keeps its account: {:?}",
    reports.items
  );
}

#[tokio::test]
async fn a_stop_here_leaves_the_account_on_the_item_and_moves_no_state() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = leased(&service, "stopped short").await;
  let args = StopHereArgs {
    item,
    report: Some("The parser is done; the next run starts at the lexer.".to_owned()),
    by: "helper".to_owned(),
  };

  stop_here(
    &client,
    &StopHereArgs {
      report: None,
      ..args.clone()
    },
  )
  .await
  .expect_err("an account names what is finished");
  stop_here(&client, &args).await.expect("kept");
  stop_here(
    &client,
    &StopHereArgs {
      report: Some("And the lexer's first half.".to_owned()),
      ..args.clone()
    },
  )
  .await
  .expect("kept");

  let stands = client.item(item).await.unwrap();

  assert_eq!(stands.state, ItemState::Leased, "holding it is its orderer's");
  assert!(!stands.labels.contains_key("hold-why"));

  let reports = client.reports(item, &PageQuery::default()).await.unwrap();

  assert_eq!(reports.items.len(), 2);
  assert!(reports.items.iter().all(|report| report.kind == ReportKind::Held));
  assert!(
    reports.items.iter().all(|report| report.labels.is_empty()),
    "a stop-here account is no unfinished note"
  );
}

#[tokio::test]
async fn a_closing_carrying_a_page_hosted_elsewhere_is_refused() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = leased(&service, "a report with a gist").await;

  close(
    &client,
    &AccountArgs {
      done: item,
      report: Some("See https://gist.github.com/someone/abc.".to_owned()),
      unfinished: None,
      by: "helper".to_owned(),
    },
  )
  .await
  .expect_err("refused");

  assert_eq!(client.item(item).await.unwrap().state, ItemState::Leased);
}

#[tokio::test]
async fn a_row_raised_by_a_job_stands_a_draft_in_its_items_queue_and_scope() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = leased(&service, "the source").await;

  client
    .change_item(
      item,
      &ItemChange {
        assignee_name: Some(Some("the-repository".to_owned())),
        ..ItemChange::default()
      },
    )
    .await
    .unwrap();

  let raised = add(
    &client,
    &AddArgs {
      title: "what is left".to_owned(),
      goal: "Close the parser's open file before the run ends.".to_owned(),
      background: Some("  It was left because the source closed first.  ".to_owned()),
      raised_by: Some(item),
      repositories: Vec::new(),
      from_todo: Some("12:2".to_owned()),
      by: "helper".to_owned(),
    },
  )
  .await
  .expect("raised");
  let raised: serde_json::Value = serde_json::from_str(&raised).unwrap();
  let row = client.item(raised["id"].as_i64().unwrap()).await.unwrap();

  assert_eq!(row.state, ItemState::Draft);
  assert_eq!(row.queue_name, "todo");
  // The verb files the two fields as they are: the goal trimmed, the background trimmed too, and no brief.
  assert_eq!(row.goal.as_deref(), Some("Close the parser's open file before the run ends."));
  assert_eq!(row.background.as_deref(), Some("It was left because the source closed first."));
  assert_eq!(row.brief, "", "a row raised now holds no brief");
  assert_eq!(row.scope.as_deref(), Some("56"));
  assert_eq!(row.raised_by, Some(item));
  assert_eq!(row.labels["from-todo"], "12:2");
  assert_eq!(row.requester_name.as_deref(), Some("helper"));
  // A row names the repository its work is in: the one given, else the raising item's own.
  assert_eq!(row.assignee_name.as_deref(), Some("the-repository"));
  assert!(!row.labels.contains_key("repositories"), "a row of one repository carries no list");

  let elsewhere = add(
    &client,
    &AddArgs {
      title: "work in another repository".to_owned(),
      goal: "The source's run found it in a repository of its own.".to_owned(),
      raised_by: Some(item),
      repositories: vec!["another-repository".to_owned()],
      by: "helper".to_owned(),
      ..AddArgs::default()
    },
  )
  .await
  .expect("raised");
  let elsewhere: serde_json::Value = serde_json::from_str(&elsewhere).unwrap();
  let elsewhere = client.item(elsewhere["id"].as_i64().unwrap()).await.unwrap();

  assert_eq!(elsewhere.assignee_name.as_deref(), Some("another-repository"));
  assert!(
    !elsewhere.labels.contains_key("repositories"),
    "a row of one repository carries no list"
  );

  // A row whose work spans repositories names the first as its assignee and every one, once each, in its label.
  let spanning = add(
    &client,
    &AddArgs {
      title: "work across repositories".to_owned(),
      goal: "The source's run found it spans a base library and its consumers.".to_owned(),
      raised_by: Some(item),
      repositories: vec![
        "the-base".to_owned(),
        " a-consumer ".to_owned(),
        "the-base".to_owned(),
        String::new(),
        "another-consumer".to_owned(),
      ],
      by: "helper".to_owned(),
      ..AddArgs::default()
    },
  )
  .await
  .expect("raised");
  let spanning: serde_json::Value = serde_json::from_str(&spanning).unwrap();
  let spanning = client.item(spanning["id"].as_i64().unwrap()).await.unwrap();

  assert_eq!(spanning.assignee_name.as_deref(), Some("the-base"));
  assert_eq!(spanning.labels["repositories"], "the-base,a-consumer,another-consumer");

  add(&client, &AddArgs::default())
    .await
    .expect_err("a row names its title, goal and source");

  let no_goal = add(
    &client,
    &AddArgs {
      title: "a row with no goal".to_owned(),
      raised_by: Some(item),
      background: Some("grounds, but nothing asked for".to_owned()),
      ..AddArgs::default()
    },
  )
  .await
  .expect_err("the goal is the one text a row must carry");

  assert!(no_goal.contains("goal"), "the refusal says what is missing: {no_goal}");
  assert_eq!(
    client
      .items(&ItemQuery::default())
      .await
      .expect("read")
      .items
      .iter()
      .filter(|item| item.title == "a row with no goal")
      .count(),
    0,
    "a refused row is not filed"
  );
}

/// A row raised out of an item carries that item's orderer, so a question about the row is told by the supervisor
/// that ordered the work (docs/cli.md, 「The item's verbs」).
#[tokio::test]
async fn a_row_raised_out_of_an_item_carries_its_orderer() {
  let service = Service::start().await;
  let client = service.client();
  let ordered = client
    .create_item(&NewItem {
      title: "an item a supervisor filed".to_owned(),
      goal: "the source of the row".to_owned(),
      queue_name: "todo".to_owned(),
      scope: Some("56".to_owned()),
      labels: BTreeMap::from([("ordered-by".to_owned(), "chat-agent".to_owned())]),
      ..NewItem::default()
    })
    .await
    .unwrap();

  let raised = add(
    &client,
    &AddArgs {
      title: "what the run left".to_owned(),
      goal: "It was left for a later stage of the same work.".to_owned(),
      raised_by: Some(ordered.id),
      repositories: Vec::new(),
      by: "job-7".to_owned(),
      ..AddArgs::default()
    },
  )
  .await
  .expect("raised");
  let raised: serde_json::Value = serde_json::from_str(&raised).unwrap();
  let row = client.item(raised["id"].as_i64().unwrap()).await.unwrap();

  assert_eq!(row.labels["ordered-by"], "chat-agent");
  assert_eq!(row.scope.as_deref(), Some("56"));

  // An item that names no orderer leaves the row without one; the voice is then the room's own.
  let plain = add(
    &client,
    &AddArgs {
      title: "a row out of an unlabelled item".to_owned(),
      goal: "The source names no supervisor.".to_owned(),
      raised_by: Some(
        client
          .create_item(&NewItem {
            title: "an item of no orderer".to_owned(),
            goal: "no label".to_owned(),
            queue_name: "todo".to_owned(),
            ..NewItem::default()
          })
          .await
          .unwrap()
          .id,
      ),
      repositories: Vec::new(),
      by: "job-7".to_owned(),
      ..AddArgs::default()
    },
  )
  .await
  .expect("raised");
  let plain: serde_json::Value = serde_json::from_str(&plain).unwrap();

  assert_eq!(plain["labels"], serde_json::json!({}), "no orderer is invented: {plain}");
}

#[tokio::test]
async fn a_row_raised_out_of_an_item_drops_an_orderer_the_list_no_longer_holds() {
  let service = Service::start().await;
  let client = service.client();
  let source = client
    .create_item(&NewItem {
      title: "an item a supervisor filed".to_owned(),
      goal: "the source of the row".to_owned(),
      queue_name: "todo".to_owned(),
      scope: Some("56".to_owned()),
      labels: BTreeMap::from([("ordered-by".to_owned(), "chat-agent".to_owned())]),
      ..NewItem::default()
    })
    .await
    .unwrap();
  let raise = async |title: &str, listed: &str| {
    let list = LabelValuesBody {
      values: vec![listed.to_owned()],
    };
    client.put_label_values("ordered-by", &list).await.expect("published");
    let args = AddArgs {
      title: title.to_owned(),
      goal: "It was left for a later stage of the same work.".to_owned(),
      raised_by: Some(source.id),
      by: "job-7".to_owned(),
      ..AddArgs::default()
    };
    let raised: serde_json::Value =
      serde_json::from_str(&add(&client, &args).await.expect("raised")).unwrap();
    client.item(raised["id"].as_i64().unwrap()).await.unwrap()
  };

  let row = raise("after the supervisor left", "another-agent").await;
  assert!(!row.labels.contains_key("ordered-by"), "{:?}", row.labels);
  assert_eq!(row.scope.as_deref(), Some("56"));

  let row = raise("while the supervisor stands", "chat-agent").await;
  assert_eq!(row.labels["ordered-by"], "chat-agent");
}

#[tokio::test]
async fn a_closing_names_an_open_review_and_leaves_the_item_to_its_orderer() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let client = service.client();
  let item = leased(&service, "a reviewed item").await;
  let entry = |kind: ReviewKind| NewReview {
    kind,
    body: kind.as_str().to_owned(),
    actor_name: "examiner".to_owned(),
    r#ref: Some("job:1".to_owned()),
    stage: None,
    round: None,
    labels: Default::default(),
  };
  let closing = AccountArgs {
    done: item,
    report: Some("The work is done.".to_owned()),
    unfinished: None,
    by: "helper".to_owned(),
  };

  client.add_review(item, &entry(ReviewKind::Opened)).await.unwrap();
  let lines = close(&client, &closing).await.unwrap();

  assert!(lines.last().is_some_and(|line| line.contains("\"waitsOn\":\"review\"")), "{lines:?}");
  assert_eq!(client.item(item).await.unwrap().state, ItemState::Leased);

  client.add_review(item, &entry(ReviewKind::Accepted)).await.unwrap();
  let lines = close(&client, &closing).await.unwrap();

  assert!(lines.last().is_some_and(|line| line.contains("\"waitsOn\":\"orderer\"")), "{lines:?}");
  assert_eq!(client.item(item).await.unwrap().state, ItemState::Leased, "its orderer closes it");
}

#[tokio::test]
async fn an_order_added_to_a_leased_item_keeps_the_others_and_refuses_a_ring() {
  let service = Service::start_unattended(&["lane=todo"]).await;
  let item = leased(&service, "an ordered change").await;
  let number = item.to_string();
  let add = async |first: &str, then: &str| {
    run(&service, true, &["job", "deploy-order", &number, "--first", first, "--then", then]).await
  };
  let order = async || service.client().item(item).await.unwrap().labels["deploy-order"].clone();

  assert!(add("bmo-voice", "bmo-face").await.status.success());
  assert!(add("bmo-face", "bmo-agency").await.status.success());
  assert_eq!(order().await, "bmo-voice>bmo-face,bmo-face>bmo-agency");

  assert!(add("voice", "face").await.status.success(), "a pair already held is no ring");

  for (first, then) in [("face", "voice"), ("bmo-agency", "bmo-voice"), ("bmo-voice", "voice")] {
    assert!(!add(first, then).await.status.success(), "{first} before {then}");
  }

  assert_eq!(order().await, "bmo-voice>bmo-face,bmo-face>bmo-agency");
}
