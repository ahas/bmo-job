//! Why a commit message or a reason is refused before anything is checked.

use std::path::Path;

use super::JobCloseArgs;
use super::git::{OwnCommit, own_commits};

/// The refusal of the job's own commits, those past `base`, where any message holds Hangul or names a co-author
/// or the tool that wrote it: each such commit named. None where every message is English and names neither.
pub fn commits_refusal(root: &Path, base: &str, main: &str) -> Result<Option<String>, String> {
  Ok(message_refusal(&own_commits(root, base)?, main))
}

// The first refusal the job's own commit messages earn: Hangul first, then an attribution line.
pub(super) fn message_refusal(own: &[OwnCommit], main: &str) -> Option<String> {
  language_refusal(own, main).or_else(|| attribution_refusal(own, main))
}

fn attribution_refusal(own: &[OwnCommit], main: &str) -> Option<String> {
  let named: Vec<String> = own
    .iter()
    .filter(|commit| attribution(&commit.text))
    .map(|commit| format!("{} {}", commit.short, commit.subject))
    .collect();

  (!named.is_empty()).then(|| {
    format!(
      "these commits carry a Co-Authored-By or a Generated with line, and no commit names a co-author or the tool that wrote it: {}. Remove each such line (git commit --amend for the last, git rebase -i {main} for an earlier one) and close again",
      named.join("; ")
    )
  })
}

fn language_refusal(own: &[OwnCommit], main: &str) -> Option<String> {
  let named: Vec<String> = own
    .iter()
    .filter(|commit| hangul(&commit.text))
    .map(|commit| format!("{} {}", commit.short, commit.subject))
    .collect();

  (!named.is_empty()).then(|| {
    format!(
      "these commits hold Hangul, and what goes into git is English only: {}. Reword each in English (git commit --amend for the last, git rebase -i {main} for an earlier one) and close again",
      named.join("; ")
    )
  })
}

// The reasons a close is given: both English.
pub(super) fn reasons_refusal(args: &JobCloseArgs) -> Option<String> {
  if args.then_reason.trim().is_empty() {
    return Some(
      "usage: bmo job close --then '<why this goes live, in English>' [--item <item>] [--skip-suite '<why, in English>']"
        .to_owned(),
    );
  }
  for (flag, reason) in
    [("then", Some(args.then_reason.as_str())), ("skip-suite", args.skip_suite.as_deref())]
  {
    if reason.is_some_and(hangul) {
      return Some(format!("--{flag} holds Hangul; what goes into git is English only"));
    }
  }

  None
}

// Whether a commit message holds a `Co-Authored-By:` trailer, whoever it names, or a line opening with
// `Generated with`, a mark or an emoji before it allowed.
fn attribution(text: &str) -> bool {
  text.lines().any(|line| {
    let line = line.trim_start().to_lowercase();
    let words = line.trim_start_matches(|letter: char| !letter.is_alphanumeric()).trim_start();
    line.starts_with("co-authored-by:") || words.starts_with("generated with")
  })
}

fn hangul(text: &str) -> bool {
  text.chars().any(|letter| ('가'..='힣').contains(&letter))
}
