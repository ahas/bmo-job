//! A close that checks on the commit of a close ahead of it (docs/cli.md, 「`bmo-job job close`」): what lands, what
//! is checked again, and what the checkout holds once the close ends.

use std::fs;
use std::path::{Path, PathBuf};

use bmo_job::close_watch::Running;
use bmo_job::job_close::{Closing, JobCloseArgs, Steps, close};

use crate::job_close::{
  Closable, closable, commit, executable, git, main_of, open_at, other_clone, quick, testbed_stand_in,
};

// The commit of a close ahead, in a clone of the remote of its own, adding `ahead.md`.
struct Ahead {
  clone: tempfile::TempDir,
  commit: String,
}

fn ahead_of(closable: &Closable) -> Ahead {
  let clone = other_clone(closable.remote.path());

  git(clone.path(), &["reset", "-q", "--hard", "origin/main"]);
  let commit = commit(clone.path(), "ahead.md", "Add the page ahead");

  Ahead { clone, commit }
}

impl Ahead {
  fn lands(&self) -> String {
    format!("git -C \"{}\" push -q origin HEAD:refs/heads/main", self.clone.path().display())
  }

  // A testbed whose `close-queue` first tells the close to stand on this commit, relays what the check writes to
  // `$0.relay`, answers `checked` with `held` and `aside` with `clear`, and tells the close to stand on main as it
  // stands again. Every check is counted in `$0.checks` and runs `check`.
  fn testbed(&self, dir: &Path, check: &str) -> PathBuf {
    let path = dir.join("bmo-testbed-ahead");
    let script = r#"#!/bin/sh
if [ "$1" = close-queue ]; then
  onto() { printf '{"onto":{"checkout":"%s","commit":%s,"from":%s,"alsoHolds":["the-test"]}}\n' "$root" "$1" "$2"; }
  root="$3"
  mkfifo "$0.relay"
  exec 3<>"$0.relay"
  cat <&3 &
  relay=$!
  onto '"COMMIT"' '"FROM"'
  aside=
  while IFS= read -r said; do
    case "$said" in
      '{"stands"'*) [ -z "$aside" ] || { aside=; onto null null; };;
      '{"checked"'*) echo '{"held":true}';;
      '{"aside"'*) aside=1; echo '{"clear":true}';;
      '{"ended"'*) printf '%s\n' "$said" >> "$0.ended";;
    esac
  done
  kill $relay
  exit 0
fi
[ "$1" = check ] || exit 0
echo check >> "$0.checks"
CHECK
"#
    .replace("COMMIT", &self.commit)
    .replace("FROM", &self.clone.path().display().to_string())
    .replace("CHECK", check);

    executable(&path, &script);
    path
  }
}

// What the check writes to tell the close that no close is ahead of it any more.
fn tells_main(root: &Path) -> String {
  format!(
    "printf '{{\"onto\":{{\"checkout\":\"{}\",\"commit\":null,\"from\":null,\"alsoHolds\":[]}}}}\\n' > \"$0.relay\"",
    root.display()
  )
}

fn checks(testbed: &Path) -> usize {
  fs::read_to_string(format!("{}.checks", testbed.display()))
    .unwrap_or_default()
    .lines()
    .count()
}

// How the close told its verb it ended: its outcome, then each round's verdict, what it stood over and the time
// its check answered.
fn told_ended(testbed: &Path) -> (String, Vec<(String, String, Option<i64>)>) {
  let said = fs::read_to_string(format!("{}.ended", testbed.display())).expect("an ended close");
  let said: serde_json::Value = serde_json::from_str(&said).expect("one line of JSON");
  let word = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
  let rounds = said["ended"]["rounds"]
    .as_array()
    .into_iter()
    .flatten()
    .map(|round| (word(&round["outcome"]), word(&round["onto"]), round["spentMs"].as_i64()))
    .collect();

  (word(&said["ended"]["outcome"]), rounds)
}

fn round(outcome: &str, onto: &str, spent: Option<i64>) -> (String, String, Option<i64>) {
  (outcome.to_owned(), onto.to_owned(), spent)
}

fn closed(root: &Path, data: &Path, testbed: &Path, closing: &Closing) -> Result<Vec<String>, String> {
  let args = JobCloseArgs {
    then_reason: "Land the second page".to_owned(),
    skip_suite: None,
  };
  let steps = Steps {
    testbed,
    clocks: quick(),
    running: Running::default(),
    say: &|_| {},
  };

  close(root, data, &args, &steps, closing, &|_| {})
}

