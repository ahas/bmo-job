//! A job's close ending at the merge (docs/cli.md, "`bmo-job job close`"; docs/deploy.md, "A job closes"): the
//! check over what changed since the remote's main, the job's commits pushed onto it, the item left waiting for
//! its repository's batch deployment, and the record its own deployment writes read for a commit already on main.

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::support;

use bmo_job::close_watch::{RealTime, Running, StepEnd, StepTime, output_within, run_step_kept};
use bmo_job::job_close::{
  Clocks, Closing, JobCloseArgs, SILENCE, SILENCE_MARGIN, Standing, Steps, close, commits_refusal,
  deployed_commit_of, entry_of, keep_standings, local_log, moves_of, permission_refusal, repository_of,
  silence_for,
};

use bmo_job_client::{Close, CloseMove, ClosePhase, ClosesMove, EventQuery, NewItem};

// The clocks a test's close keeps to: the looks and the lines saying where it stands a fraction of a second, and
// the silence and the grace far past anything a loaded machine holds a step or its output for. The grace ends as
// soon as what it waits on is gone, so it costs a test nothing; a test of the silence itself moves a time of its
// own (`ByHand`).
pub(crate) fn quick() -> Clocks {
  Clocks {
    silence: Duration::from_secs(3_600),
    grace: Duration::from_secs(10),
    look: Duration::from_millis(10),
    standing_every: Duration::from_millis(100),
    time: Arc::new(RealTime),
  }
}

// The silence a test of the silence itself keeps to, on a time it moves by hand.
const TESTED_SILENCE: Duration = Duration::from_secs(5);

// A step's time a test moves by hand, standing still between its moves. Its wall stands a year past the machine's,
// so the file the close hands its check reads as touched long ago until the test touches it at this time.
#[derive(Debug)]
struct ByHand {
  steady: Instant,
  wall: SystemTime,
  moved: Mutex<Duration>,
}

impl ByHand {
  fn new() -> Arc<Self> {
    Arc::new(Self {
      steady: Instant::now(),
      wall: SystemTime::now() + Duration::from_secs(365 * 24 * 60 * 60),
      moved: Mutex::new(Duration::ZERO),
    })
  }

  fn advance(&self, by: Duration) {
    *self.moved.lock().expect("the time") += by;
  }

  fn moved(&self) -> Duration {
    *self.moved.lock().expect("the time")
  }
}

impl StepTime for ByHand {
  fn now(&self) -> Instant {
    self.steady + self.moved()
  }

  fn wall(&self) -> SystemTime {
    self.wall + self.moved()
  }
}

// The clocks of a test of the silence: `TESTED_SILENCE` on `time`, a line saying where the check stands at each
// look, and the rest `quick`.
fn by_hand(time: &Arc<ByHand>) -> Clocks {
  Clocks {
    silence: TESTED_SILENCE,
    standing_every: Duration::ZERO,
    time: Arc::clone(time) as Arc<dyn StepTime>,
    ..quick()
  }
}

// A record as the testbed's deployment writes it, under the deploy root it names.
const RECORD: &str = r#"{
  "commit": "{commit}",
  "subject": "A deployment made through the testbed",
  "message": "A deployment made through the testbed",
  "version": "0.1.0-rev.1",
  "at": "2026-10-28T03:02:36.133Z",
  "backup": ""
}"#;

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(dir).args(args).output().expect("git runs");

  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

// A repository whose own identity a rebase the close makes commits with.
pub(crate) fn init(dir: &Path) {
  git(dir, &["init", "-q", "-b", "main"]);
  git(dir, &["config", "user.name", "tester"]);
  git(dir, &["config", "user.email", "tester"]);
}

pub(crate) fn commit(dir: &Path, file: &str, message: &str) -> String {
  fs::write(dir.join(file), format!("{file}\n")).expect("the file");
  git(dir, &["add", file]);
  git(
    dir,
    &["-c", "user.name=tester", "-c", "user.email=tester", "commit", "-q", "-m", message],
  );

  git(dir, &["rev-parse", "HEAD"])
}

