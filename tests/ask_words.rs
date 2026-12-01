//! What a question put to the owner may hold (docs/cli.md, 「`bmo-job job ask`」): a choice of direction read at a
//! glance, refused where it carries a command, a script or a payload, runs too long to read at once, offers an
//! option that is a bare label, asks whether to do the thing at all, or recommends doing nothing.

use bmo_job::ask_words::{
  OPTION_MOST, QUESTION_LINES, QUESTION_MOST, WHY_MOST, direction_refusal, say_refusal, words_refusal,
};

fn options(words: &[&str]) -> Vec<String> {
  words.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn a_choice_of_direction_in_a_few_lines_is_put() {
  let asked = words_refusal(
    "Should the open room's own name be read from the open-chat info service?",
    &options(&["Open the read-only read", "Keep the road closed"]),
    "The road's prohibition is his to lift.",
  );
  assert_eq!(asked, None);
}

#[test]
fn a_command_a_script_or_a_payload_is_refused_wherever_it_stands() {
  let payload = "KGFzeW5jICgpID0+IHsKICBjb25zdCBjb252ID0gIjE5OmExMWZjYjU2OGVhZjQ3ZGI4NjQ4YWFjODQ3YTY3NGExQHRocmVhZC52MiI7";
  let two = options(&["Ran it", "Could not run it"]);
  assert!(words_refusal(&format!("Run this on u4: {payload}"), &two, "Only you reach u4.").is_some());
  assert!(
    words_refusal("Run the probe below.\n```\nGet-Process\n```", &two, "Only you reach u4.").is_some()
  );
  assert!(words_refusal("Run the probe?", &options(&[payload, "No"]), "Only you reach u4.").is_some());
  assert!(say_refusal(&format!("Paste this: {payload}")).is_some());
  assert_eq!(say_refusal("The first option keeps the token; the second stands the road down."), None);
}

#[test]
fn a_question_too_long_to_read_at_once_is_refused() {
  let two = options(&["Keep it short", "Make it longer"]);
  assert!(words_refusal(&"word ".repeat(QUESTION_MOST / 5 + 1), &two, "why").is_some());
  assert!(words_refusal(&"line\n".repeat(QUESTION_LINES + 1), &two, "why").is_some());
  assert!(
    words_refusal("Which?", &options(&[&"long ".repeat(OPTION_MOST / 5 + 1), "Keep it short"]), "why")
      .is_some()
  );
  assert!(words_refusal("Which?", &two, &"why ".repeat(WHY_MOST / 4 + 1)).is_some());
}

#[test]
fn an_option_that_is_a_bare_label_or_a_step_number_is_refused() {
  for bare in [["1", "2"], ["A", "B"], ["Option 1", "Option 2"], ["Step 12", "Step 13"], ["Yes", "No"]] {
    let refused = words_refusal("Which way?", &options(&bare), "why");
    assert!(refused.is_some_and(|why| why.contains("bare label")), "{bare:?}");
  }
  assert_eq!(words_refusal("Which way?", &options(&["Skip step 12", "Run step 12 now"]), "why"), None);
}

/// A question is a choice between ways the work can go, never whether to do the thing at all: the doing is what
/// the item's brief settles. Yes and no in any dress are refused, as is a question opened on whether the job may
/// act — until it names another way in the same breath, which makes it a choice again.
#[test]
fn a_question_of_whether_to_do_the_thing_is_refused() {
  let ways =
    options(&["The supervisor restarts it with his reach", "The work goes on without the restart"]);

  for asked in [
    "Should I restart the unit on the build node?",
    "May I push without the live check?",
    "Is it ok to retire the old route?",
    "Do you want me to file the row?",
    "Whether to hold the release?",
    "Can I take the lease again?",
  ] {
    let refused = direction_refusal(asked, &ways, Some(ways[0].as_str()));
    assert!(refused.is_some_and(|why| why.contains("never whether to do a thing")), "{asked}");
  }

  for pair in [
    ["Yes", "No"],
    ["Run it", "Do not run it"],
    ["Go ahead", "Don't do it"],
    ["Proceed", "Stop"],
    ["Do it", "Not now"],
  ] {
    let refused = direction_refusal("What is the next move?", &options(&pair), Some(pair[0]));
    assert!(refused.is_some_and(|why| why.contains("never whether to do a thing")), "{pair:?}");
  }

  assert_eq!(
    direction_refusal(
      "Should I run the migration first or leave it for the release after?",
      &options(&["Run the migration first", "Leave it for the release after"]),
      Some("Run the migration first")
    ),
    None
  );
  assert_eq!(direction_refusal("Which queue takes the row?", &ways, Some(ways[0].as_str())), None);
}

/// The recommendation carries the work forward: a question nobody answers settles on it, so a do-nothing
/// recommendation drops approved work. Such an option may stand among the choices unrecommended, and the way on
/// without a step the supervisor cannot take still carries the work.
#[test]
fn a_recommendation_that_does_nothing_is_refused() {
  let ways = options(&["Run the migration now", "Skip it until the release after"]);

  for still in [
    "Skip it until the release after",
    "Do nothing until the owner is back",
    "Wait for a word from the room",
    "Hold the step for now",
    "Leave it unfiled",
    "Cancel the live check",
  ] {
    let refused = direction_refusal("Which way goes the migration?", &ways, Some(still));
    assert!(refused.is_some_and(|why| why.contains("carries the work forward")), "{still}");
  }

  assert_eq!(direction_refusal("Which way goes the migration?", &ways, Some(ways[0].as_str())), None);
  assert_eq!(
    direction_refusal(
      "Who restarts the unit?",
      &options(&["The supervisor restarts it with his reach", "The work goes on without the restart"]),
      Some("The work goes on without the restart")
    ),
    None
  );
  assert_eq!(
    direction_refusal(
      "Which way?",
      &options(&["Keep the road closed", "Open the read-only read"]),
      Some("Keep the road closed")
    ),
    None
  );
}
