//! What a job's question may hold (docs/cli.md, 「`bmo-job job ask`」): what the job cannot settle or do itself,
//! said in words read at a glance, in a few lines, with options of one short line each. A script, a block of code or
//! a long unbroken token — an encoded payload, a hash, a long address — is no such words and is refused, as is a
//! question too long to read at a glance, and an option that is a bare label or a step number, which says nothing to
//! a person who has not read the rest. A question is never whether to do a thing at all — that is what the item's
//! brief settles — and its recommendation is never the option that does nothing.

/// The sign of an option or a question that asks whether to do the thing: its words lowered, its apostrophes and
/// its end punctuation taken off.
fn sign(words: &str) -> String {
  words
    .chars()
    .filter(|ch| !matches!(ch, '\'' | '’'))
    .collect::<String>()
    .trim()
    .to_lowercase()
    .trim_matches(|ch| matches!(ch, '.' | '!' | '?' | ',' | ':' | ';'))
    .to_owned()
}

// The answers that only say to do the thing, and the ones that only say not to: put as options, they ask whether
// to act at all, which is the very thing a question may not ask.
const YES_SIGNS: [&str; 11] = [
  "yes", "yeah", "yep", "yup", "ok", "okay", "sure", "run it", "do it", "go ahead", "proceed",
];
const NO_SIGNS: [&str; 19] = [
  "no",
  "nope",
  "nah",
  "not now",
  "do not",
  "dont",
  "do not run it",
  "dont run it",
  "do not do it",
  "dont do it",
  "stop",
  "stop it",
  "cancel",
  "cancel it",
  "refuse",
  "refuse it",
  "deny it",
  "reject it",
  "skip it",
];

// How a job opens a question that asks the owner whether it may do the thing itself. Without another way named
// in the same breath, such a question is a do-it-or-not, whatever its options then say.
const DO_OR_NOT_OPENERS: [&str; 12] = [
  "should i",
  "shall i",
  "may i",
  "can i",
  "could i",
  "would i",
  "do i",
  "am i allowed",
  "am i to",
  "should we",
  "shall we",
  "do we",
];
const DO_OR_NOT_ASKERS: [&str; 10] = [
  "do you want me",
  "want me to",
  "would you like me",
  "is it ok",
  "is it okay",
  "is it fine",
  "is it alright",
  "ok to",
  "ok for me to",
  "does the owner want",
];

// What the recommended option may not be: a doing of nothing. Such an option may stand among the choices; it is
// never the one the job recommends, since a question nobody answers settles on the recommendation and the
// approved work drops. An option said in other words than these — a keeping, a holding back of one named thing
// rather than the work — reads as what it says.
const NO_DOING: [&str; 20] = [
  "no",
  "no action",
  "no thanks",
  "nothing",
  "nothing now",
  "do nothing",
  "hold",
  "hold off",
  "wait",
  "pass",
  "cancel",
  "stop",
  "skip",
  "skip it",
  "drop it",
  "back out",
  "give up",
  "stand down",
  "leave it",
  "keep as is",
];
const NO_DOING_OPENERS: [&str; 20] = [
  "skip ",
  "wait ",
  "hold ",
  "cancel ",
  "stop the work",
  "leave the work",
  "leave it ",
  "defer ",
  "postpone ",
  "delay the work",
  "pass on ",
  "do not ",
  "do nothing",
  "dont ",
  "nothing ",
  "give up ",
  "take no ",
  "make no ",
  "change nothing",
  "let it drop",
];

/// The most characters the question's own words may run to.
pub const QUESTION_MOST: usize = 500;
/// The most lines the question's own words may run to.
pub const QUESTION_LINES: usize = 5;
/// The most characters one option may run to.
pub const OPTION_MOST: usize = 160;
/// The most characters the reason may run to.
pub const WHY_MOST: usize = 240;
/// The longest run of characters with no space a word of a question may be.
pub const WORD_MOST: usize = 80;
/// The fewest words an option says what it does in, each of two letters or more.
pub const OPTION_WORDS_LEAST: usize = 2;

// What carries code, a command or a payload rather than words: a fenced block, or one unbroken token longer than
// any word a person writes.
fn carries_code(text: &str) -> bool {
  text.contains("```") || text.split_whitespace().any(|word| word.chars().count() > WORD_MOST)
}