// A bare repository standing as the checkout's `origin`, its main pushed from the checkout's HEAD as it stands.
pub(crate) fn remote_for(repo: &Path) -> tempfile::TempDir {
  let remote = tempfile::tempdir().expect("a remote");

  git(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
  git(repo, &["remote", "add", "origin", &remote.path().display().to_string()]);
  git(repo, &["push", "-q", "origin", "HEAD:refs/heads/main"]);

  remote
}

// The commit the remote's main stands at.
pub(crate) fn main_of(remote: &Path) -> String {
  git(remote, &["rev-parse", "refs/heads/main"])
}

// A second clone of the remote with a commit of its own, not yet pushed.
fn other_clone(remote: &Path) -> tempfile::TempDir {
  let other = tempfile::tempdir().expect("another clone");

  git(other.path(), &["clone", "-q", &remote.display().to_string(), "."]);
  commit(other.path(), "elsewhere.md", "Add a page from elsewhere");

  other
}

fn declare_deploy_root(repo: &Path, deploy_root: &Path) {
  fs::write(
    repo.join("testbed.toml"),
    format!(
      "testbed = 0\nname = \"the-test\"\n\n[deploy]\nroot = \"{}\"\nlink = \"deploy\"\n",
      deploy_root.display()
    ),
  )
  .expect("the declaration");
}

pub(crate) fn record_at(deploy_root: &Path, commit: &str) {
  fs::write(deploy_root.join("deployed.json"), RECORD.replace("{commit}", commit)).expect("the record");
}

// A record the platform's data root holds, which a checkout with no declaration reads.
fn platform_record_at(data_root: &Path, commit: &str) {
  fs::write(
    data_root.join("deployed.json"),
    format!(
      "{{\"commit\":\"{commit}\",\"subject\":\"A deployment\",\"at\":\"2026-10-21T18:36:32.828Z\",\"backup\":\"\"}}"
    ),
  )
  .expect("the platform record");
}

// A commit no checkout of the test's repository holds.
pub(crate) const FOREIGN: &str = "b0dd02ec3a4edabffb3c794b3d4e54eeffbe561b";

// An executable stand-in, written by a process of its own. Every test of this binary runs as a thread of one
// process, and a file this process held open for writing would be held as well by every child another thread
// forks until that child execs; running the file inside that window fails with "Text file busy".
pub(crate) fn executable(path: &Path, body: &str) {
  let mut writer = Command::new("sh")
    .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
    .arg(path)
    .stdin(Stdio::piped())
    .spawn()
    .expect("the stand-in's writer");

  writer
    .stdin
    .take()
    .expect("the writer's input")
    .write_all(body.as_bytes())
    .expect("the testbed stand-in");
  assert!(
    writer.wait().expect("the writer ends").success(),
    "the stand-in is written and executable"
  );
}

// A testbed stand-in: its `close-line` holds as the real verb does, `before` run first, then one line said and the
// lines held until its standard input ends, each hold, each line it is told and its letting go written to the file
// `held_lines` reads; its `dependents` writes the last of those lines and its own words to the file `locks_asked`
// reads, and runs `$0.locks-then` where a test wrote one, else says nothing and passes; every other verb runs
// `body`.
pub(crate) fn testbed_stand_in(path: &Path, before: &str, body: &str) {
  executable(
    path,
    &format!(
      "#!/bin/sh\nif [ \"$1\" = close-line ]; then\n  echo \"$@\" >> \"$0.lines\"\n  :\n  {before}\n  echo 'close line: holding'\n  cat >> \"$0.lines\"\n  echo 'let go' >> \"$0.lines\"\n  exit 0\nfi\nif [ \"$1\" = dependents ]; then\n  tail -n 1 \"$0.lines\" >> \"$0.locks\"\n  echo \"$@\" >> \"$0.locks\"\n  [ ! -f \"$0.locks-then\" ] || . \"$0.locks-then\"\n  exit 0\nfi\n{body}"
    ),
  );
}

// What a testbed stand-in does once asked to bring up the consumers' locks.
pub(crate) fn locks_then(testbed: &Path, then: &str) {
  fs::write(beside(testbed, ".locks-then"), then).expect("the stand-in's locks");
}

// What a testbed stand-in was asked of the consumers' locks: for each call the last line it had written of the
// close lines, then its words.
pub(crate) fn locks_asked(testbed: &Path) -> Vec<String> {
  fs::read_to_string(beside(testbed, ".locks"))
    .unwrap_or_default()
    .lines()
    .map(str::to_owned)
    .collect()
}

fn beside(testbed: &Path, suffix: &str) -> PathBuf {
  let mut path = testbed.as_os_str().to_owned();
  path.push(suffix);

  PathBuf::from(path)
}

// What a testbed stand-in wrote of the close lines it held, a line each; none where it held none.
pub(crate) fn held_lines(testbed: &Path) -> Vec<String> {
  fs::read_to_string(beside(testbed, ".lines"))
    .unwrap_or_default()
    .lines()
    .map(str::to_owned)
    .collect()
}

// The words a close asks the consumers' locks with: each checkout it pushed, at the main it was pushed onto.
pub(crate) fn locks_of(landed: &[(&Path, &str)]) -> String {
  let words: Vec<String> = landed
    .iter()
    .map(|(root, base)| format!(" --checkout {}@{base}", git(root, &["rev-parse", "--show-toplevel"])))
    .collect();

  format!("dependents --locks{}", words.concat())
}

// The words a close asks its check of one checkout with: the checkout at its top level since `base`.
fn checked(root: &Path, base: &str) -> String {
  format!("check --checkout {}@{base}\n", git(root, &["rev-parse", "--show-toplevel"]))
}

// A testbed standing in for the real one: it writes the words it was asked with on a line.
fn testbed_at(dir: &Path) -> (PathBuf, PathBuf) {
  let calls = dir.join("testbed-calls");
  let path = dir.join("bmo-testbed");

  testbed_stand_in(&path, "", &format!("echo \"$@\" >> \"{}\"\nexit 0\n", calls.display()));

  (path, calls)
}

// A testbed stand-in whose every verb but `close-line` fails.
fn failing_testbed_at(dir: &Path) -> PathBuf {
  let path = dir.join("bmo-testbed-failing");

  testbed_stand_in(&path, "", "exit 1\n");

  path
}

// A shell command landing a commit of another close's on the remote's main, from its clone at `other`.
fn lands_elsewhere(other: &Path) -> String {
  format!(
    "git -C \"{0}\" -c user.name=tester -c user.email=tester commit -q --allow-empty -m 'Move main' && git -C \"{0}\" push -q origin HEAD:refs/heads/main",
    other.display()
  )
}

fn run_close(
  root: &Path,
  data_root: &Path,
  then_reason: &str,
  skip_suite: Option<&str>,
  testbed: &Path,
) -> Result<Vec<String>, String> {
  told_close(root, data_root, then_reason, skip_suite, testbed).0
}

// A close, with every standing it told in order.
fn told_close(
  root: &Path,
  data_root: &Path,
  then_reason: &str,
  skip_suite: Option<&str>,
  testbed: &Path,
) -> (Result<Vec<String>, String>, Vec<Standing>) {
  said_close(root, data_root, then_reason, skip_suite, testbed, quick(), &Mutex::default())
}

// A close by `clocks`, with every standing it told; every line it says of where it stands is kept in `said` as it
// says it. The hand is the close's own, the one no examination binds: a job's close, whose every commit the
// review permitted, is driven through the binary, where the record is what the service answered.
fn said_close(
  root: &Path,
  data_root: &Path,
  then_reason: &str,
  skip_suite: Option<&str>,
  testbed: &Path,
  clocks: Clocks,
  said: &Mutex<Vec<String>>,
) -> (Result<Vec<String>, String>, Vec<Standing>) {
  let told = RefCell::new(Vec::new());
  let steps = Steps {
    testbed,
    clocks,
    running: Running::default(),
    say: &|line| said.lock().expect("the lines").push(line.to_owned()),
  };
  let closed = close(
    root,
    data_root,
    &JobCloseArgs {
      then_reason: then_reason.to_owned(),
      skip_suite: skip_suite.map(str::to_owned),
    },
    &steps,
    &Closing::hand(),
    &|standing| told.borrow_mut().push(standing),
  );

  (closed, told.into_inner())
}

// A checkout whose first commit stands on its remote's main and is recorded live, and whose second is the job's
// own, not yet pushed.
struct Closable {
  repo: tempfile::TempDir,
  data: tempfile::TempDir,
  _deploy_root: tempfile::TempDir,
  remote: tempfile::TempDir,
  base: String,
  head: String,
}

fn closable() -> Closable {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let deploy_root = tempfile::tempdir().expect("a deploy root");

  init(repo.path());
  let base = commit(repo.path(), "one.md", "Add the first page");
  let remote = remote_for(repo.path());
  let head = commit(repo.path(), "two.md", "Add the second page");
  declare_deploy_root(repo.path(), deploy_root.path());
  record_at(deploy_root.path(), &base);

  Closable {
    repo,
    data,
    _deploy_root: deploy_root,
    remote,
    base,
    head,
  }
}

// A testbed silence of fifteen minutes, the close's own default, so the close's limit must rise past it.
#[test]
fn the_close_s_silence_stands_the_margin_above_a_declared_testbed_silence_and_at_its_own_without_one() {
  let repo = tempfile::tempdir().expect("a repository");
  let deploy_root = tempfile::tempdir().expect("a deploy root");

  assert_eq!(silence_for(repo.path()), SILENCE);
  declare_deploy_root(repo.path(), deploy_root.path());
  assert_eq!(silence_for(repo.path()), SILENCE);

  fs::write(
    repo.path().join("testbed.toml"),
    "testbed = 0\nname = \"the-test\"\n\n[test]\nsilence_seconds = 900\n",
  )
  .expect("the declaration");

  assert_eq!(silence_for(repo.path()), Duration::from_secs(900) + SILENCE_MARGIN);
  assert_eq!(Clocks::for_checkout(repo.path()).silence, Duration::from_secs(900) + SILENCE_MARGIN);
}

#[test]
fn the_deploy_record_is_read_under_the_root_the_checkout_declares() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let deploy_root = tempfile::tempdir().expect("a deploy root");
  let deployed = "d83a99f8da4953d32bb39541ac8658e9cdfb1753";

  declare_deploy_root(repo.path(), deploy_root.path());
  record_at(deploy_root.path(), deployed);

  assert_eq!(deployed_commit_of(repo.path(), data.path()), Ok(Some(deployed.to_owned())));
}

#[test]
fn no_deploy_record_names_no_live_commit() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let deploy_root = tempfile::tempdir().expect("a deploy root");

  declare_deploy_root(repo.path(), deploy_root.path());

  assert_eq!(deployed_commit_of(repo.path(), data.path()), Ok(None));
}

#[test]
fn a_record_file_that_does_not_read_is_refused() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let deploy_root = tempfile::tempdir().expect("a deploy root");

  declare_deploy_root(repo.path(), deploy_root.path());
  fs::write(deploy_root.path().join("deployed.json"), "not a record").expect("the record");

  let refused = deployed_commit_of(repo.path(), data.path()).expect_err("a broken record is refused");
  assert!(refused.contains("deployed.json"), "{refused}");
}

#[test]
fn a_checkout_with_no_declaration_reads_the_platform_s_record() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let deployed = "b0dd02ec3a4edabffb3c794b3d4e54eeffbe561b";

  fs::write(
    data.path().join("deployed.json"),
    format!(
      "{{\"commit\":\"{deployed}\",\"subject\":\"A deployment\",\"at\":\"2026-10-21T18:36:32.828Z\",\"backup\":\"\"}}"
    ),
  )
  .expect("the platform record");

  assert_eq!(deployed_commit_of(repo.path(), data.path()), Ok(Some(deployed.to_owned())));
}

