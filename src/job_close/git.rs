//! The checkout as git answers it: the range a close covers, the remote's main, and whether two commits carry the
//! same changes.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::declaration::declaration;
use crate::close_watch::output_within;

/// How long a local `git` call may run before it is ended and read as failed.
pub const COMMAND_WITHIN: Duration = Duration::from_secs(60);

/// How long a `git` call that reaches the remote, the fetch and the push, may run before it is ended and read as
/// failed.
pub const REMOTE_WITHIN: Duration = Duration::from_secs(5 * 60);

/// Whether two commits carry the same changes over the main they land on, by the id git gives a patch's content:
/// a branch rebased onto a main that moved on reads as the same work, and a commit written after the examination
/// does not. Where git cannot be read, or either commit carries no changes of its own, they are not the same.
pub(super) fn same_changes(root: &Path, main: &str, permitted: &str, head: &str) -> bool {
  let (one, other) = (changes_over(root, main, permitted), changes_over(root, main, head));

  one.is_some() && one == other
}

/// The changes `commit` carries over the main it will land on, by their patch id.
fn changes_over(root: &Path, main: &str, commit: &str) -> Option<String> {
  patch_id(&git(root, &["diff", &format!("{main}...{commit}")]).ok()?)
}

/// The id git gives the changes of a patch, read as they are written: its line numbers are left out of the
/// reading, so work rebased onto a main that moved on keeps its id, while its white space is kept in it, so work
/// that differs from the examined patch only in how it is indented is other work, not the same change.
fn patch_id(patch: &str) -> Option<String> {
  let mut child = Command::new("git")
    .args(["patch-id", "--verbatim"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .ok()?;
  let held = child.stdin.as_mut()?;

  held.write_all(patch.as_bytes()).ok()?;
  drop(child.stdin.take()?);

  String::from_utf8(child.wait_with_output().ok()?.stdout)
    .ok()?
    .split_whitespace()
    .next()
    .map(str::to_owned)
}

/// The repository a close in the checkout at `root` writes its labels for: the name its testbed declaration
/// gives, else the last part of the address of the remote its main is fetched from, without `.git`, else the
/// checkout's directory name.
pub fn repository_of(root: &Path) -> String {
  declaration(root)
    .and_then(|declaration| declaration.name)
    .filter(|name| !name.trim().is_empty())
    .or_else(|| {
      let address = git(root, &["remote", "get-url", &followed_remote(root)]).ok()?;
      let last = Path::new(address.trim_end_matches('/')).file_name()?.to_string_lossy().into_owned();
      let name = last.strip_suffix(".git").unwrap_or(&last);

      (!name.is_empty()).then(|| name.to_owned())
    })
    .unwrap_or_else(|| {
      root
        .file_name()
        .map_or_else(|| "checkout".to_owned(), |name| name.to_string_lossy().into_owned())
    })
}

/// A commit of the job's own: its short key and subject for a refusal and for what the close says it merged, and
/// its whole message for the language the repository keeps.
pub(super) struct OwnCommit {
  pub(super) short: String,
  pub(super) subject: String,
  pub(super) text: String,
}

// The remote's main a close lands on: the remote the checkout's branch follows, else `origin`, and its `main`,
// else its `master`, with the commit it stands at once fetched.
pub(super) struct Main {
  remote: String,
  branch: String,
  pub(super) tip: String,
}

impl Main {
  pub(super) fn name(&self) -> String {
    format!("{}/{}", self.remote, self.branch)
  }

  // The command that rebases a branch onto main by hand.
  pub(super) fn bring_up(&self) -> String {
    format!("git pull --rebase {} {}", self.remote, self.branch)
  }
}

// The range of a job whose commits already stand on main: past the commit the deployment records as live, where
// this repository holds it under HEAD, else past the job's own base, said in one line.
pub(super) fn range_on_main(
  root: &Path,
  deployed: Option<&str>,
  head: &str,
  lines: &mut Vec<String>,
) -> Result<String, String> {
  match deployed {
    Some(commit) if is_ancestor(root, commit, head) => Ok(commit.to_owned()),
    record => {
      let base = job_base(root).ok_or_else(|| no_range_refusal(root, record))?;
      let short = short_of(head);

      lines.push(match record {
        Some(commit) => format!(
          "the deployment record's {} is not in this repository or not an ancestor of HEAD; the range is {}..{}",
          short_of(commit),
          short_of(&base),
          short
        ),
        None => format!(
          "no deployment record names the live commit; the range is {}..{}",
          short_of(&base),
          short
        ),
      });

      Ok(base)
    }
  }
}

// The remote's main, fetched, so whether HEAD stands on it, or it under HEAD, is read against what the remote holds
// now: its `main`, else its `master`.
pub(super) fn fetched_main(root: &Path) -> Result<Main, String> {
  let remote = followed_remote(root);
  let mut failed = Vec::new();

  for branch in ["main", "master"] {
    match remote_git(root, &["fetch", "--quiet", &remote, &format!("refs/heads/{branch}")]) {
      Ok(_) => {
        let tip = git(root, &["rev-parse", "FETCH_HEAD"])
          .map_err(|why| format!("{remote}/{branch} was fetched but could not be read: {why}"))?;

        return Ok(Main {
          remote,
          branch: branch.to_owned(),
          tip,
        });
      }
      Err(why) => failed.push(why),
    }
  }

  Err(format!(
    "the main of the remote {remote} could not be fetched: {}",
    failed.first().map_or("", String::as_str)
  ))
}

// The remote the checkout's branch follows, else `origin`.
fn followed_remote(root: &Path) -> String {
  git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
    .ok()
    .and_then(|branch| git(root, &["config", "--get", &format!("branch.{branch}.remote")]).ok())
    .filter(|remote| !remote.is_empty() && remote != ".")
    .unwrap_or_else(|| "origin".to_owned())
}

// The commit of a close ahead brought into the checkout at `root` from the checkout `from` of that close, where
// the two share no store of objects.
pub(super) fn fetch_commit(root: &Path, from: Option<&Path>, commit: &str) -> Result<(), String> {
  if git(root, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_ok() {
    return Ok(());
  }

  let from =
    from.ok_or_else(|| format!("the commit ahead, {}, is nowhere to be read", short_of(commit)))?;

  remote_git(root, &["fetch", "--quiet", &from.to_string_lossy(), commit])
    .map(drop)
    .map_err(|why| {
      format!(
        "the commit ahead, {}, could not be fetched from {}: {why}",
        short_of(commit),
        from.display()
      )
    })
}

// The checked `head` pushed onto the remote's main. A push the remote refuses, its main moved by a push that stood
// in no close line here, says to close again, which rebases onto that main and checks it.
pub(super) fn push(root: &Path, main: &Main, head: &str) -> Result<(), String> {
  remote_git(root, &["push", "--quiet", &main.remote, &format!("{head}:refs/heads/{}", main.branch)])
    .map(drop)
    .map_err(|why| {
      format!(
        "the push onto {} was refused: {why}; close again, and the close rebases onto it and checks it",
        main.name()
      )
    })
}

// The commits a close merged, each as its short commit and subject, oldest first.
pub(super) fn merged_list(own: &[OwnCommit]) -> String {
  own
    .iter()
    .rev()
    .map(|commit| format!("{} {}", commit.short, commit.subject))
    .collect::<Vec<_>>()
    .join("; ")
}

pub(super) fn own_commits(root: &Path, base: &str) -> Result<Vec<OwnCommit>, String> {
  let list = git(root, &["rev-list", &format!("{base}..HEAD")])?;
  let mut commits = Vec::new();

  for hash in list.lines().filter(|line| !line.is_empty()) {
    let text = git(root, &["show", "-s", "--format=%B", hash])?;
    let subject = git(root, &["show", "-s", "--format=%s", hash])?;
    commits.push(OwnCommit {
      short: hash.chars().take(12).collect(),
      subject,
      text,
    });
  }

  Ok(commits)
}

// The remote branch the checkout's branch follows, where it follows one.
fn remote_branch(root: &Path) -> Option<String> {
  git(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
    .ok()
    .filter(|branch| !branch.is_empty() && branch != "@{upstream}")
}

pub(super) fn is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> bool {
  output_within(
    Command::new("git")
      .arg("-C")
      .arg(root)
      .args(["merge-base", "--is-ancestor", ancestor, descendant]),
    COMMAND_WITHIN,
  )
  .is_ok_and(|output| output.status.success())
}

// The job's own base commit: the last commit HEAD shares with the branch the checkout was made from, so the
// range past it holds this job's commits alone.
fn job_base(root: &Path) -> Option<String> {
  let landing = landing_ref(root)?;
  let base = git(root, &["merge-base", "HEAD", &landing]).ok()?;

  (!base.is_empty()).then_some(base)
}

// The branch the checkout was made from: the one its git configuration writes down, else `main`, else
// `master`, else the remote branch it follows.
fn landing_ref(root: &Path) -> Option<String> {
  let current = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
    .ok()
    .filter(|branch| !branch.is_empty());
  let remote = remote_branch(root);

  if let Some(branch) = current.as_deref() {
    if let Ok(from) = git(root, &["config", "--get", &format!("branch.{branch}.bmo-main")])
      && !from.is_empty()
      && resolves(root, &from)
    {
      return Some(from);
    }

    if branch != "main" && branch != "master" {
      for name in ["main", "master"].into_iter().chain(remote.as_deref()) {
        if resolves(root, name) {
          return Some(name.to_owned());
        }
      }
    }
  }

  if let Some(remote) = remote.filter(|remote| resolves(root, remote)) {
    return Some(remote);
  }

  ["main", "master"].into_iter().find(|name| resolves(root, name)).map(str::to_owned)
}

fn resolves(root: &Path, name: &str) -> bool {
  git(root, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]).is_ok()
}

// Why no range was established: the record's commit when it names one, and the repository the close runs in.
fn no_range_refusal(root: &Path, record: Option<&str>) -> String {
  let repository = root
    .file_name()
    .map_or_else(|| "this repository".to_owned(), |name| name.to_string_lossy().into_owned());

  match record {
    Some(commit) => format!(
      "no range can be established in {repository}: the deployment record names {}, which is not an ancestor of HEAD there, and no branch of it serves as the job's base",
      short_of(commit)
    ),
    None => format!(
      "no range can be established in {repository}: no deployment record names the live commit, and no branch of it serves as the job's base"
    ),
  }
}

pub(super) fn short_of(commit: &str) -> String {
  commit.chars().take(12).collect()
}

pub(super) fn git(root: &Path, args: &[&str]) -> Result<String, String> {
  git_within(root, args, COMMAND_WITHIN)
}

// A `git` call that reaches the remote, on the longer clock, never stopping to ask for a password.
fn remote_git(root: &Path, args: &[&str]) -> Result<String, String> {
  git_within(root, args, REMOTE_WITHIN)
}

fn git_within(root: &Path, args: &[&str], within: Duration) -> Result<String, String> {
  let output = output_within(
    Command::new("git").arg("-C").arg(root).args(args).env("GIT_TERMINAL_PROMPT", "0"),
    within,
  )
  .map_err(|why| format!("git {} could not be run: {why}", args.first().copied().unwrap_or_default()))?;

  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
  }

  Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
