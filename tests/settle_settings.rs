//! The deployment settles settings that stand from an earlier release (docs/deploy.md, 「Settings from an earlier
//! release」): `bmo-job settle-settings` takes out the caller keys this release no longer reads, adds `[accounts]`
//! from the account service's own environment file, keeps the settings as they stood, and leaves settings that read
//! as they stand alone.

use std::path::Path;
use std::process::Command;

use bmo_job::Settings;
use bmo_job::settle_settings::{Accounts, Settled, settle};

/// Settings an earlier release wrote: a caller marked as approving, which this release no longer reads, and no
/// account service, a comment among them.
const BEFORE: &str = r#"# kept by hand
[server]
listen = "127.0.0.1:7841"
token_file = "TOKENS/server.token"

[callers.tester]
token_file = "TOKENS/tester.token"
supervises = true
approves = true

[database]
url = "sqlite://DATA/job.db?mode=rwc"
"#;

/// A data root holding the settings above, the service's tokens, and the account service's environment file and
/// token where `with_service` says.
fn data_root(with_service: bool) -> tempfile::TempDir {
  let root = tempfile::tempdir().expect("a scratch data root");
  let env = root.path().join("env");
  std::fs::create_dir_all(&env).expect("env");
  std::fs::write(env.join("server.token"), "server-token\n").expect("token");
  std::fs::write(env.join("tester.token"), "tester-token\n").expect("token");
  let settings = BEFORE
    .replace("TOKENS", &env.display().to_string())
    .replace("DATA", &root.path().display().to_string());
  std::fs::write(env.join("bmo-job.toml"), settings).expect("settings");
  if with_service {
    std::fs::write(env.join("web.env"), "WEB_ADDRESS=http://127.0.0.1:7700\nWEB_TOKEN=web-token\n")
      .expect("web.env");
    std::fs::write(env.join("web.token"), "web-token\n").expect("web.token");
  }
  root
}

fn settled(root: &Path) -> Settled {
  let env = root.join("env");
  settle(&env.join("bmo-job.toml"), &env.join("web.env"), &env.join("web.token")).expect("settled")
}

#[test]
fn settings_from_an_earlier_release_lose_the_retired_key_gain_the_account_service_and_are_kept() {
  let root = data_root(true);
  let env = root.path().join("env");
  let before = std::fs::read_to_string(env.join("bmo-job.toml")).expect("read");
  assert!(
    Settings::load(&env.join("bmo-job.toml")).is_err(),
    "this release does not read them as they stand"
  );

  let kept = env.join("bmo-job.toml.before-settle");
  assert_eq!(
    settled(root.path()),
    Settled {
      dropped: vec!["callers.tester.approves".to_owned()],
      accounts: Accounts::Added,
      kept: Some(kept.canonicalize().expect("kept")),
    }
  );
  assert_eq!(std::fs::read_to_string(&kept).expect("kept"), before);

  let after = std::fs::read_to_string(env.join("bmo-job.toml")).expect("read");
  assert_eq!(
    after.lines().take(9).collect::<Vec<_>>(),
    before.lines().filter(|line| *line != "approves = true").take(9).collect::<Vec<_>>(),
    "the rest stands as written, the comment among it: {after}"
  );
  let settings = Settings::load(&env.join("bmo-job.toml")).expect("the settings read");
  assert!(settings.callers["tester"].supervises);
  assert_eq!(
    settings.accounts().expect("the token reads"),
    Some(("http://127.0.0.1:7700".to_owned(), "web-token".to_owned()))
  );

  assert_eq!(
    settled(root.path()),
    Settled {
      dropped: Vec::new(),
      accounts: Accounts::Stood,
      kept: None,
    },
    "a second run leaves them as they stand"
  );
  assert_eq!(std::fs::read_to_string(env.join("bmo-job.toml")).expect("read"), after);
}

#[test]
fn a_machine_with_no_account_service_still_loses_the_retired_key() {
  let root = data_root(false);
  let env = root.path().join("env");

  let settled = settled(root.path());
  assert!(matches!(settled.accounts, Accounts::NoService(_)));
  assert_eq!(settled.dropped, ["callers.tester.approves"]);
  let settings = Settings::load(&env.join("bmo-job.toml")).expect("the settings read");
  assert!(settings.accounts.is_none());
}

#[test]
fn settings_this_release_cannot_read_stop_the_step_and_stand_as_they_were() {
  let root = data_root(true);
  let env = root.path().join("env");
  let unreadable =
    std::fs::read_to_string(env.join("bmo-job.toml")).expect("read") + "\n[elsewhere]\nkey = 1\n";
  std::fs::write(env.join("bmo-job.toml"), &unreadable).expect("write");

  settle(&env.join("bmo-job.toml"), &env.join("web.env"), &env.join("web.token")).expect_err("refused");
  assert_eq!(std::fs::read_to_string(env.join("bmo-job.toml")).expect("read"), unreadable);
  assert!(!env.join("bmo-job.toml.before-settle").exists());
}

#[test]
fn the_deploy_step_settles_the_settings_under_the_data_root() {
  let root = data_root(true);
  let ran = Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .arg("settle-settings")
    .env("BMO_DATA_DIR", root.path())
    .output()
    .expect("the command runs");

  assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
  let said = String::from_utf8_lossy(&ran.stdout);
  assert!(said.contains("took out callers.tester.approves"), "{said}");
  assert!(said.contains("accounts: added"), "{said}");
  let settings = Settings::load(&root.path().join("env/bmo-job.toml")).expect("the settings read");
  assert!(settings.accounts.is_some());
}