#[test]
fn an_old_commit_before_the_deployed_one_is_not_read_as_the_job_s_own() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let deploy_root = tempfile::tempdir().expect("a deploy root");

  init(repo.path());
  let start = commit(repo.path(), "README.md", "Start the repository");
  commit(repo.path(), "old.md", &format!("Add the old page\n\nAs asked: {}", '가'));
  let deployed = commit(repo.path(), "one.md", "Add the first page");
  commit(repo.path(), "two.md", "Add the second page");
  declare_deploy_root(repo.path(), deploy_root.path());
  record_at(deploy_root.path(), &deployed);

  let base = deployed_commit_of(repo.path(), data.path())
    .expect("the record reads")
    .expect("the record names the deployed commit");
  assert_eq!(base, deployed);
  assert_eq!(commits_refusal(repo.path(), &base, "main").expect("reads"), None);

  let earlier = commits_refusal(repo.path(), &start, "main")
    .expect("reads")
    .expect("the old commit is read past that base");
  assert!(earlier.contains("Add the old page"), "{earlier}");
}

#[test]
fn a_close_reads_the_deploy_record_and_ends_clean_on_the_commit_it_names() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let deploy_root = tempfile::tempdir().expect("a deploy root");

  init(repo.path());
  let head = commit(repo.path(), "one.md", "Add the first page");
  declare_deploy_root(repo.path(), deploy_root.path());
  record_at(deploy_root.path(), &head);

  let (testbed, calls) = testbed_at(data.path());
  let (closed, told) = told_close(repo.path(), data.path(), "Land the first page", None, &testbed);
  let lines = closed.expect("clean");

  assert!(
    lines.iter().any(|line| line.contains("this commit is already what is deployed")),
    "{lines:?}"
  );
  assert!(!calls.exists(), "the close runs nothing on a commit already deployed");
  assert_eq!(told, vec![Standing::Off]);
}

// A record naming a repository under one of its two names is read under either: the close of the registered
// name carries the permission the other holds.
#[test]
fn a_record_s_entry_is_found_under_either_of_its_repository_s_names() {
  let record = vec![
    Close {
      repository: Some("web".to_owned()),
      phase: ClosePhase::Open,
      commit: Some("aaa1".to_owned()),
    },
    Close {
      repository: None,
      phase: ClosePhase::Testing,
      commit: None,
    },
  ];

  for asked in ["web", "bmo-web", "  bmo-web  "] {
    assert_eq!(
      entry_of(&record, asked).map(|entry| entry.commit.as_deref()),
      Some(Some("aaa1")),
      "{asked}"
    );
  }
  assert!(
    entry_of(&record, "chat").is_none(),
    "a repository the record names nothing of has no entry"
  );
  assert!(
    entry_of(&record, "bmo-").is_none(),
    "an entry naming no repository is no repository's entry"
  );
  assert_eq!(
    permission_refusal(Some(7), &record, "bmo-web", "aaa1", false),
    None,
    "the commit permitted under the old name is permitted to the close of the registered one"
  );
}

// The close's whole ending: the check over what changed since main, the job's commits pushed onto main, and the
// item told the commit waits there for the batch; no suite runs and no deployment is waited for.
#[test]
fn a_close_checks_since_main_merges_and_leaves_the_commit_waiting_for_the_batch() {
  let closable = closable();
  let (testbed, calls) = testbed_at(closable.data.path());
  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
  let lines = closed.expect("merged");
  let (base, head) = (&closable.base[..12], &closable.head[..12]);

  assert_eq!(
    lines[1..lines.len() - 1],
    [
      format!("merged: {head} Add the second page onto origin/main"),
      format!("checked: the static check passed over what changed since {base}"),
      format!("waiting for the batch deployment: {head} stands on origin/main"),
    ]
  );
  assert_eq!(main_of(closable.remote.path()), closable.head);
  assert_eq!(
    fs::read_to_string(calls).expect("the testbed stand-in's calls"),
    checked(closable.repo.path(), &closable.base),
    "the check over what changed since main, and nothing else"
  );
  assert_eq!(
    locks_asked(&testbed),
    ["let go".to_owned(), locks_of(&[(closable.repo.path(), &closable.base)])],
    "the consumers' locks are asked for once the line is let go, over what stood on main before the push"
  );
  assert_eq!(told, vec![Standing::Testing, Standing::WaitingBatch(closable.head.clone())]);
}

#[test]
fn a_close_runs_no_suite_and_reads_a_skip_reason_for_its_language_alone() {
  let closable = closable();
  let (testbed, calls) = testbed_at(closable.data.path());
  let lines = run_close(
    closable.repo.path(),
    closable.data.path(),
    "Land the second page",
    Some("the change reaches no test"),
    &testbed,
  )
  .expect("merged");

  assert!(
    lines
      .iter()
      .any(|line| line == "the suite is the deployment's: --skip-suite changes nothing"),
    "{lines:?}"
  );
  assert_eq!(
    fs::read_to_string(calls).expect("the testbed stand-in's calls"),
    checked(closable.repo.path(), &closable.base)
  );

  let refused = run_close(
    closable.repo.path(),
    closable.data.path(),
    "Land the second page",
    Some(&format!("no test {}", '가')),
    &testbed,
  )
  .expect_err("a skip reason with Hangul");

  assert!(refused.contains("--skip-suite holds Hangul"), "{refused}");
}

#[test]
fn a_close_whose_check_fails_tells_testing_takes_it_off_and_pushes_nothing() {
  let closable = closable();
  let testbed = failing_testbed_at(closable.data.path());
  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);

  assert_eq!(closed.expect_err("the check fails"), "the static check did not pass");
  assert_eq!(locks_asked(&testbed), Vec::<String>::new(), "nothing landed");
  assert_eq!(told, vec![Standing::Testing, Standing::GivenUp]);
  assert_eq!(held_lines(&testbed), Vec::<String>::new(), "a change that fails takes no line");
  assert_eq!(main_of(closable.remote.path()), closable.base);
}

// A failing check names its log where a reader on this machine opens it, and nothing lands.
#[test]
fn a_failing_check_names_its_log_as_a_path_this_machine_opens() {
  let closable = closable();
  let logs = closable.data.path().join("testbed");
  let kept = logs.join("check-failed.log");

  fs::create_dir_all(&logs).expect("the log folder");
  fs::write(&kept, "quick check: language: src/one.rs\n").expect("the log");

  let testbed = closable.data.path().join("bmo-testbed");

  testbed_stand_in(&testbed, "", "echo 'log: testbed/check-failed.log' >&2\nexit 1\n");

  let refused =
    run_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed)
      .expect_err("the check fails");

  assert!(
    refused.ends_with(&format!("logs: {}", kept.canonicalize().expect("the log stands").display())),
    "{refused}"
  );
  assert_eq!(main_of(closable.remote.path()), closable.base, "nothing is pushed");
}

// A log a check named as a path read from where it stands: the data root's own folder, the directory the check ran
// in, or the path as it stands where it is already absolute.
#[test]
fn a_log_a_check_named_by_a_relative_path_is_read_from_where_the_testbed_keeps_it() {
  let data = tempfile::tempdir().expect("a data root");
  let from = tempfile::tempdir().expect("a directory");
  let kept = data.path().join("testbed").join("check-the-test.log");

  fs::create_dir_all(data.path().join("testbed")).expect("the log folder");
  fs::write(&kept, "quick check: language\n").expect("the log");

  assert_eq!(
    local_log("testbed/check-the-test.log", data.path(), from.path()),
    kept.canonicalize().expect("a path")
  );
  assert_eq!(
    local_log("elsewhere/check.log", data.path(), from.path()),
    from.path().join("elsewhere/check.log"),
    "a log named from where the check ran is read from there"
  );
  assert_eq!(
    local_log("testbed/never-written.log", data.path(), from.path()),
    data.path().join("testbed/never-written.log"),
    "a log that does not stand is named by where it would be read from"
  );
  assert_eq!(
    local_log("/nowhere/check.log", data.path(), from.path()),
    Path::new("/nowhere/check.log")
  );
}

