//! The platform mode (docs/api.md, "Access"): the data root's `env/platform-mode` read as the service starts,
//! standalone judging nothing and asking nobody, console allowing a person only what the account service answers
//! as held.

use crate::support;

use bmo_job::PlatformMode;
use bmo_job::owners::write_owners;
use bmo_job::relations::Relations;
use bmo_job_client::{ItemQuery, NewItem, QueueQuery};

use support::{ACCOUNTS_TOKEN, Service};

const OWNER: i64 = 7;
const STRANGER: i64 = 8;

fn raised(title: &str) -> NewItem {
  NewItem {
    title: title.to_owned(),
    goal: format!("the goal of {title}"),
    queue_name: "build".to_owned(),
    ..NewItem::default()
  }
}

#[test]
fn the_mode_file_reads_standalone_or_console_and_anything_else_as_console() {
  let root = tempfile::tempdir().expect("a scratch data root");
  assert_eq!(PlatformMode::read(root.path()), PlatformMode::Console, "a missing file");

  std::fs::create_dir(root.path().join("env")).expect("the env folder");
  for (text, mode) in [
    ("standalone\n", PlatformMode::Standalone),
    (" console\n", PlatformMode::Console),
    ("", PlatformMode::Console),
    ("Standalone", PlatformMode::Console),
    ("relaxed", PlatformMode::Console),
  ] {
    std::fs::write(root.path().join("env/platform-mode"), text).expect("the mode is written");
    assert_eq!(PlatformMode::read(root.path()), mode, "{text:?}");
  }
}

#[tokio::test]
async fn standalone_judges_nothing_asks_nobody_and_leaves_each_owner_to_a_console_start() {
  let service = Service::start_judging(|accounts| {
    Relations::of(PlatformMode::Standalone, Some((&accounts.url, ACCOUNTS_TOKEN)))
  })
  .await;
  let mine = service.person(OWNER).create_item(&raised("sort the mail")).await.expect("raised");
  let theirs = NewItem {
    account: Some(STRANGER),
    queue_name: "ship".to_owned(),
    ..raised("call the plumber")
  };
  let theirs = service.person(OWNER).create_item(&theirs).await.expect("filed for another");

  service.person(STRANGER).item(mine.id).await.expect("read with no relation");
  let listed = service.person(STRANGER).items(&ItemQuery::default()).await.expect("listed");
  assert_eq!(listed.items.len(), 2, "the list is not narrowed");
  let queues = service.person(STRANGER).queues(&QueueQuery::default()).await.expect("listed");
  assert_eq!(queues.items.len(), 2, "the queue list is not narrowed");
  assert_eq!(service.accounts.asked(), 0, "the account service is never called");

  let console = Relations::at(&service.accounts.url, ACCOUNTS_TOKEN);
  assert_eq!(write_owners(&service.store, &console).await.expect("a pass"), 0);
  assert!(service.accounts.written(OWNER, "owner", &format!("job/item:{}", mine.id)));
  assert!(service.accounts.written(STRANGER, "owner", &format!("job/item:{}", theirs.id)));
}

#[tokio::test]
async fn console_refuses_a_person_s_call_while_no_account_service_is_named() {
  for (case, unnamed) in [
    (
      "left out",
      (|_: &_| Relations::of(PlatformMode::Console, None)) as fn(&support::Accounts) -> Relations,
    ),
    ("a blank address", |_| Relations::at(" ", ACCOUNTS_TOKEN)),
    ("a blank token", |accounts| Relations::at(&accounts.url, " ")),
  ] {
    let service = Service::start_judging(unnamed).await;
    let item = service.client().create_item(&raised("sweep the yard")).await.expect("raised");

    let refused = service.person(OWNER).item(item.id).await.expect_err("nothing judges it");
    assert_eq!((refused.status(), refused.code()), (Some(503), Some("access-unchecked")), "{case}");
    assert_eq!(service.accounts.asked(), 0, "{case}: nothing is called");
    service.client().item(item.id).await.expect("the platform's call passes on its token");
  }
}

#[tokio::test]
async fn console_refuses_a_person_s_call_the_account_service_does_not_answer() {
  let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
  let address = format!("http://{}", closed.local_addr().expect("the port's address"));
  drop(closed);
  let service = Service::start_judging(|_| Relations::at(&address, ACCOUNTS_TOKEN)).await;
  let item = service.client().create_item(&raised("mend the gate")).await.expect("raised");

  let refused = service.person(OWNER).item(item.id).await.expect_err("nobody answers");
  assert_eq!((refused.status(), refused.code()), (Some(503), Some("access-unchecked")));
}

/// The `platform-mode` step this repository's deployment runs before the flip, as its declaration carries it.
fn deploy_step() -> String {
  let declaration = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/testbed.toml")).unwrap();
  let declared: toml::Value = toml::from_str(&declaration).unwrap();
  let steps = declared["deploy"]["step"].as_array().expect("the declaration's deploy steps");
  let step = steps
    .iter()
    .find(|step| step["id"].as_str() == Some("platform-mode"))
    .expect("the platform-mode step");
  assert_eq!(
    step["phase"].as_str(),
    Some("before-flip"),
    "written before any unit of the release starts"
  );
  step["command"].as_str().expect("the step's command").to_owned()
}

/// The step run over the data root `root`, as a deployment runs it.
fn deployed(root: &std::path::Path) {
  let ran = std::process::Command::new("sh")
    .arg("-c")
    .arg(deploy_step())
    .env("BMO_DATA_DIR", root)
    .stdin(std::process::Stdio::null())
    .status()
    .expect("the step runs");
  assert!(ran.success(), "the step ended {ran}");
}

/// A deployment writes the mode the install input declares by default, `console`, where the data root holds no
/// word for it, so no unit starts on a value nobody wrote; a word written there is left as it stands.
#[test]
fn a_deployment_writes_the_declared_mode_where_none_stands_and_keeps_a_written_one() {
  let scratch = tempfile::tempdir().unwrap();
  let root = scratch.path();
  let file = root.join("env/platform-mode");
  let _ = std::fs::remove_dir_all(root.join("env"));

  deployed(root);
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "console\n", "a fresh data root");
  assert_eq!(PlatformMode::read(root), PlatformMode::Console);

  std::fs::write(&file, " \n").unwrap();
  deployed(root);
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "console\n", "a file holding no word");

  std::fs::write(&file, "standalone\n").unwrap();
  deployed(root);
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "standalone\n", "a written word stands");
  assert_eq!(PlatformMode::read(root), PlatformMode::Standalone);
  drop(scratch);
}
