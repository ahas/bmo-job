//! A close of several checkouts (docs/cli.md, 「Several checkouts in one close」): every checkout read before
//! anything is checked, one check over them all through the testbed's check over several checkouts, the pushes
//! ordered by base libraries, and each repository's pair written as its push lands.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use bmo_job::close_watch::Running;
use bmo_job::job_close::{
  Checkouts, Closing, JobCloseArgs, Standing, Steps, checkout_roots, close_checkouts, moves_of,
  waiting_commits,
};
use bmo_job_client::{Close, CloseMove, ClosePhase, ClosesMove, NewItem};

use crate::job_close::{
  FOREIGN, Started, commit, executable, git, held_lines, init, main_of, open_at, quick, record_at,
  remote_for, soon, testbed_stand_in, testing_at,
};

// A checkout of the repository `name`: its first commit on its remote's main, and recorded live where it deploys;
// its second the job's own, not yet pushed. One that does not deploy declares a `[deploy]` naming no root, so it
// has no deploy tree.
struct Repo {
  repo: tempfile::TempDir,
  remote: tempfile::TempDir,
  _deploy_root: tempfile::TempDir,
  base: String,
  head: String,
}

fn repo(name: &str, deploys: bool, base_libraries: &[&str]) -> Repo {
  let repo = tempfile::tempdir().expect("a repository");
  let deploy_root = tempfile::tempdir().expect("a deploy root");

  init(repo.path());
  // The declaration is written first and committed with the first page, so the checkout stands clean against
  // its `HEAD` once the job's own commit is made: a close leaves a checkout with anything of its own
  // uncommitted out of every pass (docs/cli.md, 「Several checkouts in one close」).
  let deploy = if deploys {
    format!("\n[deploy]\nroot = \"{}\"\nlink = \"deploy\"\n", deploy_root.path().display())
  } else {
    "\n[deploy]\nlink = \"deploy\"\n".to_owned()
  };
  let libraries: Vec<String> = base_libraries.iter().map(|library| format!("\"{library}\"")).collect();

  fs::write(
    repo.path().join("testbed.toml"),
    format!(
      "testbed = 0\nname = \"{name}\"\n{deploy}\n[check]\nbase_libraries = [{}]\n",
      libraries.join(", ")
    ),
  )
  .expect("the declaration");
  git(repo.path(), &["add", "testbed.toml"]);
  git(
    repo.path(),
    &[
      "-c",
      "user.name=tester",
      "-c",
      "user.email=tester",
      "commit",
      "-q",
      "-m",
      "the declaration",
    ],
  );

  let base = commit(repo.path(), "one.md", &format!("Add the first page of {name}"));
  let remote = remote_for(repo.path());
  let head = commit(repo.path(), "two.md", &format!("Add the second page of {name}"));

  if deploys {
    record_at(deploy_root.path(), &base);
  }

  Repo {
    repo,
    remote,
    _deploy_root: deploy_root,
    base,
    head,
  }
}

// A testbed standing in for the live one's check over several checkouts, read as its usage reads it,
// `bmo-testbed check --checkout <PATH[@REV]>` given once for each checkout and never with `--since` or files: it
// writes the words it was asked with on a line, refuses any other words with 2 as its parser does, and a word
// naming no checkout or a since that is no ancestor of the checkout's HEAD with 2 as its check does, then runs
// `then`. A close's preparation passes without being written down: these tests watch the check the set makes, and
// `preparation_recorder_at` holds the stand-in that reads the preparation's own words.
fn set_testbed_at(dir: &Path, then: &str) -> (PathBuf, PathBuf) {
  let calls = dir.join("testbed-calls");
  let asked = dir.join("testbed-passed");
  let pass = dir.join("testbed-pass");
  let path = dir.join("bmo-testbed");

  testbed_stand_in(
    &path,
    "",
    &format!(
      r#"if [ "$1" = check ] && [ "$2" = quick ]; then
  exit 0
fi
if [ "$1" = passed ]; then
  echo "$@" >> "{asked}"
  [ -f "{pass}" ] || exit 1
  cat "{pass}"
  exit 0
fi
echo "$@" >> "{calls}"
[ "$1" = check ] || exit 2
shift
while [ $# -gt 0 ]; do
  case "$1" in
    --checkout)
      [ $# -ge 2 ] || {{ echo "error: a value is required for '--checkout <PATH[@REV]>'" >&2; exit 2; }}
      path="${{2%%@*}}"
      since="${{2#*@}}"
      git -C "$path" rev-parse --show-toplevel > /dev/null 2>&1 || {{ echo "check: $2 names no checkout" >&2; exit 2; }}
      if [ "$since" != "$2" ]; then
        git -C "$path" merge-base --is-ancestor "$since" HEAD || {{ echo "check: $2: no ancestor of HEAD" >&2; exit 2; }}
      fi
      shift 2;;
    *) echo "error: the argument '--checkout <PATH[@REV]>' cannot be used with '$1'" >&2; exit 2;;
  esac
done
{then}
"#,
      calls = calls.display(),
      asked = asked.display(),
      pass = pass.display(),
    ),
  );

  (path, calls)
}

// What a close reads back for every checkout it asks: the record answering `passed --check` with the
// checkouts a change check saw, each by its repository, its `HEAD` and the commit it read it since. A test
// writes this beside its stand-in to say what passed; with nothing written the record answers nothing.
fn pass_file(data: &Path) -> PathBuf {
  data.join("testbed-pass")
}

// One line of a pass: a checkout of `repository` read at `head` since `base`.
fn saw(repository: &str, head: &str, base: &str) -> String {
  format!("{{\"repository\":\"{repository}\",\"head\":\"{head}\",\"since\":\"{base}\"}}")
}