// The check runs before the close line is taken, its seats standing next, and the line holds the push alone.
#[test]
fn a_close_checks_outside_its_close_line_and_holds_it_to_push() {
  let closable = closable();
  let testbed = closable.data.path().join("bmo-testbed");
  let lines = closable.data.path().join("bmo-testbed.lines");

  testbed_stand_in(&testbed, "", "echo \"check next=$BMO_TESTBED_NEXT\" >> \"$0.lines\"\n");
  executable(
    &closable.remote.path().join("hooks").join("pre-receive"),
    &format!("#!/bin/sh\necho push >> \"{}\"\n", lines.display()),
  );

  run_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed)
    .expect("closed");

  assert_eq!(
    held_lines(&testbed),
    [
      "check next=1".to_owned(),
      format!("close-line --checkout {}", git(closable.repo.path(), &["rev-parse", "--show-toplevel"])),
      "push".to_owned(),
      "done".to_owned(),
      "let go".to_owned(),
    ]
  );
  assert_eq!(main_of(closable.remote.path()), closable.head);
}

// Another close lands while this one waits for its line: the line is let go, the commit is rebased onto that main
// and checked since it outside the line, and only then pushed.
#[test]
fn a_main_moved_while_the_close_waited_for_its_line_is_checked_again_outside_it() {
  let closable = closable();
  let other = other_clone(closable.remote.path());
  let testbed = closable.data.path().join("bmo-testbed");
  let calls = closable.data.path().join("testbed-calls");

  testbed_stand_in(
    &testbed,
    &format!("git -C \"{}\" push -q origin HEAD:refs/heads/main", other.path().display()),
    &format!("echo \"$@\" >> \"{}\"\necho check >> \"$0.lines\"\n", calls.display()),
  );

  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
  let lines = closed.expect("closed");
  let moved = git(other.path(), &["rev-parse", "HEAD"]);
  let rebased = git(closable.repo.path(), &["rev-parse", "HEAD"]);
  let held: Vec<String> = held_lines(&testbed)
    .into_iter()
    .map(|line| line.split(' ').next().unwrap_or_default().to_owned())
    .collect();

  assert_eq!(held, ["check", "close-line", "let", "check", "close-line", "done", "let"]);
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD^"]), moved);
  assert_eq!(main_of(closable.remote.path()), rebased);
  assert_eq!(
    fs::read_to_string(calls).expect("the checks"),
    checked(closable.repo.path(), &closable.base) + &checked(closable.repo.path(), &moved)
  );
  assert!(
    lines.contains(&format!(
      "rebased: HEAD moved from {} onto origin/main, and stands on {}",
      &closable.head[..12],
      &rebased[..12]
    )),
    "{lines:?}"
  );
  assert_eq!(told, vec![Standing::Testing, Standing::WaitingBatch(rebased)]);
}

// Main moves under each of three checks: the fourth check keeps the line, so the close lands.
#[test]
fn a_close_pushed_past_three_times_keeps_its_line_through_its_check() {
  let closable = closable();
  let other = other_clone(closable.remote.path());
  let testbed = closable.data.path().join("bmo-testbed");

  testbed_stand_in(
    &testbed,
    "",
    &format!(
      "echo check >> \"$0.lines\"\n[ \"$(grep -c '^check' \"$0.lines\")\" -gt 3 ] && exit 0\n{}\n",
      lands_elsewhere(other.path())
    ),
  );

  run_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed)
    .expect("closed");

  let held: Vec<String> = held_lines(&testbed)
    .into_iter()
    .map(|line| line.split(' ').next().unwrap_or_default().to_owned())
    .collect();

  assert_eq!(
    held,
    [
      "check",
      "close-line",
      "let",
      "check",
      "close-line",
      "let",
      "check",
      "close-line",
      "check",
      "done",
      "let"
    ]
  );
  assert_eq!(main_of(closable.remote.path()), git(closable.repo.path(), &["rev-parse", "HEAD"]));
}

// A commit made in the checkout while the close checks was never examined: the checked commit alone is pushed.
#[test]
fn a_commit_made_while_the_check_runs_is_not_pushed() {
  let closable = closable();
  let testbed = closable.data.path().join("bmo-testbed");

  testbed_stand_in(
    &testbed,
    "",
    &format!(
      "git -C \"{}\" commit -q --allow-empty -m 'Written late'\n",
      closable.repo.path().display()
    ),
  );

  run_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed)
    .expect("closed");

  assert_eq!(main_of(closable.remote.path()), closable.head);
}

// A rebase that stops on a conflict is aborted: the checkout stands as it was, nothing is checked or pushed, and
// the line is let go.
#[test]
fn a_rebase_that_conflicts_is_aborted_and_refuses_the_close_naming_the_path() {
  let closable = closable();
  let other = tempfile::tempdir().expect("another clone");

  git(other.path(), &["clone", "-q", &closable.remote.path().display().to_string(), "."]);
  fs::write(other.path().join("two.md"), "another second page\n").expect("the clashing page");
  git(other.path(), &["add", "two.md"]);
  git(
    other.path(),
    &["-c", "user.name=tester", "-c", "user.email=tester", "commit", "-q", "-m", "Clash"],
  );
  git(other.path(), &["push", "-q", "origin", "HEAD:refs/heads/main"]);

  let (testbed, calls) = testbed_at(closable.data.path());
  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
  let refused = closed.expect_err("the rebase conflicts");

  assert!(
    refused.starts_with("the rebase onto origin/main stopped on a conflict in two.md and was aborted"),
    "{refused}"
  );
  assert!(
    refused.ends_with("rebase by hand with git pull --rebase origin main, resolve it and close again")
  );
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD"]), closable.head);
  assert_eq!(git(closable.repo.path(), &["status", "--porcelain=v1", "--untracked-files=no"]), "");
  assert!(!calls.exists(), "nothing is checked");
  assert_eq!(told, vec![]);
  assert_eq!(held_lines(&testbed), Vec::<String>::new());
}

// A checkout holding uncommitted changes to tracked files is not rebased.
#[test]
fn a_checkout_with_uncommitted_changes_is_not_rebased_and_names_them() {
  let closable = closable();
  let other = other_clone(closable.remote.path());

  git(other.path(), &["push", "-q", "origin", "HEAD:refs/heads/main"]);
  fs::write(closable.repo.path().join("one.md"), "changed\n").expect("an uncommitted change");

  let (testbed, calls) = testbed_at(closable.data.path());
  let refused =
    run_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed)
      .expect_err("the checkout is not clean");

  assert_eq!(
    refused,
    "origin/main has moved on, and the checkout holds uncommitted changes to one.md, so it is not rebased; commit them or put them aside and close again"
  );
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD"]), closable.head);
  assert!(!calls.exists(), "nothing is checked");
}

// The harness gone before the line came: the testbed ends with 75, and the close is refused with what it said.
#[test]
fn a_close_whose_harness_is_gone_before_its_line_came_is_refused_with_what_the_testbed_said() {
  let closable = closable();
  let testbed = closable.data.path().join("bmo-testbed-gone");

  executable(
    &testbed,
    "#!/bin/sh\n[ \"$1\" = close-line ] || exit 0\necho 'close line: the harness is gone' >&2\nexit 75\n",
  );

  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);

  assert_eq!(
    closed.expect_err("no line"),
    "the harness this close runs in is gone before its close line came: close line: the harness is gone"
  );
  assert_eq!(told, vec![Standing::Testing, Standing::GivenUp]);
  assert_eq!(main_of(closable.remote.path()), closable.base);
}

