//! `bmo-job serve` as a unit runs it: it reads its settings file, refuses one it cannot stand on, serves behind
//! the tokens, records an approval as its caller's and of the kind the account service's relations give the
//! person it acts for, and stops on a termination signal even with a stream open (docs/settings.md, docs/cli.md).

use crate::support;
use crate::support::PATIENCE;

use std::path::Path;
use std::process::Stdio;

use bmo_job::Settings;
use bmo_job_client::{ApprovalGiven, ApprovalKind, ItemChange, ItemState, JobClient, NewItem};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use support::{ACCOUNTS_TOKEN, APPROVER_ACCOUNT, Accounts, ROOT};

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
  let names: Vec<&str> = example.callers.keys().map(String::as_str).collect();
  assert_eq!(names, ["lead", "tester"]);
  assert!(example.callers["lead"].supervises && !example.callers["tester"].supervises);
  let accounts = example.accounts.as_ref().expect("the account service");
  assert_eq!(accounts.address, "http://127.0.0.1:3240");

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

  // No caller approves by its settings: what opens a draft is a person's relation, never a caller's mark.
  let approver = format!("[callers.tester]\ntoken_file = \"{}\"\napproves = true\n", own.display());
  let approver = written(dir.path(), "approver.toml", &settings(&approver));
  assert!(Settings::load(&approver).expect_err("no such key").contains("approves"));

  let lead = format!("[callers.lead]\ntoken_file = \"{}\"\nsupervises = true\n", own.display());
  let lead = Settings::load(&written(dir.path(), "lead.toml", &settings(&lead))).expect("loads");
  let access = lead.access().expect("the tokens differ");
  let caller = access.caller("own-token").expect("the caller's token");
  assert_eq!((caller.name.as_deref(), caller.supervises, caller.acting), (Some("lead"), true, None));
  let shared = access.caller("shared-token").expect("the shared token");
  assert_eq!((shared.name.as_deref(), shared.supervises), (None, false));
  assert!(access.caller("another-token").is_none());
}

#[tokio::test]
async fn the_service_serves_by_its_settings_and_stops_on_a_signal() {
  let dir = tempfile::tempdir().expect("a scratch directory");
  let token = written(dir.path(), "token", "served-token\n");
  let caller = written(dir.path(), "caller", "caller-token\n");
  let accounts_token = written(dir.path(), "accounts", &format!("{ACCOUNTS_TOKEN}\n"));
  let (accounts, _answering) = Accounts::start().await;
  // Port 0: the service takes the port the system gives it and says which, so no other socket can take it first.
  let settings = format!(
    "[server]\nlisten = \"127.0.0.1:0\"\ntoken_file = \"{}\"\n\
     [callers.tester]\ntoken_file = \"{}\"\n\
     [accounts]\naddress = \"{}\"\ntoken_file = \"{}\"\n\
     [database]\nurl = \"sqlite://{}?mode=rwc\"\n",
    token.display(),
    caller.display(),
    accounts.url,
    accounts_token.display(),
    dir.path().join("job.db").display()
  );
  let settings = written(dir.path(), "settings.toml", &settings);
  std::fs::create_dir(dir.path().join("env")).expect("the data root's env folder");
  written(dir.path(), "env/platform-mode", "console\n");
  let mut child = Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .arg("serve")
    .env("BMO_JOB_SETTINGS", &settings)
    .env("BMO_DATA_DIR", dir.path())
    .stdout(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .expect("the service starts");

  let url = tokio::time::timeout(PATIENCE, listening(&mut child))
    .await
    .expect("the service comes up");
  let client = JobClient::new(&url, "served-token").expect("a client");
  assert!(client.health().await.expect("the service answers").ready);

  // Whose approval opens a draft is the account service's word: a call for the platform recommends, a person
  // without editor on the item is refused, and one holding it opens the draft.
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
  let stranger = by_caller
    .clone()
    .acting_for(9)
    .change_item(item.id, &approval)
    .await
    .expect_err("no editor");
  assert_eq!((stranger.status(), stranger.code()), (Some(403), Some("forbidden")));
  let approved = by_caller
    .acting_for(APPROVER_ACCOUNT)
    .change_item(item.id, &approval)
    .await
    .expect("approved");
  assert_eq!(approved.state, ItemState::Open);
  assert_eq!(
    (
      approved.approvals[1].kind,
      approved.approvals[1].caller_name.as_deref(),
      approved.approvals[1].account
    ),
    (ApprovalKind::Approval, Some("tester"), Some(APPROVER_ACCOUNT))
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

#[tokio::test]
async fn an_unchecked_refusal_is_said_in_the_log_once_with_its_request_and_cause() {
  let dir = tempfile::tempdir().expect("a scratch directory");
  let token = written(dir.path(), "token", "served-token\n");
  let accounts_token = written(dir.path(), "accounts", &format!("{ACCOUNTS_TOKEN}\n"));
  let (accounts, _answering) = Accounts::start().await;
  accounts.set_down(true);
  let settings = format!(
    "[server]\nlisten = \"127.0.0.1:0\"\ntoken_file = \"{}\"\n\
     [accounts]\naddress = \"{}\"\ntoken_file = \"{}\"\n\
     [database]\nurl = \"sqlite://{}?mode=rwc\"\n",
    token.display(),
    accounts.url,
    accounts_token.display(),
    dir.path().join("job.db").display()
  );
  let settings = written(dir.path(), "settings.toml", &settings);
  std::fs::create_dir(dir.path().join("env")).expect("the data root's env folder");
  written(dir.path(), "env/platform-mode", "console\n");
  let mut child = Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .arg("serve")
    .env("BMO_JOB_SETTINGS", &settings)
    .env("BMO_DATA_DIR", dir.path())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .expect("the service starts");
  let url = tokio::time::timeout(PATIENCE, listening(&mut child))
    .await
    .expect("the service comes up");

  let unit = JobClient::new(&url, "a-unit-key").expect("a client");
  let mut cause = String::new();
  for _ in 0..2 {
    let refused = unit.item(1).await.expect_err("the key is not judged");
    assert_eq!((refused.status(), refused.code()), (Some(503), Some("access-unchecked")));
    cause = refused.to_string();
  }

  let pid = i32::try_from(child.id().expect("the service runs")).expect("a pid");
  // The signal goes to the one process this test started.
  assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
  let ended = tokio::time::timeout(PATIENCE, child.wait_with_output())
    .await
    .expect("the service stops")
    .expect("its output");
  let said = String::from_utf8(ended.stderr).expect("text");
  let lines: Vec<&str> = said.lines().filter(|line| line.contains("GET /items/1 ")).collect();
  assert_eq!(lines.len(), 1, "{said}");
  assert!(cause.contains("caller check") && lines[0].contains("caller check"), "{cause}\n{said}");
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