// A pass over the checkouts given, each read at its own `HEAD` since the commit its main stood on.
fn passed_over(checkouts: &[&Repo]) -> String {
  let seen: Vec<String> = checkouts.iter().map(|one| saw(&name_of(one), &one.head, &one.base)).collect();

  format!("{{\"set\":[{}]}}", seen.join(","))
}

// The repository name a checkout's declaration gives.
fn name_of(checkout: &Repo) -> String {
  let declared = fs::read_to_string(checkout.repo.path().join("testbed.toml")).expect("the declaration");

  declared
    .lines()
    .find_map(|line| line.strip_prefix("name = \"").and_then(|rest| rest.strip_suffix('"')))
    .expect("a name")
    .to_owned()
}

const PASSES: &str = "echo 'check: ok'";

// The words a close of several asks its one check with: the set's `--checkout` given again for each checkout, with
// the base it reads that checkout since.
fn set_of(checkouts: &[(&Repo, &str)]) -> String {
  let words: Vec<String> = checkouts
    .iter()
    .map(|(checkout, base)| format!("--checkout {}@{}", top(checkout), base))
    .collect();

  format!("check {}", words.join(" "))
}

// Every set of standings a close told, in order.
type Told = Vec<Vec<(String, Standing)>>;

// A close of the checkouts, run from `data` by the test's clocks, with every set of standings it told.
fn close_of(
  checkouts: &[&Repo],
  data: &Path,
  waiting: &BTreeMap<String, String>,
  testbed: &Path,
) -> (Result<Vec<String>, String>, Told) {
  said_close_of(checkouts, data, waiting, testbed, &Mutex::new(Vec::new()), &Closing::hand())
}

// A commit writing exactly the body given, so a test says the white space of a change itself.
fn commit_written(dir: &Path, file: &str, body: &str, message: &str) -> String {
  fs::write(dir.join(file), body).expect("the file");
  git(dir, &["add", file]);
  git(
    dir,
    &["-c", "user.name=tester", "-c", "user.email=tester", "commit", "-q", "-m", message],
  );

  git(dir, &["rev-parse", "HEAD"])
}

// The same close made as a job's own run, against the record its item holds (docs/api.md, 「Where its closes
// stand」).
fn job_close_of(
  checkouts: &[&Repo],
  data: &Path,
  waiting: &BTreeMap<String, String>,
  testbed: &Path,
  closing: &Closing,
) -> (Result<Vec<String>, String>, Told) {
  said_close_of(checkouts, data, waiting, testbed, &Mutex::new(Vec::new()), closing)
}

// The same close, keeping every line it said as it went in `said`: what it warns of is said, not returned.
fn said_close_of(
  checkouts: &[&Repo],
  data: &Path,
  waiting: &BTreeMap<String, String>,
  testbed: &Path,
  said: &Mutex<Vec<String>>,
  closing: &Closing,
) -> (Result<Vec<String>, String>, Told) {
  let paths: Vec<PathBuf> = checkouts.iter().map(|checkout| checkout.repo.path().to_owned()).collect();
  let roots = checkout_roots(data, &paths).expect("every path names a checkout");
  let told = RefCell::new(Vec::new());
  let steps = Steps {
    testbed,
    clocks: quick(),
    running: Running::default(),
    say: &|line| said.lock().expect("the lines").push(line.to_owned()),
  };
  let closed = close_checkouts(
    &Checkouts {
      from: data,
      roots: &roots,
      waiting,
    },
    data,
    &JobCloseArgs {
      then_reason: "Land the pages".to_owned(),
      skip_suite: None,
    },
    &steps,
    closing,
    &|standings| told.borrow_mut().push(standings.to_vec()),
  );

  (closed, told.into_inner())
}

// Where an item's record stands once every standing the close told is applied to it, and the commits it then
// waits on: the same entry per repository the service keeps, written again or taken back as the close moves it.
// One move of an item's record, naming a repository, a phase and the commit it stands at.
fn closed_at(repository: &str, phase: ClosePhase, commit: Option<&str>) -> CloseMove {
  CloseMove {
    repository: Some(repository.to_owned()),
    phase: Some(phase),
    commit: commit.map(str::to_owned),
  }
}

fn stood_after(told: &Told) -> Vec<Close> {
  let mut record: Vec<Close> = Vec::new();

  for standings in told {
    for asked in moves_of(standings) {
      record.retain(|entry| entry.repository != asked.repository);

      if let Some(phase) = asked.phase {
        record.push(Close {
          repository: asked.repository,
          phase,
          commit: asked.commit,
        });
      }
    }
  }

  record
}

fn waiting_after(told: &Told) -> BTreeMap<String, String> {
  waiting_commits(&stood_after(told))
}

fn top(checkout: &Repo) -> String {
  git(checkout.repo.path(), &["rev-parse", "--show-toplevel"])
}

// The line a close says where the item waits on repositories none of its checkouts is of, each with the short
// commit that waits.
fn unclosed(left: &[(&str, &str)]) -> String {
  let named: Vec<String> = left
    .iter()
    .map(|(repository, commit)| format!("{repository} (waiting on main at {})", &commit[..12]))
    .collect();

  format!(
    "job-close: warning \u{2014} the item's change is closed only in part; left unclosed: {}",
    named.join(", ")
  )
}

fn standing(repository: &str, standing: Standing) -> (String, Standing) {
  (repository.to_owned(), standing)
}

