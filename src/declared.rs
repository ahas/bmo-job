//! The relations the service's own design needs, declared to the account service as it starts (docs/api.md,
//! "Access"): the file `relations.toml` at the root, compiled into the binary, is read as `[[relation]]` lines and
//! sent whole under the service's key, which says what each unit that calls the service under its key may do.

use std::time::Duration;

use bmo_app_service::{Designed, read_designed};

use crate::relations::Relations;

/// The relations as the file at the root of the repository holds them.
pub const RELATIONS: &str = include_str!("../relations.toml");

/// How long the service waits before it declares again while the account service does not answer.
pub const PAUSE: Duration = Duration::from_secs(5);

/// The relations of `relations.toml`, read.
pub fn designed() -> Result<Vec<Designed>, String> {
  read_designed(RELATIONS)
}

/// Declares the relations once the account service answers, then ends. A refusal, which asking again does not
/// change, is said once on the standard error; nothing here stops the service or ends it.
pub async fn keep_declared(relations: Relations, pause: Duration) {
  let lines = match designed() {
    Ok(lines) => lines,
    Err(why) => {
      eprintln!("bmo-job: the relations are not declared: {why}");
      return;
    }
  };
  if let Err(why) = relations.declare(&lines, pause).await {
    eprintln!("bmo-job: the relations are not declared: {why}");
  }
}