// The permission a review gave for the job's own head.
fn permitted(head: &str) -> Closing {
  Closing {
    item: Some(1),
    record: vec![open_at("the-test", head)],
    hand: false,
  }
}

#[test]
fn a_close_ahead_that_lands_during_the_check_leaves_that_check_to_land_on_it() {
  let closable = closable();
  let ahead = ahead_of(&closable);
  let testbed = ahead.testbed(
    closable.data.path(),
    &format!("{}\n{}", ahead.lands(), tells_main(closable.repo.path())),
  );

  closed(closable.repo.path(), closable.data.path(), &testbed, &Closing::hand()).expect("closed");

  assert_eq!(checks(&testbed), 1);
  assert_eq!(main_of(closable.remote.path()), git(closable.repo.path(), &["rev-parse", "HEAD"]));
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD^"]), ahead.commit);
}

// Main never moves here, so the commit given up stands on it: it still reaches neither main nor the checkout.
#[test]
fn a_close_ahead_that_gives_up_ends_the_running_check_and_its_commit_is_left_out() {
  let closable = closable();
  let ahead = ahead_of(&closable);
  let testbed = ahead.testbed(
    closable.data.path(),
    &format!(
      "[ \"$(grep -c . \"$0.checks\")\" -gt 1 ] && exit 0\n{}\nexec sleep 30",
      tells_main(closable.repo.path())
    ),
  );

  let lines =
    closed(closable.repo.path(), closable.data.path(), &testbed, &Closing::hand()).expect("closed");

  assert_eq!(checks(&testbed), 2);
  assert_eq!(main_of(closable.remote.path()), closable.head);
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD"]), closable.head);
  assert!(lines.iter().any(|line| line.starts_with("times: 2 check(s) ")), "{lines:?}");
  assert_eq!(
    told_ended(&testbed),
    ("landed".to_owned(), vec![round("voided", "ahead", None), round("passed", "main", None)])
  );
}

#[test]
fn a_close_failing_over_a_close_ahead_that_gave_up_lands_once_it_has_left() {
  let closable = closable();
  let ahead = ahead_of(&closable);
  let testbed = ahead.testbed(
    closable.data.path(),
    &format!("[ ! -f \"{}/ahead.md\" ]", closable.repo.path().display()),
  );

  closed(closable.repo.path(), closable.data.path(), &testbed, &Closing::hand()).expect("closed");

  assert_eq!(checks(&testbed), 2);
  assert_eq!(main_of(closable.remote.path()), closable.head);
}

#[test]
fn a_close_failing_over_a_close_ahead_that_landed_is_refused_after_one_check() {
  let closable = closable();
  let ahead = ahead_of(&closable);
  let answer = r#"{"exitCode":1,"logPath":"","waitedMs":5,"spentMs":12,"testRunId":null}"#;
  let testbed = ahead.testbed(
    closable.data.path(),
    &format!("{}\necho 'the page is broken' >&2\necho '{answer}'\nexit 1", ahead.lands()),
  );

  let refused = closed(closable.repo.path(), closable.data.path(), &testbed, &Closing::hand())
    .expect_err("its own fault");

  assert_eq!(refused, "the static check did not pass; its last line: the page is broken");
  assert_eq!(told_ended(&testbed), ("refused".to_owned(), vec![round("failed", "ahead", Some(12))]));

  assert_eq!(checks(&testbed), 1);
  assert_eq!(main_of(closable.remote.path()), ahead.commit);
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD"]), closable.head);
}

// The copy taken during the check is the checkout as a killed close leaves it: on the commit of the close ahead.
#[test]
fn a_refused_or_killed_close_leaves_no_commit_of_another_and_closes_again_on_its_permission() {
  let closable = closable();
  let ahead = ahead_of(&closable);
  let killed = closable.data.path().join("killed");
  let testbed = ahead.testbed(
    closable.data.path(),
    &format!(
      "[ -e \"{killed}\" ] || cp -a \"{}\" \"{killed}\"\nexit 1",
      closable.repo.path().display(),
      killed = killed.display()
    ),
  );
  let permission = permitted(&closable.head);

  closed(closable.repo.path(), closable.data.path(), &testbed, &permission).expect_err("the check fails");

  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD"]), closable.head);
  assert_ne!(git(&killed, &["rev-parse", "HEAD"]), closable.head);
  assert_eq!(main_of(closable.remote.path()), closable.base);

  let passing = closable.data.path().join("bmo-testbed");

  testbed_stand_in(&passing, "", "exit 0\n");
  closed(&killed, closable.data.path(), &passing, &permission).expect("closed again");

  assert_eq!(main_of(closable.remote.path()), closable.head);
}

