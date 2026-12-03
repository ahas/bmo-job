//! `bmo-job serve` as a unit runs it: it reads its settings file, refuses one it cannot stand on, serves behind
//! the tokens, records an approval as its caller's and of the kind the settings give that caller, and stops on a
//! termination signal even with a stream open (docs/settings.md, docs/cli.md).

use crate::support;

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use bmo_job::Settings;
use bmo_job_client::{ApprovalGiven, ApprovalKind, ItemChange, ItemState, JobClient, NewItem};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use support::ROOT;

/// How long a test lets the service take to come up or go down before it fails; a guard, never a wait.
const PATIENCE: Duration = Duration::from_secs(30);

fn written(dir: &Path, name: &str, text: &str) -> std::path::PathBuf {
  let path = dir.join(name);
  std::fs::write(&path, text).expect("a scratch file is written");
  path
}

#[test]
fn the_example_loads_and_a_wrong_file_is_refused() {
  let example = Settings::load(&Path::new(ROOT).join("settings.example.toml")).expect("the example loads");
  assert!(example.database.url.starts_with("sqlite:"));

  let dir = tempfile::tempdir().expect("a scratch directory");
  let unknown = written(
    dir.path(),
    "unknown.toml",
    "[server]\nlisten = \"x\"\ntoken_file = \"t\"\ncolour = 1\n[database]\nurl = \"sqlite://a\"\n",
  );
  assert!(Settings::load(&unknown).expect_err("an unknown key").contains("colour"));
  let other = written(
    dir.path(),
    "other.toml",
    "[server]\nlisten = \"x\"\ntoken_file = \"t\"\n[database]\nurl = \"postgres://a\"\n",
  );
  assert!(Settings::load(&other).expect_err("not SQLite").contains("SQLite"));

  let empty = written(dir.path(), "empty-token", " \n");
  let settings = format!(
    "[server]\nlisten = \"x\"\ntoken_file = \"{}\"\n[database]\nurl = \"sqlite://a\"\n",
    empty.display()
  );
  let settings = Settings::load(&written(dir.path(), "empty.toml", &settings)).expect("loads");
  assert!(settings.token().expect_err("no token").contains("no token"));
}

#[test]
fn the_unattended_labels_are_read_and_one_naming_no_key_is_refused() {
  let example = Settings::load(&Path::new(ROOT).join("settings.example.toml")).expect("the example loads");
  assert_eq!(example.unattended.labels, ["lane=pr-review"]);

  let dir = tempfile::tempdir().expect("a scratch directory");
  let settings = |unattended: &str| {
    format!("[server]\nlisten = \"x\"\ntoken_file = \"t\"\n{unattended}[database]\nurl = \"sqlite://a\"\n")
  };
  let none = Settings::load(&written(dir.path(), "none.toml", &settings(""))).expect("loads");
  assert!(none.unattended.labels.is_empty(), "left out, no label is unattended");
  for (name, label) in [
    ("empty.toml", ""),
    ("keyless.toml", "=fast"),
    ("bare.toml", "pr-review"),
    ("valueless.toml", "lane="),
  ] {
    let refused = written(dir.path(), name, &settings(&format!("[unattended]\nlabels = [\"{label}\"]\n")));
    assert!(
      Settings::load(&refused)
        .expect_err("a label naming no key")
        .contains("is not key=value")
    );
  }
  let unknown = written(dir.path(), "unknown.toml", &settings("[unattended]\nqueues = []\n"));
  assert!(Settings::load(&unknown).expect_err("an unknown key").contains("queues"));
}