// The base library is given last and pushed first; the consumer waits for its batch, the base library has no
// deploy tree and ends on main.
#[test]
fn every_checkout_passing_is_pushed_base_library_first_and_each_pair_written() {
  let data = tempfile::tempdir().expect("a data root");
  let consumer = repo("the-consumer", true, &["the-base"]);
  let library = repo("the-base", false, &[]);
  let (testbed, calls) = set_testbed_at(data.path(), PASSES);
  let (closed, told) = close_of(&[&consumer, &library], data.path(), &BTreeMap::new(), &testbed);
  let lines = closed.expect("closed");
  let (consumer_head, library_head) = (&consumer.head[..12], &library.head[..12]);

  assert_eq!(
    fs::read_to_string(calls).expect("the stand-in's calls"),
    format!(
      "check --checkout {}@{} --checkout {}@{}\n",
      top(&consumer),
      consumer.base,
      top(&library),
      library.base
    ),
    "one check over both, each since its own main"
  );
  assert_eq!(
    held_lines(&testbed),
    [
      format!("close-line --checkout {} --checkout {}", top(&library), top(&consumer)),
      "let go".to_owned()
    ],
    "one hold over both lines, asked in push order"
  );
  assert_eq!(
    told,
    vec![
      vec![standing("the-base", Standing::Testing), standing("the-consumer", Standing::Testing)],
      vec![standing("the-base", Standing::Off), standing("the-consumer", Standing::Testing)],
      vec![
        standing("the-base", Standing::Off),
        standing("the-consumer", Standing::WaitingBatch(consumer.head.clone())),
      ],
    ],
    "the base library is pushed first, and every writing names the whole set in the order it goes live"
  );
  assert_eq!(
    waiting_after(&told),
    BTreeMap::from([("the-consumer".to_owned(), consumer.head.clone())])
  );
  assert_eq!(main_of(consumer.remote.path()), consumer.head);
  assert_eq!(main_of(library.remote.path()), library.head);
  assert_eq!(
    lines,
    [
      "job-close: Land the pages".to_owned(),
      format!("the-consumer: merged: {consumer_head} Add the second page of the-consumer onto origin/main"),
      format!(
        "the-consumer: checked: the static check passed over what changed since {}",
        &consumer.base[..12]
      ),
      format!("the-consumer: waiting for the batch deployment: {consumer_head} stands on origin/main"),
      format!("the-base: merged: {library_head} Add the second page of the-base onto origin/main"),
      format!(
        "the-base: checked: the static check passed over what changed since {}",
        &library.base[..12]
      ),
      format!(
        "the-base: on main: {library_head} stands on origin/main, and this repository deploys nothing"
      ),
    ]
  );
}

#[test]
fn every_standing_written_over_two_deploying_checkouts_names_the_whole_set_in_live_order() {
  let data = tempfile::tempdir().expect("a data root");
  let consumer = repo("the-consumer", true, &["the-base"]);
  let library = repo("the-base", true, &[]);
  let (testbed, _calls) = set_testbed_at(data.path(), PASSES);
  let (closed, told) = close_of(&[&consumer, &library], data.path(), &BTreeMap::new(), &testbed);

  closed.expect("closed");

  assert_eq!(
    told,
    vec![
      vec![standing("the-base", Standing::Testing), standing("the-consumer", Standing::Testing)],
      vec![
        standing("the-base", Standing::WaitingBatch(library.head.clone())),
        standing("the-consumer", Standing::Testing),
      ],
      vec![
        standing("the-base", Standing::WaitingBatch(library.head.clone())),
        standing("the-consumer", Standing::WaitingBatch(consumer.head.clone())),
      ],
    ],
    "the library lands first and every writing names both, so the record stands in the order the change goes live"
  );
  assert_eq!(
    waiting_after(&told),
    BTreeMap::from([
      ("the-base".to_owned(), library.head.clone()),
      ("the-consumer".to_owned(), consumer.head.clone()),
    ]),
    "both repositories wait, and the deploy queue reads them in that order"
  );
}

#[test]
fn a_check_that_fails_pushes_nothing_takes_the_pairs_off_and_names_the_failed_repository() {
  let data = tempfile::tempdir().expect("a data root");
  let consumer = repo("the-consumer", true, &["the-base"]);
  let library = repo("the-base", false, &[]);
  let (testbed, _calls) = set_testbed_at(
    data.path(),
    "echo 'the-consumer: cargo test: failed' >&2\necho 'check FAILED: the-consumer: cargo test' >&2\necho 'log: /nowhere' >&2\nexit 1",
  );
  let (closed, told) = close_of(&[&consumer, &library], data.path(), &BTreeMap::new(), &testbed);

  assert_eq!(
    closed.expect_err("the check fails"),
    "the combined check did not pass: check FAILED: the-consumer: cargo test; logs: /nowhere",
    "the log the check named is said as a path a reader opens"
  );
  assert_eq!(
    told,
    vec![
      vec![standing("the-base", Standing::Testing), standing("the-consumer", Standing::Testing)],
      vec![standing("the-base", Standing::GivenUp), standing("the-consumer", Standing::GivenUp)],
    ],
    "the record's order is the order the change goes live, so the base library stands first"
  );
  assert_eq!(main_of(consumer.remote.path()), consumer.base);
  assert_eq!(main_of(library.remote.path()), library.base);
}

