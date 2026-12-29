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

  closed(closable.repo.path(), closable.data.path(), &testbed, &Closing::hand()).expect("closed");

  assert_eq!(checks(&testbed), 2);
  assert_eq!(main_of(closable.remote.path()), closable.head);
  assert_eq!(git(closable.repo.path(), &["rev-parse", "HEAD"]), closable.head);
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
  let testbed = ahead.testbed(closable.data.path(), &format!("{}\nexit 1", ahead.lands()));

  closed(closable.repo.path(), closable.data.path(), &testbed, &Closing::hand())
    .expect_err("its own fault");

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
