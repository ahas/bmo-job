//! The causes of `access-unchecked` refusals the log has already said (docs/api.md, "Access"), so a cause that
//! continues is said once.

use std::collections::HashMap;
use std::sync::Mutex;

/// How long a sentence has to stay away before it is said again.
const QUIET_MS: i64 = 5 * 60 * 1000;

/// Each sentence said, with when it last came.
#[derive(Debug, Default)]
pub struct Unanswered {
  last: Mutex<HashMap<String, i64>>,
}

impl Unanswered {
  /// Takes a refusal of `sentence` at `now`, and answers whether it is to be said.
  pub fn takes(&self, sentence: &str, now: i64) -> bool {
    let mut last = self.last.lock().expect("the sentences said");
    last.retain(|_, came| now - *came <= QUIET_MS);
    last.insert(sentence.to_owned(), now).is_none()
  }
}