// A push the remote refuses after the check: the item is not told the commit waits.
#[test]
fn a_push_main_refuses_after_the_check_ends_the_close_with_the_way_to_close_again() {
  let closable = closable();
  let (testbed, _calls) = testbed_at(closable.data.path());

  executable(&closable.remote.path().join("hooks").join("pre-receive"), "#!/bin/sh\nexit 1\n");

  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
  let refused = closed.expect_err("the push is refused");

  assert!(refused.starts_with("the push onto origin/main was refused: "), "{refused}");
  assert!(
    refused.ends_with("close again, and the close rebases onto it and checks it"),
    "{refused}"
  );
  assert_eq!(told, vec![Standing::Testing, Standing::GivenUp]);
  assert_eq!(main_of(closable.remote.path()), closable.base);
  assert!(
    !held_lines(&testbed).contains(&"done".to_owned()),
    "a close that pushed nothing keeps its place"
  );
}

#[test]
fn an_unpushed_commit_holding_hangul_is_refused_and_nothing_is_checked_or_pushed() {
  let closable = closable();
  let worded =
    commit(closable.repo.path(), "three.md", &format!("Add the third page\n\nAs asked: {}", '가'));
  let (testbed, calls) = testbed_at(closable.data.path());
  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the third page", None, &testbed);
  let refused = closed.expect_err("a message with Hangul");

  assert!(refused.contains(&format!("{} Add the third page", &worded[..12])), "{refused}");
  assert!(refused.contains("git rebase -i origin/main"), "{refused}");
  assert!(!calls.exists(), "a refused close runs nothing");
  assert_eq!(told, vec![]);
  assert_eq!(main_of(closable.remote.path()), closable.base);
}

#[test]
fn an_unpushed_commit_naming_a_co_author_is_refused_and_nothing_is_checked_or_pushed() {
  let closable = closable();
  let worded = commit(
    closable.repo.path(),
    "three.md",
    "Add the third page\n\nCo-authored-by: One <one@example.com>",
  );
  let (testbed, calls) = testbed_at(closable.data.path());
  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the third page", None, &testbed);
  let refused = closed.expect_err("a message naming a co-author");

  assert!(refused.contains("Co-Authored-By or a Generated with line"), "{refused}");
  assert!(refused.contains(&format!("{} Add the third page", &worded[..12])), "{refused}");
  assert!(!calls.exists(), "a refused close runs nothing");
  assert_eq!(told, vec![]);
  assert_eq!(main_of(closable.remote.path()), closable.base);
}

#[test]
fn a_generated_with_line_is_refused_and_the_word_inside_a_sentence_is_not() {
  let repo = tempfile::tempdir().expect("a repository");

  init(repo.path());
  let start = commit(repo.path(), "README.md", "Start the repository");
  commit(repo.path(), "one.md", "Add the first page\n\nThe table is generated with the script.");
  let clean = commit(repo.path(), "two.md", "Add the second page");
  assert_eq!(commits_refusal(repo.path(), &start, "main").expect("reads"), None);

  commit(
    repo.path(),
    "three.md",
    &format!("Add the third page\n\n{} Generated with a tool", '\u{1F916}'),
  );
  let refused = commits_refusal(repo.path(), &clean, "main")
    .expect("reads")
    .expect("a Generated with line is refused");
  assert!(refused.contains("Add the third page"), "{refused}");
}

#[test]
fn a_reason_holding_hangul_is_refused() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");
  let (testbed, calls) = testbed_at(data.path());
  let refused = run_close(repo.path(), data.path(), &format!("Land {}", '가'), None, &testbed)
    .expect_err("a reason with Hangul");

  assert!(refused.contains("--then holds Hangul"), "{refused}");
  assert!(!calls.exists(), "a refused close runs nothing");
}

#[test]
fn a_remote_that_cannot_be_read_refuses_the_close() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");

  init(repo.path());
  commit(repo.path(), "one.md", "Add the first page");

  let (testbed, calls) = testbed_at(data.path());
  let refused =
    run_close(repo.path(), data.path(), "Land the first page", None, &testbed).expect_err("no remote");

  assert!(refused.starts_with("the main of the remote origin could not be fetched: "), "{refused}");
  assert!(!calls.exists(), "a refused close runs nothing");
}

// A job that pushed its commit itself: nothing is pushed, and the range past the record's commit is checked.
#[test]
fn a_commit_already_on_main_is_checked_past_the_record_and_waits_for_the_batch() {
  let closable = closable();
  git(closable.repo.path(), &["push", "-q", "origin", "HEAD:refs/heads/main"]);

  let (testbed, calls) = testbed_at(closable.data.path());
  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
  let lines = closed.expect("waiting");
  let head = &closable.head[..12];

  assert!(lines.contains(&format!("merged: {head} already stands on origin/main")), "{lines:?}");
  assert!(
    lines.contains(&format!("waiting for the batch deployment: {head} stands on origin/main")),
    "{lines:?}"
  );
  assert_eq!(
    fs::read_to_string(calls).expect("the testbed stand-in's calls"),
    checked(closable.repo.path(), &closable.base)
  );
  assert!(held_lines(&testbed).is_empty(), "nothing to push takes no close line");
  assert_eq!(told, vec![Standing::Testing, Standing::WaitingBatch(closable.head.clone())]);
  assert_eq!(locks_asked(&testbed), Vec::<String>::new(), "this close pushed nothing");
}

#[test]
fn a_foreign_record_falls_back_to_the_job_s_own_base_for_a_commit_already_on_main() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");

  init(repo.path());
  commit(repo.path(), "one.md", "Add the first page");
  let head = commit(repo.path(), "two.md", "Add the second page");
  let _remote = remote_for(repo.path());
  platform_record_at(data.path(), FOREIGN);

  let (testbed, calls) = testbed_at(data.path());
  let lines = run_close(repo.path(), data.path(), "Land the second page", None, &testbed).expect("on main");
  let range = format!("the range is {}..{}", &head[..12], &head[..12]);

  assert!(
    lines.iter().any(|line| line.contains(&FOREIGN[..12]) && line.contains(&range)),
    "{lines:?}"
  );
  assert!(lines.iter().any(|line| line.starts_with("on main: ")), "{lines:?}");
  assert_eq!(
    fs::read_to_string(calls).expect("the testbed stand-in's calls"),
    checked(repo.path(), &head)
  );
}

#[test]
fn a_foreign_record_does_not_read_an_earlier_hangul_commit_as_the_job_s_own() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");

  init(repo.path());
  commit(repo.path(), "old.md", &format!("Add the old page\n\nAs asked: {}", '가'));
  commit(repo.path(), "one.md", "Add the first page");
  commit(repo.path(), "two.md", "Add the second page");
  let _remote = remote_for(repo.path());
  platform_record_at(data.path(), FOREIGN);

  let (testbed, _calls) = testbed_at(data.path());
  let lines = run_close(repo.path(), data.path(), "Land the second page", None, &testbed).expect("on main");

  assert!(lines.iter().any(|line| line.starts_with("on main: ")), "{lines:?}");
}

#[test]
fn a_record_commit_on_another_branch_is_not_taken_as_the_base() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");

  init(repo.path());
  let base = commit(repo.path(), "one.md", "Add the first page");
  commit(repo.path(), "two.md", "Add the second page");
  let _remote = remote_for(repo.path());
  git(repo.path(), &["checkout", "-q", "-b", "other", &base]);
  let elsewhere = commit(repo.path(), "other.md", "Add the other page");
  git(repo.path(), &["checkout", "-q", "main"]);
  platform_record_at(data.path(), &elsewhere);

  let (testbed, _calls) = testbed_at(data.path());
  let lines = run_close(repo.path(), data.path(), "Land the second page", None, &testbed).expect("on main");

  assert!(lines.iter().any(|line| line.starts_with("on main: ")), "{lines:?}");
  assert!(lines.iter().any(|line| line.contains(&elsewhere[..12])), "{lines:?}");
}