// The first push lands and its pair stays; the second run reads that pair, leaves the first alone and checks and
// pushes the second alone.
#[test]
fn a_refused_second_push_leaves_the_first_on_main_and_a_second_run_closes_the_rest() {
  let data = tempfile::tempdir().expect("a data root");
  let web = repo("the-web", true, &[]);
  let api = repo("the-api", true, &[]);
  let hook = api.remote.path().join("hooks").join("pre-receive");
  let (testbed, calls) = set_testbed_at(data.path(), PASSES);

  executable(&hook, "#!/bin/sh\nexit 1\n");

  let (closed, told) = close_of(&[&web, &api], data.path(), &BTreeMap::new(), &testbed);
  let refused = closed.expect_err("the second push is refused");

  assert!(refused.starts_with("the-api: the push onto origin/main was refused: "), "{refused}");
  assert!(
    refused.contains(
      "; the-web stay on their main with their pairs; run the close again with the same --checkout list"
    ),
    "{refused}"
  );
  assert_eq!(main_of(web.remote.path()), web.head);
  assert_eq!(main_of(api.remote.path()), api.base);
  assert_eq!(
    told,
    vec![
      vec![standing("the-web", Standing::Testing), standing("the-api", Standing::Testing)],
      vec![
        standing("the-web", Standing::WaitingBatch(web.head.clone())),
        standing("the-api", Standing::Testing),
      ],
      vec![
        standing("the-web", Standing::WaitingBatch(web.head.clone())),
        standing("the-api", Standing::GivenUp),
      ],
    ],
    "every writing names both, so the record keeps the order the change goes live even where a push is refused"
  );

  let waiting = waiting_after(&told);

  assert_eq!(waiting, BTreeMap::from([("the-web".to_owned(), web.head.clone())]));
  fs::remove_file(&hook).expect("the hook taken away");

  let (closed, told) = close_of(&[&web, &api], data.path(), &waiting, &testbed);
  let lines = closed.expect("the rest closed");

  assert!(
    lines.contains(&format!("the-web: already waits on origin/main: {}", &web.head[..12])),
    "{lines:?}"
  );
  assert!(
    lines.contains(&format!(
      "the-api: waiting for the batch deployment: {} stands on origin/main",
      &api.head[..12]
    )),
    "{lines:?}"
  );
  assert_eq!(
    fs::read_to_string(calls).expect("the stand-in's calls").lines().nth(1),
    Some(format!("check --checkout {}@{}", top(&api), api.base).as_str()),
    "the second run checks the rest alone"
  );
  assert_eq!(
    told,
    vec![
      vec![standing("the-api", Standing::Testing)],
      vec![standing("the-api", Standing::WaitingBatch(api.head.clone()))],
    ]
  );
  assert_eq!(main_of(api.remote.path()), api.head);
  assert_eq!(main_of(web.remote.path()), web.head);
}

// Another close lands on one repository's main while this close waits for its lines: inside them that checkout is
// rebased onto it and checked since it, the other as it was.
#[test]
fn a_main_moved_while_the_lines_were_waited_for_is_rebased_onto_and_checked_since() {
  let data = tempfile::tempdir().expect("a data root");
  let web = repo("the-web", true, &[]);
  let api = repo("the-api", true, &[]);
  let other = tempfile::tempdir().expect("another clone");

  git(other.path(), &["clone", "-q", &api.remote.path().display().to_string(), "."]);
  commit(other.path(), "elsewhere.md", "Add a page from elsewhere");

  let calls = data.path().join("testbed-calls");
  let testbed = data.path().join("bmo-testbed");

  testbed_stand_in(
    &testbed,
    &format!("git -C \"{}\" push -q origin HEAD:refs/heads/main", other.path().display()),
    &format!(
      "if [ \"$1\" = check ] && [ \"$2\" = quick ]; then exit 0; fi\necho \"$@\" >> \"{}\"\n",
      calls.display()
    ),
  );

  let (closed, _) = close_of(&[&web, &api], data.path(), &BTreeMap::new(), &testbed);
  let lines = closed.expect("closed");
  let moved = git(other.path(), &["rev-parse", "HEAD"]);
  let rebased = git(api.repo.path(), &["rev-parse", "HEAD"]);

  assert_eq!(git(api.repo.path(), &["rev-parse", "HEAD^"]), moved);
  assert_eq!(main_of(api.remote.path()), rebased);
  assert_eq!(main_of(web.remote.path()), web.head);
  assert_eq!(
    fs::read_to_string(calls).expect("the check"),
    format!(
      "passed --check --commit {} --json\npassed --check --commit {} --json\ncheck --checkout {}@{} --checkout {}@{moved}\n",
      web.head,
      rebased,
      top(&web),
      web.base,
      top(&api)
    ),
    "each checkout's pass is read after its rebase, and the rebased one is asked at the commit it moved to"
  );
  assert!(
    lines.contains(&format!(
      "the-api: rebased: HEAD moved from {} onto origin/main, and stands on {}",
      &api.head[..12],
      &rebased[..12]
    )),
    "{lines:?}"
  );
}

// A rebase that conflicts in one checkout refuses the close naming that repository, and nothing is checked or
// pushed.
#[test]
fn a_rebase_that_conflicts_in_one_checkout_refuses_the_close_before_anything_is_checked() {
  let data = tempfile::tempdir().expect("a data root");
  let web = repo("the-web", true, &[]);
  let api = repo("the-api", true, &[]);
  let other = tempfile::tempdir().expect("another clone");

  git(other.path(), &["clone", "-q", &api.remote.path().display().to_string(), "."]);
  fs::write(other.path().join("two.md"), "another second page\n").expect("the clashing page");
  git(other.path(), &["add", "two.md"]);
  git(
    other.path(),
    &["-c", "user.name=tester", "-c", "user.email=tester", "commit", "-q", "-m", "Clash"],
  );
  git(other.path(), &["push", "-q", "origin", "HEAD:refs/heads/main"]);

  let (testbed, calls) = set_testbed_at(data.path(), PASSES);
  let (closed, told) = close_of(&[&web, &api], data.path(), &BTreeMap::new(), &testbed);
  let refused = closed.expect_err("the rebase conflicts");

  assert!(
    refused.starts_with("the-api: the rebase onto origin/main stopped on a conflict in two.md"),
    "{refused}"
  );
  assert_eq!(git(api.repo.path(), &["rev-parse", "HEAD"]), api.head);
  assert!(!calls.exists(), "nothing is checked");
  assert!(told.is_empty(), "no pair is written");
  assert_eq!(main_of(web.remote.path()), web.base);
  assert_eq!(held_lines(&testbed).last().map(String::as_str), Some("let go"));
}

