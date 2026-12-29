//! A checkout stood on a commit of a close ahead (docs/cli.md, 「`bmo-job job close`」): its own commits rebased
//! onto what it is told, with a note in its git directory saying where they stood before, so they are put back
//! wherever the close ends without landing, by this close or by the next one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Prepared;
use super::declaration::names_deploy_tree;
use super::git::{Main, git, is_ancestor, own_commits, short_of};

// The note's file in the worktree's git directory.
const NOTE: &str = "bmo-job-close-stacked.json";

// The checkout's `HEAD` before it was stood on a close ahead, the commit of main its own commits start at, the
// commit it was stood on, and the `HEAD` that rebase left, none while it runs.
#[derive(Serialize, Deserialize)]
struct Note {
  own: String,
  base: String,
  onto: String,
  stood: Option<String>,
}

/// Why a checkout was not stood where it was told.
pub(super) enum Unmoved {
  /// The rebase conflicted and was aborted.
  Conflict(String),
  Refused(String),
}

impl From<String> for Unmoved {
  fn from(why: String) -> Self {
    Self::Refused(why)
  }
}

fn note_path(root: &Path) -> Result<PathBuf, String> {
  Ok(PathBuf::from(git(root, &["rev-parse", "--absolute-git-dir"])?).join(NOTE))
}

fn noted(root: &Path) -> Result<Option<Note>, String> {
  let path = note_path(root)?;
  let unread = |why: String| format!("{} cannot be read: {why}", path.display());

  match std::fs::read_to_string(&path) {
    Ok(text) => serde_json::from_str(&text).map(Some).map_err(|why| unread(why.to_string())),
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
    Err(why) => Err(unread(why.to_string())),
  }
}

fn write_note(root: &Path, note: &Note) -> Result<(), String> {
  let path = note_path(root)?;

  serde_json::to_string(note)
    .map_err(std::io::Error::from)
    .and_then(|text| std::fs::write(&path, text))
    .map_err(|why| format!("{} cannot be written: {why}", path.display()))
}

/// The note taken away: what the checkout stands on is on main, or it stands on nothing of another close.
pub(super) fn forget(root: &Path) -> Result<(), String> {
  let path = note_path(root)?;

  match std::fs::remove_file(&path) {
    Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
      Err(format!("{} cannot be removed: {why}", path.display()))
    }
    _ => Ok(()),
  }
}

/// Takes the checkout at `root` off the commits of a close ahead: back to its own `HEAD`, a commit made since
/// carried onto it. Nothing where it stands on none.
pub fn restore(root: &Path) -> Result<(), String> {
  let Some(note) = noted(root)? else { return Ok(()) };
  let back = |args: &[&str]| {
    git(root, args).map(drop).map_err(|why| {
      let _ = git(root, &["rebase", "--abort"]);

      format!(
        "{} stands on another close's commits and could not be put back onto {}: {why}",
        root.display(),
        short_of(&note.own)
      )
    })
  };

  // A close killed during its rebase leaves it under way.
  if Path::new(&git(root, &["rev-parse", "--path-format=absolute", "--git-path", "rebase-merge"])?).exists()
  {
    back(&["rebase", "--abort"])?;
  }

  // `reset --keep` takes a file whose timestamps alone moved for a changed one until the index is refreshed; a
  // file that did change still stops it.
  let _ = git(root, &["update-index", "-q", "--refresh"]);
  let head = git(root, &["rev-parse", "HEAD"])?;

  match &note.stood {
    Some(stood) if *stood == head => back(&["reset", "--quiet", "--keep", &note.own])?,
    Some(stood) if is_ancestor(root, stood, &head) => {
      back(&["rebase", "--quiet", "--onto", &note.own, stood])?
    }
    // A commit of it amended since: what lies past the other close's commit is the job's own.
    _ if is_ancestor(root, &note.onto, &head) => {
      back(&["rebase", "--quiet", "--onto", &note.base, &note.onto])?;
    }
    _ => {}
  }

  forget(root)
}

impl Prepared {
  // The job's commits put on `target`, the commit of a close ahead or the one `main` stands at, off any other
  // close's commits they stood on before, said in one line where `HEAD` moved. A checkout whose `HEAD` is no longer
  // the one the close left, or with uncommitted changes to tracked files where it has to be rebased, is refused; a
  // rebase that conflicts is aborted.
  pub(super) fn stand_on(&mut self, main: Main, target: &str) -> Result<(), Unmoved> {
    let root = self.root.clone();
    let head = git(&root, &["rev-parse", "HEAD"])?;

    if head != self.head {
      return Err(Unmoved::Refused(format!(
        "the checkout's HEAD moved from {} to {} while the close ran, so nothing more of it is checked or pushed; close again",
        short_of(&self.head),
        short_of(&head)
      )));
    }

    let there = noted(&root)?.is_some_and(|note| note.onto == target && note.stood.as_ref() == Some(&head));

    if !there {
      restore(&root)?;
      self.head = git(&root, &["rev-parse", "HEAD"])?;

      if !is_ancestor(&root, target, &self.head) {
        self.rebase(&main, target)?;
      }
    }

    self.to_push = !is_ancestor(&root, &self.head, &main.tip);
    self.base = target.to_owned();
    self.own = own_commits(&root, &self.base)?;
    self.main = main;
    self.deploys = names_deploy_tree(&root)?;
    Ok(())
  }

  fn rebase(&mut self, main: &Main, target: &str) -> Result<(), Unmoved> {
    let root = &self.root;
    let landed = is_ancestor(root, target, &main.tip);
    let onto = if landed { main.name() } else { format!("a close ahead at {}", short_of(target)) };
    let changed = git(root, &["diff", "--name-only", "HEAD"])?;

    if !changed.is_empty() {
      let paths: Vec<&str> = changed.lines().collect();
      let why = if landed {
        format!("{onto} has moved on")
      } else {
        format!("the close stands on {onto}")
      };

      return Err(Unmoved::Refused(format!(
        "{why}, and the checkout holds uncommitted changes to {}, so it is not rebased; commit them or put them aside and close again",
        paths.join(", ")
      )));
    }

    let mut note = None;
    let rebased = if landed {
      git(root, &["rebase", "--quiet", target])
    } else {
      let base = git(root, &["merge-base", "HEAD", &main.tip])?;
      let written = Note {
        own: self.head.clone(),
        base: base.clone(),
        onto: target.to_owned(),
        stood: None,
      };

      write_note(root, &written)?;
      note = Some(written);
      git(root, &["rebase", "--quiet", "--onto", target, &base])
    };

    if let Err(why) = rebased {
      let conflicted = git(root, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
      let _ = git(root, &["rebase", "--abort"]);
      let paths = conflicted.lines().collect::<Vec<_>>().join(", ");

      forget(root)?;
      return Err(Unmoved::Conflict(format!(
        "the rebase onto {onto} stopped on a conflict in {} and was aborted, the checkout left as it was ({why}); rebase by hand with {}, resolve it and close again",
        if paths.is_empty() { "an unnamed path".to_owned() } else { paths },
        main.bring_up()
      )));
    }

    let moved_from = std::mem::replace(&mut self.head, git(root, &["rev-parse", "HEAD"])?);

    if let Some(mut note) = note {
      note.stood = Some(self.head.clone());
      write_note(root, &note)?;
    }

    self.notes.push(format!(
      "rebased: HEAD moved from {} onto {onto}, and stands on {}",
      short_of(&moved_from),
      short_of(&self.head)
    ));
    Ok(())
  }
}
