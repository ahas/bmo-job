//! The platform mode: how the service judges what a person reaches (docs/api.md, "Access"). It is the bare word the
//! install keeps in the data root's `env/platform-mode`, read once as the service starts and kept for its life.

use std::path::Path;

/// Where the mode stands under the data root.
pub const MODE_FILE: &str = "env/platform-mode";

/// How the service judges what a person reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformMode {
  /// No console stands: nothing is judged, every relation is held, and no relation is written.
  Standalone,
  /// The web console stands: a person reaches only what the account service's relations say they hold.
  Console,
}

impl PlatformMode {
  /// The mode the file under `data_root` names. A file that is missing, unreadable, empty or names another word
  /// is console mode, said in one line on the standard error; standalone is never a fallback.
  pub fn read(data_root: &Path) -> Self {
    let file = data_root.join(MODE_FILE);
    let (mode, why) = Self::named(&file);
    if let Some(why) = why {
      eprintln!("bmo-job: {} {why}, so the service judges as console mode", file.display());
    }
    mode
  }

  /// The mode `file` names, and why it is console mode where the file names neither word.
  fn named(file: &Path) -> (Self, Option<String>) {
    match std::fs::read_to_string(file) {
      Ok(text) => match text.trim() {
        "standalone" => (Self::Standalone, None),
        "console" => (Self::Console, None),
        "" => (Self::Console, Some("is empty".to_owned())),
        other => (Self::Console, Some(format!("names no mode but {other:?}"))),
      },
      Err(error) => (Self::Console, Some(format!("could not be read ({error})"))),
    }
  }
}
