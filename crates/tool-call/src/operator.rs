//! Who may operate the queue from the agent road: change an item's state, place, words or notices, take a note
//! back, move a work order or a task, pause a queue or hold it, and break a lease (bmo-job's `docs/tools.md`,
//! 「Who may operate the queue」). The console lets the platform's administrator do it, and a person who may change
//! its live screen; the agent road judges the first alone, from what the session's issuer wrote into its record,
//! and refuses everyone else with who may and the next step.

use crate::{Refused, Session};

/// The resource the issuer writes into the record of the platform's operator alone: a supervisor of no account and
/// the administrator's own. The entries that operate the queue declare it as their grant, so the host refuses any
/// other record before the tool runs.
pub const OPERATOR_GRANT: &str = "node.admin";

/// Who may operate the queue, as every refusal of this module says it.
pub const WHO_MAY: &str = "the platform's administrator, whose supervisors' sessions hold the operator's grant \
                           node.admin, or a person who may change the console's live screen";

/// Whether the session's record holds the operator's grant; refused with who may and the next step where not.
pub fn session_may(session: &Session, what: &str) -> Result<(), Refused> {
  if session.holds_grant(OPERATOR_GRANT) {
    return Ok(());
  }

  Err(Refused::judged(
    format!(
      "{what} operates the queue, and this session's record holds no operator's grant {OPERATOR_GRANT}, so who it acts \
       for may not do it from here; nothing was changed"
    ),
    WHO_MAY,
    "ask the platform's operator, or the person who asked for it, to do it in the console's live screen",
  ))
}

/// Whether this shell may operate the queue: a person's shell may, and a harness's or a job's, which sets any
/// variable it likes and so names nobody the verb could judge, is refused with who may and the next step.
pub fn shell_may(entry: &str) -> Result<(), Refused> {
  shell_may_with(entry, |name| std::env::var(name).ok())
}

/// `shell_may` over the variables `read` answers.
pub fn shell_may_with(entry: &str, read: impl Fn(&str) -> Option<String>) -> Result<(), Refused> {
  let Some(variable) = ["CLAUDE_PID", "BMO_RUN_NAME"]
    .into_iter()
    .find(|name| read(name).is_some_and(|value| !value.trim().is_empty()))
  else {
    return Ok(());
  };

  Err(Refused::judged(
    format!(
      "this shell is a harness's or a job's ({variable} is set), and its variables can name anybody, so who it acts \
       for cannot be judged here; nothing was changed"
    ),
    WHO_MAY,
    format!(
      "a supervisor calls the hosted bmo/{entry}, whose session record says who it acts for; a person makes the \
       change in the console's live screen or from their own shell"
    ),
  ))
}