#[test]
fn a_hangul_message_in_one_checkout_refuses_the_close_before_anything_is_checked() {
  let data = tempfile::tempdir().expect("a data root");
  let web = repo("the-web", true, &[]);
  let api = repo("the-api", true, &[]);
  let worded = commit(api.repo.path(), "three.md", &format!("Add the third page\n\nAs asked: {}", '가'));
  let (testbed, calls) = set_testbed_at(data.path(), PASSES);
  let (closed, told) = close_of(&[&web, &api], data.path(), &BTreeMap::new(), &testbed);
  let refused = closed.expect_err("a message with Hangul");

  assert!(
    refused.starts_with(&format!(
      "the-api: these commits hold Hangul, and what goes into git is English only: {} Add the third page",
      &worded[..12]
    )),
    "{refused}"
  );
  assert!(refused.contains("git rebase -i origin/main"), "{refused}");
  assert!(!calls.exists(), "a refused close checks nothing");
  assert!(told.is_empty(), "a refused close writes nothing on the item");
  assert_eq!(main_of(web.remote.path()), web.base);
  assert_eq!(main_of(api.remote.path()), api.base);
}

// A close that gave up after its clean rebase leaves the entry naming the commit from before it. The checkout
// stands at the same work over a main that has moved on, which is the work the examination passed, so the close
// goes on with it (docs/api.md, 「Where its closes stand」).
#[test]
fn a_rebase_of_the_examined_work_onto_a_moved_main_keeps_the_permission() {
  let data = tempfile::tempdir().expect("a data root");
  let api = repo("the-api", true, &[]);
  let other = tempfile::tempdir().expect("another clone");

  git(other.path(), &["clone", "-q", &api.remote.path().display().to_string(), "."]);
  commit(other.path(), "elsewhere.md", "Add a page from elsewhere");
  git(other.path(), &["push", "-q", "origin", "HEAD:refs/heads/main"]);

  let permitted = api.head.clone();
  git(api.repo.path(), &["fetch", "-q", "origin"]);
  git(api.repo.path(), &["rebase", "-q", "origin/main"]);
  let rebased = git(api.repo.path(), &["rev-parse", "HEAD"]);
  assert_ne!(rebased, permitted, "the rebase moved the commit");

  let (testbed, _calls) = set_testbed_at(data.path(), PASSES);
  let closing = Closing {
    item: Some(7),
    record: vec![open_at("the-api", &permitted)],
    hand: false,
  };

  let (closed, told) = job_close_of(&[&api], data.path(), &BTreeMap::new(), &testbed, &closing);

  closed.expect("the same work over a main that moved on is the work the examination passed");
  assert_eq!(main_of(api.remote.path()), rebased, "the rebased work landed");
  assert_eq!(waiting_after(&told).get("the-api"), Some(&rebased));
}

// Work that differs from the examined commit only in how its lines are indented is other work: git's own id of a
// patch is taken with the white space in the reading, so the id says what was written and not only what was said
// (docs/api.md, 「Where its closes stand」).
#[test]
fn work_differing_from_the_examined_commit_only_in_its_indentation_is_refused() {
  let data = tempfile::tempdir().expect("a data root");
  let api = repo("the-api", true, &[]);

  let permitted =
    commit_written(api.repo.path(), "parser.py", "def parse(line):\n  return line\n", "Parse a line");
  let head =
    commit_written(api.repo.path(), "parser.py", "def parse(line):\n   return line\n", "Move the line");
  assert_ne!(head, permitted, "the re-indented work is a commit of its own");

  let (testbed, calls) = set_testbed_at(data.path(), PASSES);
  let closing = Closing {
    item: Some(7),
    record: vec![open_at("the-api", &permitted)],
    hand: false,
  };

  let (closed, _told) = job_close_of(&[&api], data.path(), &BTreeMap::new(), &testbed, &closing);
  let refused = closed.expect_err("work indented after the examination is other work");

  assert!(refused.contains(&permitted), "{refused}");
  assert!(refused.contains(&head), "{refused}");
  assert!(!calls.exists(), "nothing is checked");
  assert_eq!(main_of(api.remote.path()), api.base, "nothing is pushed");
}

// A commit written after the examination is other work: the record stands at `testing` where a close died with
// its checks, and the close is refused before anything of it is checked or pushed.
#[test]
fn work_written_after_the_examination_is_refused_where_the_record_stands_testing() {
  let data = tempfile::tempdir().expect("a data root");
  let api = repo("the-api", true, &[]);
  let permitted = api.head.clone();
  commit(api.repo.path(), "late.md", "Add a late page");
  let head = git(api.repo.path(), &["rev-parse", "HEAD"]);

  let (testbed, calls) = set_testbed_at(data.path(), PASSES);
  let closing = Closing {
    item: Some(7),
    record: vec![testing_at("the-api", &permitted)],
    hand: false,
  };

  let (closed, _told) = job_close_of(&[&api], data.path(), &BTreeMap::new(), &testbed, &closing);
  let refused = closed.expect_err("the checkout holds work the examination never saw");

  assert!(refused.contains(&permitted), "{refused}");
  assert!(refused.contains(&head), "{refused}");
  assert!(!calls.exists(), "nothing is checked");
  assert_eq!(main_of(api.remote.path()), api.base, "nothing is pushed");
}

