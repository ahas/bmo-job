//! The log says an unchecked refusal's cause once while it continues (docs/api.md, "Access").

use bmo_job::unanswered::Unanswered;

const MINUTE: i64 = 60 * 1000;

#[test]
fn a_continuing_cause_is_said_once_and_again_after_five_quiet_minutes() {
  let unanswered = Unanswered::default();
  assert!(unanswered.takes("refused", 0));
  for minute in [4, 8, 12] {
    assert!(!unanswered.takes("refused", minute * MINUTE), "still continuing at minute {minute}");
  }
  assert!(unanswered.takes("timed out", 12 * MINUTE), "another cause is said on its own");
  assert!(unanswered.takes("refused", 17 * MINUTE + 1));
}