// The record is read only for a commit already on main: a job's unpushed commits are measured from main.
#[test]
fn an_unpushed_commit_is_merged_from_main_while_the_record_is_foreign() {
  let repo = tempfile::tempdir().expect("a repository");
  let data = tempfile::tempdir().expect("a data root");

  init(repo.path());
  let base = commit(repo.path(), "one.md", "Add the first page");
  let remote = remote_for(repo.path());
  let head = commit(repo.path(), "two.md", "Add the second page");
  platform_record_at(data.path(), FOREIGN);

  let (testbed, _calls) = testbed_at(data.path());
  let lines = run_close(repo.path(), data.path(), "Land the second page", None, &testbed).expect("merged");

  assert!(!lines.iter().any(|line| line.contains(&FOREIGN[..12])), "{lines:?}");
  assert!(
    lines.contains(&format!("checked: the static check passed over what changed since {}", &base[..12])),
    "{lines:?}"
  );
  assert_eq!(main_of(remote.path()), head);
}

// A repository with no deploy tree is never put live by a batch deployment: whether its declaration names no
// deployment (a base library), names one with no root (a deploy tree never declared) or stands absent (an index
// of other repositories), the close ends on main with nothing to wait for.
#[test]
fn a_close_in_a_repository_with_no_deploy_tree_ends_on_main() {
  for declaration in [
    Some("testbed = 0\nname = \"the-library\"\n"),
    Some("testbed = 0\nname = \"the-test\"\n\n[deploy]\nlink = \"deploy\"\n"),
    None,
  ] {
    let closable = closable();

    match declaration {
      Some(text) => fs::write(closable.repo.path().join("testbed.toml"), text).expect("the declaration"),
      None => fs::remove_file(closable.repo.path().join("testbed.toml")).expect("no declaration"),
    }

    let (testbed, _calls) = testbed_at(closable.data.path());
    let (closed, told) =
      told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
    let lines = closed.expect("on main");

    assert_eq!(
      lines.iter().rev().nth(1),
      Some(&format!(
        "on main: {} stands on origin/main, and this repository deploys nothing",
        &closable.head[..12]
      )),
      "{declaration:?}"
    );
    assert_eq!(told, vec![Standing::Testing, Standing::Off], "{declaration:?}");
    assert_eq!(main_of(closable.remote.path()), closable.head, "{declaration:?}");
  }
}

// A declaration that does not read leaves unknown whether the repository deploys, so the close is refused before
// anything is checked or pushed, naming the file.
#[test]
fn a_declaration_that_does_not_read_refuses_the_close_before_anything_is_checked() {
  let closable = closable();
  let declaration = closable.repo.path().join("testbed.toml");

  fs::write(&declaration, "testbed = 0\n[deploy\n").expect("the broken declaration");

  let (testbed, calls) = testbed_at(closable.data.path());
  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
  let refusal = closed.expect_err("refused");

  assert!(
    refusal.starts_with(&format!("{} does not read as a declaration", declaration.display())),
    "{refusal}"
  );
  assert!(!calls.exists(), "no check ran");
  assert_eq!(told, vec![]);
  assert_eq!(main_of(closable.remote.path()), closable.base);
}

#[test]
fn a_lock_update_that_does_not_pass_leaves_the_merge_standing_and_says_why() {
  let closable = closable();
  let (testbed, _calls) = testbed_at(closable.data.path());

  locks_then(&testbed, "echo 'locks: the-user: not pushed: refused'\nexit 1\n");

  let (closed, told) =
    told_close(closable.repo.path(), closable.data.path(), "Land the second page", None, &testbed);
  let lines = closed.expect("merged all the same");

  assert_eq!(
    lines[lines.len() - 2..],
    [
      "locks: the-user: not pushed: refused".to_owned(),
      "job-close: the update of consumers' locks did not pass; what this close pushed stays on main"
        .to_owned(),
    ]
  );
  assert_eq!(told, vec![Standing::Testing, Standing::WaitingBatch(closable.head.clone())]);
  assert_eq!(main_of(closable.remote.path()), closable.head);
}

// The call for the consumers' locks may run long, and a stop during it comes after the merge.
#[tokio::test]
async fn a_close_stopped_while_the_locks_are_brought_up_keeps_the_item_waiting() {
  let service = support::Service::start().await;
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      title: "stopped after its merge".to_owned(),
      goal: "close".to_owned(),
      queue_name: "todo".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect("the item")
    .id;
  let closable = closable();
  let tools = tempfile::tempdir().expect("a directory for the testbed stand-in");
  let (testbed, _calls) = testbed_at(tools.path());
  let pids = tools.path().join("stand-in-pids");
  let started = Started(pids.clone());
  let path = format!("{}:{}", tools.path().display(), std::env::var("PATH").unwrap_or_default());

  locks_then(&testbed, &format!("echo $$ >> \"{}\"\nexec sleep 600\n", pids.display()));
  service
    .supervisor()
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![CloseMove {
          repository: Some("the-test".to_owned()),
          phase: Some(ClosePhase::Open),
          commit: Some(closable.head.clone()),
        }],
      },
    )
    .await
    .expect("the permitted commit");

  let close = tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .args(["job", "close", "--then", "Land the second page", "--item", &item.to_string()])
    .current_dir(closable.repo.path())
    .env("BMO_JOB_URL", &service.url)
    .env("BMO_JOB_TOKEN", support::TOKEN)
    .env("BMO_TASK_LOCKED", "1")
    .env_remove("BMO_JOB_CHAT_TOKEN")
    .env_remove("BMO_JOB_CHAT_TOKEN_FILE")
    .env("BMO_DATA_DIR", closable.data.path())
    .env("PATH", path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .expect("the close runs");
  let mut looked = 0;

  while started.pids().is_empty() && looked < 3_000 {
    tokio::time::sleep(Duration::from_millis(10)).await;
    looked += 1;
  }
  assert!(!started.pids().is_empty(), "the locks were asked for");

  // SAFETY: a TERM to the close this test started.
  unsafe { libc::kill(close.id().expect("the close's process") as i32, libc::SIGTERM) };

  let output = tokio::time::timeout(Duration::from_secs(60), close.wait_with_output())
    .await
    .expect("the stopped close ends")
    .expect("its output");

  assert_eq!(output.status.code(), Some(130), "{}", String::from_utf8_lossy(&output.stderr));
  assert!(soon(|| started.all_gone()), "nothing of the call is left running");
  assert_eq!(
    client.item(item).await.expect("the item").close_record,
    vec![Close {
      repository: Some("the-test".to_owned()),
      phase: ClosePhase::WaitingBatch,
      commit: Some(closable.head.clone()),
    }]
  );
}