// The binary end to end over two checkouts and an item: the item's pair for one already waiting on main leaves
// that one out; a stop while the check runs ends it with everything under it and takes off the pair it wrote
// `testing` alone; run again, the close checks and pushes the rest and ends at the merge.
#[tokio::test]
async fn the_binary_closes_the_checkouts_the_item_does_not_name_as_waiting_and_a_stop_takes_off_what_it_tested()
 {
  let service = crate::support::Service::start().await;
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      title: "closed across checkouts".to_owned(),
      goal: "close".to_owned(),
      queue_name: "todo".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect("the item")
    .id;
  let data = tempfile::tempdir().expect("a data root");
  let tools = tempfile::tempdir().expect("a directory for the testbed stand-in");
  let web = repo("the-web", true, &[]);
  let api = repo("the-api", true, &[]);

  git(web.repo.path(), &["push", "-q", "origin", "HEAD:refs/heads/main"]);
  let hand = service.supervisor();

  // An earlier close, made by a hand no review binds, left the web's commit waiting on main; the review has
  // since permitted the api's commit, which is the only way a job's own close comes to merge anything.
  hand
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![closed_at("the-web", ClosePhase::WaitingBatch, Some(&web.head))],
      },
    )
    .await
    .expect("the earlier close's entry");
  hand
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![closed_at("the-api", ClosePhase::Open, Some(&api.head))],
      },
    )
    .await
    .expect("the permitted commit");

  let hold = tools.path().join("hold");
  let pids = tools.path().join("stand-in-pids");
  let started = Started(pids.clone());
  let (_, calls) = set_testbed_at(
    tools.path(),
    &format!(
      "echo $$ >> \"{}\"\nwhile [ -e \"{}\" ]; do sleep 0.05; done\necho 'check: ok'",
      pids.display(),
      hold.display()
    ),
  );
  let path = format!("{}:{}", tools.path().display(), std::env::var("PATH").unwrap_or_default());
  let close = || {
    tokio::process::Command::new(env!("CARGO_BIN_EXE_bmo-job"))
      .args(["job", "close", "--then", "Land the pages", "--item", &item.to_string()])
      .arg("--checkout")
      .arg(web.repo.path())
      .arg("--checkout")
      .arg(api.repo.path())
      .current_dir(data.path())
      .env("BMO_JOB_URL", &service.url)
      .env("BMO_JOB_TOKEN", crate::support::TOKEN)
      // The runner's mark: the close is a job's own, so the shared caller makes it and the review binds it.
      .env("BMO_TASK_LOCKED", "1")
      .env_remove("BMO_JOB_CHAT_TOKEN")
      .env_remove("BMO_JOB_CHAT_TOKEN_FILE")
      .env("BMO_DATA_DIR", data.path())
      .env("PATH", &path)
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .kill_on_drop(true)
      .spawn()
      .expect("the close runs")
  };

  fs::write(&hold, "").expect("the check held");

  let stopped = close();
  let mut looked = 0;

  while started.pids().is_empty() && looked < 3_000 {
    tokio::time::sleep(Duration::from_millis(10)).await;
    looked += 1;
  }
  assert!(!started.pids().is_empty(), "the check started");

  let tested = client.item(item).await.expect("the item").close_record;

  assert_eq!(
    tested,
    vec![
      Close {
        repository: Some("the-api".to_owned()),
        phase: ClosePhase::Testing,
        commit: Some(api.head.clone()),
      },
      Close {
        repository: Some("the-web".to_owned()),
        phase: ClosePhase::WaitingBatch,
        commit: Some(web.head.clone()),
      },
    ],
    "the checkout the close is at work on stands first, the one already waiting on main keeps its entry after \
     it: {tested:?}"
  );

  // SAFETY: a TERM to the close this test started.
  unsafe { libc::kill(stopped.id().expect("the close's process") as i32, libc::SIGTERM) };

  let output = tokio::time::timeout(Duration::from_secs(60), stopped.wait_with_output())
    .await
    .expect("the stopped close ends")
    .expect("its output");

  assert_eq!(output.status.code(), Some(130), "{}", String::from_utf8_lossy(&output.stderr));
  assert!(
    String::from_utf8_lossy(&output.stdout)
      .trim_end()
      .ends_with("job-close: ended, exit 130")
  );
  assert!(soon(|| started.all_gone()), "nothing the check started is left running");

  let after_stop = client.item(item).await.expect("the item").close_record;

  assert_eq!(
    after_stop,
    vec![
      // Given up before it merged: the permission the review gave stands, so the same commit closes again. It
      // keeps the first place, the one it was moved to `testing` in.
      Close {
        repository: Some("the-api".to_owned()),
        phase: ClosePhase::Open,
        commit: Some(api.head.clone()),
      },
      Close {
        repository: Some("the-web".to_owned()),
        phase: ClosePhase::WaitingBatch,
        commit: Some(web.head.clone()),
      },
    ],
    "{after_stop:?}"
  );
  assert_eq!(main_of(api.remote.path()), api.base);

  fs::remove_file(&hold).expect("the check let go");

  let output = tokio::time::timeout(Duration::from_secs(60), close().wait_with_output())
    .await
    .expect("the close ends")
    .expect("its output");
  let (said, out) = (String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));

  assert_eq!(output.status.code(), Some(0), "{said}");
  assert!(
    out.contains(&format!("the-web: already waits on origin/main: {}\n", &web.head[..12])),
    "{out}"
  );
  assert!(
    out.trim_end().ends_with(&format!(
      "the-api: waiting for the batch deployment: {} stands on origin/main\njob-close: ended, exit 0",
      &api.head[..12]
    )),
    "{out}"
  );
  assert_eq!(
    fs::read_to_string(&calls).expect("the stand-in's calls"),
    format!("check --checkout {0}@{1}\ncheck --checkout {0}@{1}\n", top(&api), api.base),
    "the checkout already waiting is never checked"
  );
  assert_eq!(main_of(api.remote.path()), api.head);
  assert_eq!(
    waiting_commits(&client.item(item).await.expect("the item").close_record),
    BTreeMap::from([("the-api".to_owned(), api.head.clone()), ("the-web".to_owned(), web.head.clone())])
  );
}