// What names an option rather than saying what it does: fewer words of two letters or more than an option needs, as
// a number, a letter or "Step 12" is.
fn bare_label(option: &str) -> bool {
  let words = option
    .split_whitespace()
    .filter(|word| word.chars().filter(|ch| ch.is_alphabetic()).count() >= 2)
    .count();
  words < OPTION_WORDS_LEAST
}

/// The refusal of a choice that is not a choice: a question that asks whether to do a thing at all, or one whose
/// recommendation is the option that does nothing. What the item's brief settles, the job does; a recommendation
/// is the way forward the job itself would take, since a question nobody answers settles on it (docs/cli.md,
/// 「`bmo-job job ask`」).
pub fn direction_refusal(question: &str, options: &[String], recommended: Option<&str>) -> Option<String> {
  let asked = sign(question);
  let yes_no_pair = options.iter().any(|option| YES_SIGNS.contains(&sign(option).as_str()))
    && options.iter().any(|option| NO_SIGNS.contains(&sign(option).as_str()));
  let opened_as_do_or_not = !asked.contains(" or ")
    && (DO_OR_NOT_OPENERS.iter().any(|open| asked.starts_with(open))
      || DO_OR_NOT_ASKERS.iter().any(|open| asked.starts_with(open))
      || asked.contains("whether to"));

  if yes_no_pair || opened_as_do_or_not {
    return Some(
      "a question chooses between ways the work can go, never whether to do a thing at all: what the item's \
       brief settles, do it. A step only the supervisor's reach grants is handed over as a request naming the \
       command to run and what to report, and the work's way on without it stands as the other option."
        .to_owned(),
    );
  }

  if let Some(chosen) = recommended.map(sign) {
    let stands_still =
      NO_DOING.contains(&chosen.as_str()) || NO_DOING_OPENERS.iter().any(|open| chosen.starts_with(open));

    if stands_still {
      return Some(
        "the recommendation is the option that carries the work forward, never the do-nothing one: a question \
         nobody answers settles on it, and the approved work must not drop. An option that skips, waits, holds or \
         leaves the work undone may stand among the choices; name the way that gets the work done as the one you \
         recommend."
          .to_owned(),
      );
    }
  }

  None
}

/// The refusal of a question's words, or none where they are a question read and settled at a glance.
pub fn words_refusal(question: &str, options: &[String], why: &str) -> Option<String> {
  let texts = std::iter::once(question)
    .chain(options.iter().map(String::as_str))
    .chain(std::iter::once(why));
  if texts.into_iter().any(carries_code) {
    return Some(
      "a question is words read at a glance: a script, a block of code or a long token does not go into it. Say in \
       words what the supervisor is to settle or do, and put a long reading into the archive (bmo artifact doc) \
       with its address in the question."
        .to_owned(),
    );
  }

  if question.trim().chars().count() > QUESTION_MOST || question.trim().lines().count() > QUESTION_LINES {
    return Some(format!(
      "a question is read at a glance: at most {QUESTION_MOST} characters on {QUESTION_LINES} lines. A long reading \
       goes into the archive (bmo artifact doc) and its address into the question."
    ));
  }

  if options.iter().any(|option| option.trim().chars().count() > OPTION_MOST) {
    return Some(format!("an option is one short line: at most {OPTION_MOST} characters."));
  }

  if why.trim().chars().count() > WHY_MOST {
    return Some(format!("the reason is one line: at most {WHY_MOST} characters."));
  }

  options.iter().any(|option| bare_label(option)).then(|| {
    format!(
      "an option says what it does in words of its own, at least {OPTION_WORDS_LEAST} of them: a bare label or a \
       step number (1, B, Option 2, Step 12) says nothing to someone who knows nothing of the work."
    )
  })
}

/// The refusal of the job's answer to the owner's talk where it carries code, a command or a payload; its length is
/// the job's to judge, since it explains what each option would do.
pub fn say_refusal(say: &str) -> Option<String> {
  carries_code(say).then(|| {
    "an answer in a talk is words: a script, a block of code or a long token does not go into it."
      .to_owned()
  })
}