// The binary end to end: the item's standing written through a job service restart, the check run, the commit
// pushed onto main, and the close ending at once with the item waiting for the batch.
#[tokio::test]
async fn the_close_writes_its_standing_through_a_job_service_restart_and_ends_at_the_merge() {
  let service = support::Service::start().await;
  let client = service.client();
  let relay = support::Relay::before(&service.url).await;
  let item = client
    .create_item(&NewItem {
      title: "closed through a restart".to_owned(),
      goal: "close".to_owned(),
      queue_name: "todo".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect("the item")
    .id;
  let closable = closable();
  let tools = tempfile::tempdir().expect("a directory for the testbed stand-in");
  let (_, calls) = testbed_at(tools.path());
  let path = format!("{}:{}", tools.path().display(), std::env::var("PATH").unwrap_or_default());

  // The review permits the commit it examined before the close is asked for it, and the service is taken down
  // only once that stands.
  service
    .supervisor()
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![CloseMove {
          repository: Some("the-test".to_owned()),
          phase: Some(ClosePhase::Open),
          commit: Some(closable.head.clone()),
        }],
      },
    )
    .await
    .expect("the permitted commit");

  relay.go_down();

  let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"))
    .args(["job", "close", "--then", "Land the second page", "--item", &item.to_string()])
    .current_dir(closable.repo.path())
    .env("BMO_JOB_URL", &relay.url)
    .env("BMO_JOB_TOKEN", support::TOKEN)
    // The runner's mark: the close is a job's own, so it goes as the deployment's shared caller, which the
    // review binds, and not as a hand close.
    .env("BMO_TASK_LOCKED", "1")
    .env_remove("BMO_JOB_CHAT_TOKEN")
    .env_remove("BMO_JOB_CHAT_TOKEN_FILE")
    .env("BMO_DATA_DIR", closable.data.path())
    .env("PATH", path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .spawn()
    .expect("the close runs");

  relay.until_cut(3).await;
  assert!(!calls.exists(), "nothing is checked before the close's standing is written");
  relay.come_up();

  let output = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output())
    .await
    .expect("the close ends")
    .expect("its output");
  let (said, out) = (String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));
  let head = &closable.head[..12];

  assert_eq!(output.status.code(), Some(0), "{said}");
  assert!(said.contains("asking again"), "{said}");
  assert!(
    out.contains(&format!("waiting for the batch deployment: {head} stands on origin/main\n")),
    "{out}"
  );
  assert!(out.trim_end().ends_with("job-close: ended, exit 0"), "{out}");
  assert_eq!(
    fs::read_to_string(&calls).expect("the testbed's calls"),
    checked(closable.repo.path(), &closable.base)
  );
  assert_eq!(main_of(closable.remote.path()), closable.head);

  let standing = client.item(item).await.expect("the item").close_record;

  assert_eq!(
    standing,
    vec![Close {
      repository: Some("the-test".to_owned()),
      phase: ClosePhase::WaitingBatch,
      commit: Some(closable.head.clone()),
    }],
    "one entry per repository, at the commit that landed: {standing:?}"
  );

  let changes = client
    .events_page(&EventQuery {
      kinds: Some("item.changed".to_owned()),
      ..EventQuery::default()
    })
    .await
    .expect("the item's changes")
    .items;
  let phases: Vec<String> = changes
    .iter()
    .filter(|event| event.item_id() == Some(item))
    .filter_map(|event| {
      let stood = event.data.get("closeRecord")?.as_array()?.first()?.clone();

      stood.get("phase")?.as_str().map(str::to_owned)
    })
    .collect();

  assert_eq!(
    phases,
    ["open", "testing", "waiting-batch"],
    "the permission, the check and the merge are each told as the item changed"
  );
}

// A testbed stand-in whose check is `check`, a shell body run with the file the test keeps the stand-in's
// processes in as `$1`.
fn check_at(dir: &Path, check: &str) -> (PathBuf, Started) {
  let path = dir.join("bmo-testbed-check");
  let pids = dir.join("stand-in-pids");

  testbed_stand_in(
    &path,
    "",
    &format!(
      "[ \"$1\" = check ] || exit 0\nset -- \"{}\"\necho $$ >> \"$1\"\n{check}\n",
      pids.display()
    ),
  );

  (path, Started(pids))
}

// The processes a stand-in started, each written to a file of its own: killed when the test ends, whatever it
// came to.
pub(crate) struct Started(pub(crate) PathBuf);

impl Started {
  pub(crate) fn pids(&self) -> Vec<i32> {
    fs::read_to_string(&self.0)
      .unwrap_or_default()
      .split_whitespace()
      .filter_map(|pid| pid.parse().ok())
      .collect()
  }

  // Whether every one of them is gone: no longer listed, or ended and waiting only to be reaped.
  pub(crate) fn all_gone(&self) -> bool {
    self.pids().iter().all(|pid| {
      fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |stat| {
        stat.rsplit(')').next().and_then(|rest| rest.split_whitespace().next()) == Some("Z")
      })
    })
  }
}

impl Drop for Started {
  fn drop(&mut self) {
    for pid in self.pids() {
      // SAFETY: a KILL to a process this test's stand-in started.
      unsafe { libc::kill(pid, libc::SIGKILL) };
    }
  }
}

// Waits for `condition` a few seconds at most, looking every few milliseconds.
pub(crate) fn soon(condition: impl Fn() -> bool) -> bool {
  (0..500).any(|_| {
    let met = condition();
    if !met {
      std::thread::sleep(Duration::from_millis(10));
    }
    met
  })
}

// Waits for `condition` half a minute at most, looking every few milliseconds: a guard on a close running in
// another thread, never a wait.
fn seen(condition: impl Fn() -> bool) -> bool {
  (0..3_000).any(|_| {
    let met = condition();
    if !met {
      std::thread::sleep(Duration::from_millis(10));
    }
    met
  })
}

// Whether the close has said `line` of where its check stands.
fn has_said(said: &Mutex<Vec<String>>, line: impl Fn(&str) -> bool) -> bool {
  said.lock().expect("the lines").iter().any(|said| line(said))
}

#[test]
fn a_check_that_falls_silent_ends_the_close_with_its_last_line_what_ran_and_the_checkout_as_found() {
  let closable = closable();
  let (testbed, started) = check_at(
    closable.data.path(),
    "echo 'unit agency-checks started'\nsetsid sleep 600 &\necho $! >> \"$1\"\nsleep 600 &\necho $! >> \"$1\"\nwait",
  );
  let time = ByHand::new();
  let said = Mutex::default();
  let (heard, (closed, told)) = std::thread::scope(|scope| {
    let close = scope.spawn(|| {
      let (root, data) = (closable.repo.path(), closable.data.path());

      said_close(root, data, "Land the second page", None, &testbed, by_hand(&time), &said)
    });
    // Once the close has read the check's line and its three processes stand, the silence passes at once; it
    // passes whatever came, so the close always ends.
    let heard = seen(|| {
      started.pids().len() == 3 && has_said(&said, |line| line.ends_with(": unit agency-checks started"))
    });

    time.advance(TESTED_SILENCE);
    (heard, close.join().expect("the close ends"))
  });
  let why = closed.expect_err("a silent check refuses the close");

  assert!(heard, "the close read the check's line: {said:?}");
  assert!(why.starts_with("the static check wrote nothing for 5s and was ended"), "{why}");
  assert!(why.contains("its last line: unit agency-checks started"), "{why}");
  assert!(why.contains("still running: ") && why.contains("sleep 600"), "{why}");
  assert!(why.ends_with("the checkout stands as the close found it"), "{why}");
  assert_eq!(told, vec![Standing::Testing, Standing::GivenUp]);
  assert_eq!(main_of(closable.remote.path()), closable.base);
  assert_eq!(
    started.pids().len(),
    3,
    "the stand-in, its own process and the one in a session of its own"
  );
  assert!(soon(|| started.all_gone()), "nothing the check started is left running");
}

#[test]
fn a_check_whose_output_is_held_back_but_heard_runs_past_the_silence_and_says_where_it_stands() {
  let closable = closable();
  let named = closable.data.path().join("heard-file");
  let finish = closable.data.path().join("finish");
  // The check names the file it is handed to touch, writes nothing, and ends once the test lets it.
  let (testbed, _started) = check_at(
    closable.data.path(),
    &format!(
      "echo \"$BMO_TESTBED_HEARD\" > \"{named}.part\"\nmv \"{named}.part\" \"{named}\"\n\
       for i in $(seq 6000); do [ -e \"{finish}\" ] && break; sleep 0.01; done\n\
       [ -e \"{finish}\" ] || exit 1\necho 'check: ok'",
      named = named.display(),
      finish = finish.display()
    ),
  );
  let time = ByHand::new();
  let said = Mutex::default();
  let step = Duration::from_secs(2);
  let (ran_past, (closed, told)) = std::thread::scope(|scope| {
    let close = scope.spawn(|| {
      let (root, data) = (closable.repo.path(), closable.data.path());

      said_close(root, data, "Land the second page", None, &testbed, by_hand(&time), &said)
    });
    // Once the check has named its file and the close looks at the check, its time read from where the check
    // started, the check is touched at the start of each step and so heard through three steps of two seconds,
    // past the five-second silence; the close is then seen looking at it after the last.
    let ran_past = seen(|| named.exists() && has_said(&said, |_| true)) && {
      let heard = PathBuf::from(fs::read_to_string(&named).expect("the file named").trim());

      for _ in 0..3 {
        let touched = fs::File::options().write(true).open(&heard).expect("the heard file");
        touched.set_modified(time.wall()).expect("touched");
        time.advance(step);
      }
      seen(|| {
        has_said(&said, |line| {
          line == "job-close: the static check has run 6s; its output last moved 2s ago: nothing written"
        })
      })
    };

    fs::write(&finish, "").expect("the check let go");
    (ran_past, close.join().expect("the close ends"))
  });

  assert!(ran_past, "the close looked past the silence: {said:?}");
  closed.expect("a check that is heard is not ended");
  assert_eq!(told, vec![Standing::Testing, Standing::WaitingBatch(closable.head.clone())]);
}