// Every checkout of the close stands where a passed change check read it, with nothing of its own moved:
// neither is prepared and neither is checked, and both are pushed on the strength of the pass, each saying so
// on a line of its own.
#[test]
fn a_checkout_the_record_says_already_passed_is_pushed_without_a_check_or_a_preparation() {
  let data = tempfile::tempdir().expect("a data root");
  let library = repo("the-base", false, &[]);
  let consumer = repo("the-consumer", true, &["the-base"]);
  let (testbed, calls) = recorder_testbed_at(data.path());

  fs::write(pass_file(data.path()), passed_over(&[&library, &consumer])).expect("the pass");

  let (closed, told) = close_of(&[&consumer, &library], data.path(), &BTreeMap::new(), &testbed);
  let lines = closed.expect("closed");

  assert_eq!(
    fs::read_to_string(calls).expect("nothing was asked of the testbed"),
    format!(
      "passed --check --commit {} --json (the-consumer)\npassed --check --commit {} --json (the-base)\n",
      consumer.head, library.head
    ),
    "a pass stands for both the preparation and the check"
  );
  assert!(
    lines.contains(&format!(
      "the-consumer: check skipped: the change check passed at {} since {} over 2 checkout(s), and nothing it read has moved since",
      &consumer.head[..12],
      &consumer.base[..12]
    )),
    "{lines:?}"
  );
  assert!(lines.iter().any(|line| line.starts_with("the-base: check skipped:")), "{lines:?}");
  assert!(!lines.iter().any(|line| line.contains("checked: the static check")), "{lines:?}");
  assert_eq!(main_of(consumer.remote.path()), consumer.head);
  assert_eq!(main_of(library.remote.path()), library.head);
  assert_eq!(
    waiting_after(&told),
    BTreeMap::from([("the-consumer".to_owned(), consumer.head.clone())])
  );
}

// A base library of a checkout moved since the pass: the pass says nothing of what the library holds now, so
// the library is checked and the checkout built on it is checked beside it.
#[test]
fn a_base_library_moved_since_a_pass_is_checked_and_its_consumer_with_it() {
  let data = tempfile::tempdir().expect("a data root");
  let library = repo("the-base", false, &[]);
  let consumer = repo("the-consumer", true, &["the-base"]);
  let (testbed, calls) = recorder_testbed_at(data.path());
  let seen = format!(
    "{{\"set\":[{},{}]}}",
    saw("the-consumer", &consumer.head, &consumer.base),
    saw("the-base", FOREIGN, &library.base)
  );

  fs::write(pass_file(data.path()), seen).expect("the pass");

  let (closed, _told) = close_of(&[&consumer, &library], data.path(), &BTreeMap::new(), &testbed);

  closed.expect("closed");
  assert_eq!(
    fs::read_to_string(calls).expect("the asks"),
    format!(
      "passed --check --commit {} --json (the-consumer)\npassed --check --commit {} --json (the-base)\ncheck quick --all --since {} (the-base)\ncheck quick --all --since {} (the-consumer)\n{}\n",
      consumer.head,
      library.head,
      library.base,
      consumer.base,
      set_of(&[(&consumer, &consumer.base), (&library, &library.base)])
    ),
    "a library read at another commit leaves both checkouts owing their check"
  );
}

// One checkout holds a new file of its own: the pass read another tree, so that checkout is prepared and
// checked, while the other, standing as its pass read it, is not.
#[test]
fn a_checkout_holding_anything_of_its_own_owes_its_check_though_the_record_holds_a_pass() {
  let data = tempfile::tempdir().expect("a data root");
  let library = repo("the-base", false, &[]);
  let consumer = repo("the-consumer", true, &["the-base"]);
  let (testbed, calls) = recorder_testbed_at(data.path());

  fs::write(pass_file(data.path()), passed_over(&[&library, &consumer])).expect("the pass");
  fs::write(consumer.repo.path().join("spare.md"), "a page left uncommitted\n").expect("the file");

  let (closed, _told) = close_of(&[&consumer, &library], data.path(), &BTreeMap::new(), &testbed);
  let lines = closed.expect("closed");

  let asked = format!(
    "passed --check --commit {} --json (the-consumer)\npassed --check --commit {} --json (the-base)\ncheck quick --all --since {} (the-consumer)\ncheck --checkout {}@{}\n",
    consumer.head,
    library.head,
    consumer.base,
    top(&consumer),
    consumer.base
  );

  assert_eq!(
    fs::read_to_string(calls).expect("the asks"),
    asked,
    "only the checkout that moved owes its check"
  );
  assert!(
    lines.contains(&format!(
      "the-consumer: checked: the static check passed over what changed since {}",
      &consumer.base[..12]
    )),
    "{lines:?}"
  );
  assert!(lines.iter().any(|line| line.starts_with("the-base: check skipped:")), "{lines:?}");
}

