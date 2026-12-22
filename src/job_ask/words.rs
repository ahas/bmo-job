//! What the verb says and refuses: a question's words judged, the order line its supervisor is handed, and the
//! answer as the job reads it.

use std::time::{SystemTime, UNIX_EPOCH};

use bmo_job_client::{Question, QuestionAddressee, QuestionRecommendation, Reply, ReplySource};

use super::wait::MOST_WAKES;
use super::{Ending, USAGE};
use crate::ask_words::{direction_refusal, words_refusal};
use crate::outside::outside_refusal;

pub(super) fn refused(reason: &str) -> String {
  format!("ask: {reason}\n{USAGE}")
}

// What a set of options must hold: at least two, each one line and said, the recommendation one of them. A question
// is a decision between options open to doubt, never a talk, an order or a request (docs/cli.md).
pub(super) fn options_refusal(options: &[String], recommend: Option<i64>) -> Option<String> {
  if options.len() < 2 {
    return Some(
      "a question is a decision between two options or more, each open to doubt, never a talk, an order or a \
       request: --option '<one>' --option '<another>'."
        .to_owned(),
    );
  }

  if options.iter().any(|option| option.trim().is_empty() || option.contains('\n')) {
    return Some("an option is one line of words.".to_owned());
  }

  let count = i64::try_from(options.len()).unwrap_or(i64::MAX);

  if !recommend.is_some_and(|number| (1..=count).contains(&number)) {
    return Some(format!("--recommend names the option you would take by its number, 1 to {count}."));
  }

  None
}

// The recommendation as the service keeps it: the option's words and why it is asked.
pub(super) fn recommendation(
  options: &[String],
  recommend: i64,
  why: &str,
) -> Option<QuestionRecommendation> {
  let at = usize::try_from(recommend - 1).ok()?;

  options.get(at).map(|answer| QuestionRecommendation {
    answer: answer.clone(),
    why: why.to_owned(),
  })
}

// Why the words of a question are refused, judged the same for a new question and for one put again: a page hosted
// elsewhere, the words themselves, then an option that drops approved work recommended.
pub(super) fn asked_refusal(text: &str, options: &[String], why: &str, recommend: i64) -> Option<String> {
  let mut texts = vec![text, why];

  texts.extend(options.iter().map(String::as_str));

  let recommended = options.get(usize::try_from(recommend - 1).unwrap_or(usize::MAX)).map(String::as_str);

  outside_refusal(&texts)
    .or_else(|| words_refusal(text, options, why))
    .or_else(|| direction_refusal(text, options, recommended))
}

// The kind of order a question is handed to the room's supervisor under: one it holds itself, or one put to the
// owner that it puts before them.
pub(super) fn order_kind(addressee: QuestionAddressee) -> &'static str {
  match addressee {
    QuestionAddressee::Supervisor => "question-for-supervisor",
    QuestionAddressee::Person => "question-awaits-answer",
  }
}

/// What a line handed to the room's supervisor tells of its question besides who asks and about what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
  /// The question put to the supervisor that holds it, or to the owner it is put to.
  Asked,
  /// The question handed to the supervisor anew: the wake it is, of the most there are.
  Woken(u32),
  /// The job's answer in a talk; `changed` where it put the question again with other choices.
  Replied { changed: bool },
}

/// The one line a question is handed to the room's supervisor in: its number, the item it is about, the job that
/// asks it and, where it matters, how long the supervisor has to settle it. What the question says is read with the
/// tools; what to do with the line stands in the receiving session's own instructions.
pub fn order_line(question: &Question, item: i64, now: i64, line: Line) -> String {
  let mut words = format!("#{}", question.id);

  if item > 0 {
    words.push_str(&format!(" on #{item}"));
  }

  words.push_str(&format!(" from {}", question.asker_name));

  if let Line::Replied { changed } = line {
    words.push_str(" replied");

    if changed {
      words.push_str(", choices changed");
    }
  }

  if let Some(held) = holding(question, now) {
    words.push_str(&format!(", {held}"));
  }

  if let Line::Woken(wakes) = line {
    words.push_str(&format!(", woken {wakes} of {MOST_WAKES}"));
  }

  words
}