// A testbed whose `close-queue` tells the close to stand on main and writes the scope it was handed to `$0.scope`.
// It answers the `held`th `checked` and every later one with `held`; `check` runs `check`, `$0.relay` reaching the
// close.
fn passing_testbed(dir: &Path, held: u32, checked: &str, check: &str) -> PathBuf {
  let path = dir.join("bmo-testbed-passing");
  let script = r#"#!/bin/sh
if [ "$1" = close-queue ]; then
  echo "$BMO_TESTBED_SCOPE" > "$0.scope"
  mkfifo "$0.relay"
  exec 3<>"$0.relay"
  cat <&3 &
  relay=$!
  printf '{"onto":{"checkout":"%s","commit":null,"from":null,"alsoHolds":[]}}\n' "$3"
  said_checked=0
  while IFS= read -r said; do
    case "$said" in
      '{"checked"'*)
        said_checked=$((said_checked + 1))
        CHECKED
        [ "$said_checked" -lt HELD ] || echo '{"held":true}';;
      '{"ended"'*) printf '%s\n' "$said" >> "$0.ended";;
    esac
  done
  kill $relay
  exit 0
fi
[ "$1" = check ] || exit 0
echo "scope=$BMO_TESTBED_SCOPE" >> "$0.checks"
CHECK
"#
  .replace("HELD", &held.to_string())
  .replace("CHECKED", checked)
  .replace("CHECK\n", &format!("{check}\n"));

  executable(&path, &script);
  path
}

// What tells the close that one more of the closes that passed it has left, written to `to`.
fn tells_passed(root: &Path, to: &str) -> String {
  format!(
    "printf '{{\"onto\":{{\"checkout\":\"{}\",\"commit\":null,\"from\":null,\"alsoHolds\":[],\"passed\":1}}}}\\n'{to}",
    root.display()
  )
}

// The check would fail had it run on: the close lands only where it is ended.
#[test]
fn a_close_passed_during_its_check_on_main_ends_it_and_checks_on_the_new_main() {
  let closable = closable();
  let passer = ahead_of(&closable);
  let testbed = passing_testbed(
    closable.data.path(),
    1,
    ":",
    &format!(
      "[ \"$(grep -c . \"$0.checks\")\" -gt 1 ] && exit 0\n{}\n{}\nsleep 30\nexit 1",
      passer.lands(),
      tells_passed(closable.repo.path(), " > \"$0.relay\"")
    ),
  );

  closed(closable.repo.path(), closable.data.path(), &testbed, &permitted(&closable.head)).expect("closed");

  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD^"]), passer.commit);
  assert_eq!(main_of(closable.remote.path()), git(closable.repo.path(), &["rev-parse", "HEAD"]));
  assert_eq!(
    told_ended(&testbed),
    ("landed".to_owned(), vec![round("voided", "main", None), round("passed", "main", None)])
  );
  let scope = fs::read_to_string(format!("{}.scope", testbed.display())).expect("a scope");

  assert_eq!(scope, "item 1\n");
  // The check is handed no scope of the item's.
  assert!(
    !fs::read_to_string(format!("{}.checks", testbed.display()))
      .expect("checks")
      .contains("item 1")
  );
}

#[test]
fn a_close_passed_after_its_check_passed_does_not_land_on_that_pass() {
  let closable = closable();
  let passer = ahead_of(&closable);
  let testbed = passing_testbed(
    closable.data.path(),
    2,
    &format!(
      "[ \"$said_checked\" -gt 1 ] || {{ {} >&2; {}; }}",
      passer.lands(),
      tells_passed(closable.repo.path(), "")
    ),
    "",
  );

  closed(closable.repo.path(), closable.data.path(), &testbed, &Closing::hand()).expect("closed");

  assert_eq!(checks(&testbed), 2);
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD^"]), passer.commit);
  assert_eq!(main_of(closable.remote.path()), git(closable.repo.path(), &["rev-parse", "HEAD"]));
  assert_eq!(
    told_ended(&testbed),
    ("landed".to_owned(), vec![round("voided", "main", None), round("passed", "main", None)])
  );
}
