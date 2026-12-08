//! Who may operate the queue from a shell: change an item's state, place, words or notices, take a note back, move
//! a work order or a task, pause a queue or hold it, and break a lease (bmo-job's `docs/tools.md`, 「Who may
//! operate the queue」). Whether a person may is the account service's word, judged by the job service on the
//! person a call acts for; a shell that names nobody it could judge is refused here first.

use crate::Refused;

/// Who may operate the queue, as every refusal of this module says it.
pub const WHO_MAY: &str = "a person who holds editor on the item or queue in the account service, through a \
                           supervisor's session that acts for them, the console, or their own shell";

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
