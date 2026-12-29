//! The owners of items kept before items carried an account, written to the account service after the step that
//! gave those items their accounts (docs/api.md, "Access"; docs/schema.md, versions 17 and 20), and of items raised
//! in standalone mode, which writes no relation. An item with no account is owned by the platform, `system:root`.
//! Each is written once the account service answers, and the service tries again until it is, or until the account
//! service answers that the account does not exist; a platform item raised later that the account service did not
//! take joins them.

use std::time::Duration;

use crate::refusal::Refusal;
use crate::relations::{Relations, Tuple, Unwritten, item_object};
use crate::store::Store;

/// How many owners one read takes.
const BATCH: i64 = 100;

/// How long the service waits before it tries again the owners the account service did not write.
pub const RETRY_EVERY: Duration = Duration::from_secs(60);

/// Writes every owner still unwritten, letting each go once written, and answers how many are left. An item gone is
/// let go with nothing written; one holding no account is written as the platform's own; one whose account the
/// account service does not know is let go unwritten, and said once.
pub async fn write_owners(store: &Store, relations: &Relations) -> Result<usize, Refusal> {
  let mut after = 0;
  let mut left = 0;
  loop {
    let batch = store.owners_unwritten(after, BATCH).await?;
    let Some((last, ..)) = batch.last() else {
      return Ok(left);
    };
    after = *last;
    for (id, standing, account) in batch {
      if standing {
        match relations.write(&Tuple::owner(account, item_object(id))).await {
          Ok(true) => {}
          Ok(false) => {
            left += 1;
            continue;
          }
          Err(Unwritten::NoSubject(refusal)) => {
            store.owner_written(id).await?;
            eprintln!(
              "bmo-job: item {id}'s owner is not written and is not tried again: {}",
              refusal.sentence
            );
            continue;
          }
          Err(Unwritten::Unchecked(refusal)) => {
            eprintln!("bmo-job: item {id}'s owner is not written yet: {}", refusal.sentence);
            left += 1;
            continue;
          }
        }
      }
      store.owner_written(id).await?;
    }
  }
}

/// Writes every owner still unwritten, again each `retry` for as long as the service runs: a platform owner the
/// account service does not take as its item is raised waits for a later pass.
pub async fn keep_writing_owners(store: Store, relations: Relations, retry: Duration) {
  loop {
    if let Err(refusal) = write_owners(&store, &relations).await {
      eprintln!("bmo-job: the owners still to write do not read: {}", refusal.sentence);
    }
    tokio::time::sleep(retry).await;
  }
}