// Who holds the question and, for the supervisor, what is left of its time: the minutes rounded up, and the hours
// once the minutes reach an hour; nothing where the supervisor's time has no end.
pub(super) fn holding(question: &Question, now: i64) -> Option<String> {
  match question.addressee {
    QuestionAddressee::Person => Some("awaits the owner".to_owned()),
    QuestionAddressee::Supervisor => question.due_at.map(|due| {
      let left = due - now;

      if left <= 0 {
        return "past due".to_owned();
      }

      let minutes = (left + 59_999) / 60_000;

      match minutes >= 60 {
        true => format!("{}h to settle", (left + 3_599_999) / 3_600_000),
        false => format!("{minutes}m to settle"),
      }
    }),
  }
}

// The time on this machine in epoch milliseconds, as the service's due times are.
pub(super) fn wall_now() -> i64 {
  let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();

  i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

// Who answers a question as the job is told of it.
pub(super) fn answerer(addressee: QuestionAddressee) -> &'static str {
  match addressee {
    QuestionAddressee::Supervisor => "supervisor",
    QuestionAddressee::Person => "owner",
  }
}

// The voice a reply was given in, as the job is told of it.
pub(super) fn voice(reply: &Reply) -> &'static str {
  match reply.source {
    ReplySource::Supervisor => "supervisor",
    ReplySource::Person | ReplySource::Recommendation => "owner",
  }
}

// What the waiting job is handed when the supervisor or the owner talks: each word under the voice that said it,
// and the call that answers them.
pub(super) fn heard_message(id: i64, heard: &[Reply]) -> String {
  let mut voices: Vec<&str> = vec![];

  for reply in heard {
    if !voices.contains(&voice(reply)) {
      voices.push(voice(reply));
    }
  }

  let who = voices.join(" and the ");
  let quoted = heard
    .iter()
    .map(|line| {
      let words = line.text.split('\n').map(|part| format!("> {part}")).collect::<Vec<_>>().join("\n");

      format!("the {}:\n{words}", voice(line))
    })
    .collect::<Vec<_>>()
    .join("\n");

  format!(
    "The {who} talked on question #{id} instead of settling it, and it is still open:\n{quoted}\n\nAnswer, and wait on it again, with:\n  bmo job ask --talk {id} --say '<your answer>'\nWhere the talk changed the choice, put it again in the same call: --option for every option anew and --recommend, with --question or --why where those changed.\nWhere the supervisor only says it is still at work and asks nothing, run the same ask again, or say that you wait with --talk {id} --say '<words>' --ack, which wakes nobody: either waits on the question as it stands."
  )
}

/// What a settling reply comes back as, by the voice it was given in: the supervisor's answer as it wrote it, a
/// result of several lines among it, and a person's one line, the option taken or their own words, which the
/// recommendation that settled a question the owner left past its due time comes back as too.
pub fn settled_answer(reply: &Reply) -> String {
  let said = reply.choice.as_deref().unwrap_or(&reply.text);

  match reply.source {
    ReplySource::Supervisor => said.trim().to_owned(),
    ReplySource::Person | ReplySource::Recommendation => {
      said.split_whitespace().collect::<Vec<_>>().join(" ")
    }
  }
}

// How the wait ends on a settling reply: its answer, said apart where the recommendation gave it.
pub(super) fn settled_ending(reply: &Reply) -> Ending {
  let line = settled_answer(reply);

  match reply.source {
    ReplySource::Recommendation => Ending::SettledOnRecommendation {
      question: reply.question_id,
      line,
    },
    ReplySource::Person | ReplySource::Supervisor => Ending::Settled(line),
  }
}