#[test]
fn a_stop_ends_the_step_running_with_everything_under_it() {
  let dir = tempfile::tempdir().expect("a directory");
  let (testbed, started) = check_at(
    dir.path(),
    "setsid sleep 600 &\necho $! >> \"$1\"\nsleep 600 &\necho $! >> \"$1\"\nwait",
  );
  let running = Running::default();
  let held = running.clone();
  let mut command = Command::new(&testbed);
  command.arg("check");

  let step =
    std::thread::spawn(move || run_step_kept(command, "the static check", &quick(), &held, &|_| {}).0);

  assert!(soon(|| started.pids().len() == 3), "the stand-in started what it starts");

  let ended = running.take_down(&quick());
  let ended_pids: Vec<&str> = ended.iter().filter_map(|named| named.split(' ').next()).collect();

  for pid in started.pids() {
    assert!(ended_pids.contains(&pid.to_string().as_str()), "{pid} is named among {ended:?}");
  }
  assert_eq!(
    step.join().expect("the step ends"),
    Err(StepEnd::Failed("the static check did not pass".to_owned()))
  );
  assert!(soon(|| started.all_gone()), "nothing the step started is left running");
}

#[test]
fn a_stop_before_a_step_starts_keeps_it_from_starting() {
  let dir = tempfile::tempdir().expect("a directory");
  let (testbed, started) = check_at(dir.path(), "");
  let running = Running::default();
  let mut command = Command::new(&testbed);
  command.arg("check");

  assert_eq!(running.take_down(&quick()), Vec::<String>::new(), "no step was running");
  assert_eq!(
    run_step_kept(command, "the static check", &quick(), &running, &|_| {}).0,
    Err(StepEnd::Failed(
      "the static check could not be started: the close was told to stop".to_owned()
    ))
  );
  assert_eq!(started.pids(), Vec::<i32>::new(), "the stand-in never ran");
}

#[test]
fn a_short_command_past_its_clock_is_ended_and_read_as_failed() {
  let mut command = Command::new("sleep");
  command.arg("600");

  let failed = output_within(&mut command, Duration::from_millis(100)).expect_err("it runs past its clock");

  assert_eq!(failed.kind(), std::io::ErrorKind::TimedOut);
  assert_eq!(failed.to_string(), "it ran past 100ms and was ended");
}

#[tokio::test]
async fn a_standing_the_service_never_answers_is_given_up_once_its_clock_has_passed() {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a listener");
  let address = listener.local_addr().expect("its address");
  let silent = tokio::spawn(async move {
    let mut held = Vec::new();
    while let Ok((socket, _)) = listener.accept().await {
      held.push(socket);
    }
  });
  let client = bmo_job_client::JobClient::new(&format!("http://{address}"), "token").expect("a client");

  let written = keep_standings(
    &client,
    7,
    &[("web".to_owned(), Standing::Testing)],
    Duration::from_millis(300),
    std::future::pending(),
  )
  .await;

  silent.abort();
  assert_eq!(
    written,
    Err("item 7 was not written on: the job service gave no answer within 300ms".to_owned())
  );
}

// What a close of several repositories asks the item's record to become, in the order it asks.
fn waits(commit: &str) -> Standing {
  Standing::WaitingBatch(commit.to_owned())
}

#[test]
fn the_standings_of_a_close_become_one_record_move_per_repository_in_order() {
  let asked = moves_of(&[
    ("chat".to_owned(), Standing::Testing),
    ("web".to_owned(), Standing::Testing),
    ("chat".to_owned(), waits("aaa1")),
    ("web".to_owned(), waits("bbb2")),
  ]);

  assert_eq!(
    asked,
    vec![
      CloseMove {
        repository: Some("chat".to_owned()),
        phase: Some(ClosePhase::Testing),
        commit: None,
      },
      CloseMove {
        repository: Some("web".to_owned()),
        phase: Some(ClosePhase::Testing),
        commit: None,
      },
      CloseMove {
        repository: Some("chat".to_owned()),
        phase: Some(ClosePhase::WaitingBatch),
        commit: Some("aaa1".to_owned()),
      },
      CloseMove {
        repository: Some("web".to_owned()),
        phase: Some(ClosePhase::WaitingBatch),
        commit: Some("bbb2".to_owned()),
      },
    ]
  );
}

#[test]
fn a_close_that_ends_takes_its_repository_s_entry_back() {
  assert_eq!(
    moves_of(&[("web".to_owned(), Standing::Off)]),
    vec![CloseMove {
      repository: Some("web".to_owned()),
      phase: None,
      commit: None,
    }]
  );
}

// A permission naming one commit, as the item's record holds it.
pub(crate) fn open_at(repository: &str, commit: &str) -> Close {
  Close {
    repository: Some(repository.to_owned()),
    phase: ClosePhase::Open,
    commit: Some(commit.to_owned()),
  }
}

// The same permission while a close is under way with its checks.
pub(crate) fn testing_at(repository: &str, commit: &str) -> Close {
  Close {
    phase: ClosePhase::Testing,
    ..open_at(repository, commit)
  }
}

// A close whose process was killed leaves its entry at `testing`, which is no leave to merge what was written
// after the examined commit: the record refuses it, at that phase as at `open` (docs/api.md, 「Where its closes
// stand」).
#[test]
fn an_entry_left_testing_by_a_killed_close_permits_its_own_commit_only() {
  let job = Closing {
    item: Some(7),
    record: vec![testing_at("web", "aaa1")],
    hand: false,
  };

  assert_eq!(job.refused_at("web", "aaa1"), None, "the commit the examination passed");

  let refused = job.refused_at("web", "bbb2").expect("a commit written after it");

  assert!(refused.contains("aaa1"), "{refused}");
  assert!(refused.contains("bbb2"), "{refused}");
}

#[test]
fn a_head_the_record_does_not_permute_is_refused_before_the_close_reads_a_checkout() {
  let record = vec![open_at("web", "aaa1")];
  let job = Closing {
    item: Some(7),
    record: record.clone(),
    hand: false,
  };

  let refused = job.refused_at("web", "bbb2").expect("another commit");
  assert!(refused.contains("aaa1"), "{refused}");
  assert!(refused.contains("bbb2"), "{refused}");
  assert_eq!(job.refused_at("web", "aaa1"), None);
  assert!(job.refused_at("drive", "ccc3").expect("no permission").contains("item 7"));

  // The hand that examines the work permits itself, and a close with no item at all is refused for a job.
  assert_eq!(
    Closing {
      item: Some(7),
      record,
      hand: true,
    }
    .refused_at("drive", "ccc3"),
    None
  );
  assert!(
    Closing {
      item: None,
      record: vec![],
      hand: false,
    }
    .refusal()
    .is_some()
  );
  assert_eq!(Closing::hand().refusal(), None);
}

#[test]
fn a_checkout_declaring_no_name_goes_by_its_remote_s_name() {
  let repo = tempfile::tempdir().expect("a repository");
  let remotes = tempfile::tempdir().expect("a directory for the remote");
  let remote = remotes.path().join("drive.git");

  init(repo.path());
  git(remotes.path(), &["init", "-q", "--bare", "drive.git"]);
  git(repo.path(), &["remote", "add", "origin", &remote.display().to_string()]);

  assert_eq!(repository_of(repo.path()), "drive");

  declare_deploy_root(repo.path(), remotes.path());

  assert_eq!(repository_of(repo.path()), "the-test", "the declared name comes first");
}