#[test]
fn the_question_wait_is_read_a_minute_where_left_out_and_one_out_of_range_is_refused() {
  let example = Settings::load(&Path::new(ROOT).join("settings.example.toml")).expect("the example loads");
  assert_eq!(example.questions.wait_ms, 60_000);

  let dir = tempfile::tempdir().expect("a scratch directory");
  let settings = |questions: &str| {
    format!("[server]\nlisten = \"x\"\ntoken_file = \"t\"\n{questions}[database]\nurl = \"sqlite://a\"\n")
  };
  let none = Settings::load(&written(dir.path(), "none.toml", &settings(""))).expect("loads");
  assert_eq!(none.questions.wait_ms, 60_000, "left out, a minute");
  let named = written(dir.path(), "named.toml", &settings("[questions]\nwait_ms = 600000\n"));
  assert_eq!(Settings::load(&named).expect("loads").questions.wait_ms, 600_000);
  for (name, wait) in [("short.toml", 999), ("long.toml", 86_400_001)] {
    let refused = written(dir.path(), name, &settings(&format!("[questions]\nwait_ms = {wait}\n")));
    assert!(Settings::load(&refused).expect_err("out of range").contains("question wait"));
  }
  let unknown = written(dir.path(), "unknown.toml", &settings("[questions]\nwait = 1\n"));
  assert!(Settings::load(&unknown).expect_err("an unknown key").contains("wait"));
}

#[test]
fn the_callers_are_read_and_a_token_names_one_caller() {
  let example = Settings::load(&Path::new(ROOT).join("settings.example.toml")).expect("the example loads");
  let approvers: Vec<&str> = example
    .callers
    .iter()
    .filter(|(_, caller)| caller.approves)
    .map(|(name, _)| name.as_str())
    .collect();
  assert_eq!(approvers, ["qa-admin"]);
  assert!(!example.callers["tester"].approves, "a caller left unmarked is no approver");

  let dir = tempfile::tempdir().expect("a scratch directory");
  let shared = written(dir.path(), "shared", "shared-token\n");
  let own = written(dir.path(), "own", "own-token\n");
  let settings = |caller: &str| {
    format!(
      "[server]\nlisten = \"x\"\ntoken_file = \"{}\"\n{caller}[database]\nurl = \"sqlite://a\"\n",
      shared.display()
    )
  };

  let taken = format!("[callers.tester]\ntoken_file = \"{}\"\n", shared.display());
  let taken = Settings::load(&written(dir.path(), "taken.toml", &settings(&taken))).expect("loads");
  assert!(taken.access().expect_err("the shared token again").contains("another caller"));

  let misnamed = format!("[callers.\"two words\"]\ntoken_file = \"{}\"\n", own.display());
  let misnamed = written(dir.path(), "misnamed.toml", &settings(&misnamed));
  assert!(Settings::load(&misnamed).expect_err("a name with a space").contains("caller name"));

  let unknown = format!("[callers.tester]\ntoken_file = \"{}\"\nowns = true\n", own.display());
  let unknown = written(dir.path(), "unknown.toml", &settings(&unknown));
  assert!(Settings::load(&unknown).expect_err("an unknown key").contains("owns"));

  let approver = format!("[callers.qa-admin]\ntoken_file = \"{}\"\napproves = true\n", own.display());
  let approver =
    Settings::load(&written(dir.path(), "approver.toml", &settings(&approver))).expect("loads");
  let access = approver.access().expect("the tokens differ");
  let caller = access.caller("own-token").expect("the caller's token");
  assert_eq!((caller.name.as_deref(), caller.approves), (Some("qa-admin"), true));
  let shared = access.caller("shared-token").expect("the shared token");
  assert_eq!((shared.name.as_deref(), shared.approves), (None, false));
  assert!(access.caller("another-token").is_none());
}