// A testbed stand-in that writes every verb it is asked with on a line, naming the checkout a verb ran in by the
// repository its declaration gives, and passes: it reads the preparation's own words as well as the set's check.
fn recorder_testbed_at(dir: &Path) -> (PathBuf, PathBuf) {
  let calls = dir.join("testbed-calls");
  let path = dir.join("bmo-testbed-recorded");

  testbed_stand_in(
    &path,
    "",
    &format!(
      "name=$(grep '^name = ' testbed.toml 2>/dev/null | cut -d'\"' -f2)\nif [ \"$1\" = passed ]; then\n  echo \"$* ($name)\" >> \"{}\"\n  [ -f \"{}\" ] || exit 1\n  cat \"{}\"\n  exit 0\nfi\nif [ -n \"$name\" ]; then echo \"$* ($name)\" >> \"{}\"; else echo \"$*\" >> \"{}\"; fi\nexit 0\n",
      calls.display(),
      pass_file(dir).display(),
      pass_file(dir).display(),
      calls.display(),
      calls.display()
    ),
  );

  (path, calls)
}

// Every checkout of a close prepares its own whole branch, since its own base, in its own checkout, and the set
// still runs its one check over them all.
#[test]
fn a_close_of_several_checkouts_prepares_each_branch_whole_before_the_one_check() {
  let data = tempfile::tempdir().expect("a data root");
  let consumer = repo("the-consumer", true, &["the-base"]);
  let library = repo("the-base", false, &[]);
  let (testbed, calls) = recorder_testbed_at(data.path());
  let (closed, _told) = close_of(&[&consumer, &library], data.path(), &BTreeMap::new(), &testbed);

  closed.expect("closed");
  let said: Vec<String> = fs::read_to_string(calls)
    .expect("the stand-in's calls")
    .lines()
    .map(str::to_owned)
    .collect();

  assert_eq!(
    said,
    [
      format!("passed --check --commit {} --json (the-consumer)", consumer.head),
      format!("passed --check --commit {} --json (the-base)", library.head),
      format!("check quick --all --since {} (the-base)", library.base),
      format!("check quick --all --since {} (the-consumer)", consumer.base),
      set_of(&[(&consumer, &consumer.base), (&library, &library.base)]),
    ],
    "each checkout's pass read first, then each prepared in turn in push order, then the one check over them all"
  );
  assert_eq!(main_of(consumer.remote.path()), consumer.head);
  assert_eq!(main_of(library.remote.path()), library.head);
}

// A close given part of the item's change: the item still waits on a commit in a repository no `--checkout` named,
// the close says what it leaves unclosed, and closes what it was given.
#[test]
fn a_close_given_part_of_the_item_s_change_warns_naming_what_is_left_unclosed() {
  let data = tempfile::tempdir().expect("a data root");
  let web = repo("the-web", true, &[]);
  let api = repo("the-api", true, &[]);
  let (testbed, calls) = set_testbed_at(data.path(), PASSES);
  let waiting = BTreeMap::from([
    ("the-web".to_owned(), web.head.clone()),
    ("the-elsewhere".to_owned(), FOREIGN.to_owned()),
  ]);
  let said = Mutex::new(Vec::new());

  let (closed, _told) = said_close_of(&[&api], data.path(), &waiting, &testbed, &said, &Closing::hand());
  closed.expect("the checkout it was given is closed");
  let said = said.lock().expect("the lines").clone();

  assert_eq!(
    said.iter().filter(|line| line.starts_with("job-close: warning")).collect::<Vec<_>>(),
    vec![&unclosed(&[("the-elsewhere", FOREIGN), ("the-web", &web.head)])],
    "what the item waits on outside these checkouts is named, and nothing else: {said:?}"
  );
  assert_eq!(main_of(api.remote.path()), api.head);
  assert_eq!(
    main_of(web.remote.path()),
    web.base,
    "a checkout no --checkout named is left as it stands"
  );

  // Given every repository the item waits on, the close warns of nothing.
  let (testbed, _) = set_testbed_at(data.path(), PASSES);
  let covered = BTreeMap::from([("the-api".to_owned(), api.head.clone())]);
  let said = Mutex::new(Vec::new());
  let (closed, _told) =
    said_close_of(&[&web, &api], data.path(), &covered, &testbed, &said, &Closing::hand());

  closed.expect("both closed");
  assert!(
    !said.lock().expect("the lines").iter().any(|line| line.contains("left unclosed")),
    "nothing is left unclosed when every waiting repository is given",
  );
  assert_eq!(main_of(web.remote.path()), web.head);
  assert_eq!(
    fs::read_to_string(&calls).expect("the first close's check").lines().next(),
    Some(format!("check --checkout {}@{}", top(&api), api.base).as_str()),
    "the first close ran its one check over the checkout it was given alone"
  );
}

// A close run again where the item names the waiting commit under the other of its repository's two names: the
// commit is read as this checkout's own, it ended already closed, and the close says nothing of it left unclosed.
#[test]
fn a_waiting_commit_written_under_the_other_name_of_its_repository_is_found() {
  let data = tempfile::tempdir().expect("a data root");
  let consumer = repo("bmo-the-consumer", true, &[]);
  let (testbed, _) = set_testbed_at(data.path(), PASSES);

  let (closed, _told) = close_of(&[&consumer], data.path(), &BTreeMap::new(), &testbed);
  closed.expect("the checkout is closed once");
  assert_eq!(main_of(consumer.remote.path()), consumer.head);

  let waiting = BTreeMap::from([("the-consumer".to_owned(), consumer.head.clone())]);
  let (testbed, _) = set_testbed_at(data.path(), PASSES);
  let said = Mutex::new(Vec::new());
  let (closed, _told) =
    said_close_of(&[&consumer], data.path(), &waiting, &testbed, &said, &Closing::hand());

  let lines = closed.expect("the same checkout closed again");
  assert!(
    lines.iter().any(|line| line.starts_with("bmo-the-consumer: already waits on")),
    "the commit the item names under the old name is read as this checkout's own: {lines:?}"
  );
  assert!(
    !said.lock().expect("the lines").iter().any(|line| line.contains("left unclosed")),
    "the repository is covered by the close, whatever name its record was written under",
  );
}