#[tokio::test]
async fn the_service_serves_by_its_settings_and_stops_on_a_signal() {
  let dir = tempfile::tempdir().expect("a scratch directory");
  let token = written(dir.path(), "token", "served-token\n");
  let approver = written(dir.path(), "approver", "approver-token\n");
  let caller = written(dir.path(), "caller", "caller-token\n");
  let chat = written(dir.path(), "chat", "chat-token\n");
  // Port 0: the service takes the port the system gives it and says which, so no other socket can take it first.
  let settings = format!(
    "[server]\nlisten = \"127.0.0.1:0\"\ntoken_file = \"{}\"\n\
     [callers.qa-admin]\ntoken_file = \"{}\"\napproves = true\n\
     [callers.tester]\ntoken_file = \"{}\"\n\
     [callers.chat]\ntoken_file = \"{}\"\napproves = true\n\
     [database]\nurl = \"sqlite://{}?mode=rwc\"\n",
    token.display(),
    approver.display(),
    caller.display(),
    chat.display(),
    dir.path().join("job.db").display()
  );
  let settings = written(dir.path(), "settings.toml", &settings);
  let mut child = Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .arg("serve")
    .env("BMO_JOB_SETTINGS", &settings)
    .stdout(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .expect("the service starts");

  let url = tokio::time::timeout(PATIENCE, listening(&mut child))
    .await
    .expect("the service comes up");
  let client = JobClient::new(&url, "served-token").expect("a client");
  assert!(client.health().await.expect("the service answers").ready);

  // Whose approval opens a draft is the settings' word: the callers marked an approver open it, another
  // caller's is a recommendation.
  let item = client
    .create_item(&NewItem {
      title: "served".to_owned(),
      goal: "the served work".to_owned(),
      queue_name: "build".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect("raised");
  let approval = ItemChange {
    approval: Some(ApprovalGiven::default()),
    ..ItemChange::default()
  };
  let by_caller = JobClient::new(&url, "caller-token").expect("a client");
  let recommended = by_caller.change_item(item.id, &approval).await.expect("recorded");
  assert_eq!(recommended.state, ItemState::Draft);
  assert_eq!(
    (recommended.approvals[0].kind, recommended.approvals[0].caller_name.as_deref()),
    (ApprovalKind::Recommendation, Some("tester"))
  );
  let by_approver = JobClient::new(&url, "approver-token").expect("a client");
  let approved = by_approver.change_item(item.id, &approval).await.expect("approved");
  assert_eq!(approved.state, ItemState::Open);
  assert_eq!(
    (approved.approvals[1].kind, approved.approvals[1].caller_name.as_deref()),
    (ApprovalKind::Approval, Some("qa-admin"))
  );

  // The chat caller is marked an approver too: its approval opens the draft and is recorded as its own.
  let chat_item = client
    .create_item(&NewItem {
      title: "chat's".to_owned(),
      goal: "the work asked in a chat".to_owned(),
      queue_name: "build".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect("raised");
  let by_chat = JobClient::new(&url, "chat-token").expect("a client");
  let opened = by_chat.change_item(chat_item.id, &approval).await.expect("approved");
  assert_eq!(opened.state, ItemState::Open);
  assert_eq!(
    (opened.approvals[0].kind, opened.approvals[0].caller_name.as_deref()),
    (ApprovalKind::Approval, Some("chat"))
  );

  let stream = client
    .event_stream(&bmo_job_client::EventQuery::default(), None)
    .await
    .expect("a stream opens");
  let pid = i32::try_from(child.id().expect("the service runs")).expect("a pid");
  // The signal goes to the one process this test started.
  assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
  let status = tokio::time::timeout(PATIENCE, child.wait())
    .await
    .expect("the service stops")
    .expect("an exit");
  assert!(status.success(), "the service stops cleanly: {status}");
  drop(stream);
}

// The address the service says it listens on, read from its standard output, which is read on to its end
// after; a service that ends before it says one fails the test at once, what it wrote on its standard error
// standing in the test's output.
async fn listening(child: &mut tokio::process::Child) -> String {
  let mut said = BufReader::new(child.stdout.take().expect("its standard output")).lines();

  while let Some(line) = said.next_line().await.expect("a line") {
    if let Some(address) = line.strip_prefix("bmo-job: listening on ") {
      tokio::spawn(async move { while let Ok(Some(_)) = said.next_line().await {} });

      return format!("http://{address}");
    }
  }

  panic!("the service ended without saying where it listens");
}
