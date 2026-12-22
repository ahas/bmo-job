//! `bmo-job job ask` as the command runs it: the words handed to the verb and how its wait ended told back
//! (docs/cli.md, 「`bmo-job job ask`」).

use std::process::ExitCode;

use crate::item_cli;
use crate::job_ask::{self, Ending, NewAsk, Receiver, Shown, TALK_EXIT, TalkAsk};
use crate::shell::{data_root, numbered, told_to_stop, writer};

// A talk as the verb was given it: the question's number, the job's words, and whether they ask nothing.
pub struct Talking {
  pub question: Option<String>,
  pub say: Option<String>,
  pub ack: bool,
}

// The verb asked: a new question or a talk, and how its wait ended as the job reads it.
pub async fn job_ask(
  item: Option<String>,
  question: Option<String>,
  options: Vec<String>,
  recommend: Option<String>,
  why: Option<String>,
  talking: Talking,
) -> ExitCode {
  let stop = told_to_stop();
  let Talking {
    question: talk,
    say,
    ack,
  } = talking;

  if ack && talk.is_none() {
    eprintln!(
      "ask: --ack acknowledges a talk: name its question with --talk <question>\n{}",
      job_ask::USAGE
    );

    return ExitCode::FAILURE;
  }

  let reached = item_cli::client().and_then(|client| Ok((client, Receiver::of_process(&data_root()?)?)));
  let (client, receiver) = match reached {
    Ok(reached) => reached,
    Err(why) => {
      eprintln!("ask: {why}");

      return ExitCode::FAILURE;
    }
  };
  let recommend = recommend.as_deref().and_then(numbered);
  let waited = match talk {
    Some(talk) => {
      let Some(question_id) = numbered(&talk) else {
        eprintln!("ask: --talk {talk:?} is not a question's number\n{}", job_ask::USAGE);

        return ExitCode::FAILURE;
      };
      let asked = TalkAsk {
        question: question_id,
        say: say.unwrap_or_default(),
        options,
        recommend,
        text: question,
        why,
        ack,
      };

      job_ask::talk(&client, &receiver, &asked, stop).await
    }
    None => {
      let asked = NewAsk {
        item: item.as_deref().and_then(numbered),
        question: question.unwrap_or_default(),
        options,
        recommend,
        why: why.unwrap_or_default(),
        by: match std::env::var("BMO_RUN_NAME").or_else(|_| writer(None)) {
          Ok(by) => by,
          Err(why) => {
            eprintln!("ask: {why}");
            return ExitCode::FAILURE;
          }
        },
      };

      job_ask::ask(&client, &receiver, &asked, stop).await
    }
  };

  match waited {
    Ok(Ending::Settled(line)) => {
      println!("{line}");

      ExitCode::SUCCESS
    }
    Ok(Ending::SettledOnRecommendation { question, line }) => {
      println!("{line}");
      eprintln!(
        "ask: question #{question} was settled on its recommendation, the owner's time having run out"
      );

      ExitCode::SUCCESS
    }
    Ok(Ending::SettledBefore { question, line }) => {
      println!("{line}");
      eprintln!("ask: question #{question} was settled before; its answer stands");

      ExitCode::SUCCESS
    }
    Ok(Ending::Talk(message)) => {
      println!("{message}");

      ExitCode::from(TALK_EXIT)
    }
    Err(why) => {
      eprintln!("{why}");

      ExitCode::FAILURE
    }
  }
}

// `--show`: a question by its number or an item's questions, each printed as JSON on a line of its own.
pub async fn job_ask_show(item: Option<String>, question: Option<String>, asked: bool) -> ExitCode {
  let refused = |why: &str| {
    eprintln!("ask: {why}\n{}", job_ask::USAGE);

    ExitCode::FAILURE
  };

  if asked {
    return refused("--show reads, and takes no words of a question or a talk.");
  }

  let shown = match (question, item) {
    (Some(question), None) => match numbered(&question) {
      Some(id) => Shown::Question(id),
      None => return refused(&format!("--show {question:?} is not a question's number.")),
    },
    (None, Some(item)) => match numbered(&item) {
      Some(item) => Shown::Item(item),
      None => return refused(&format!("--item {item:?} is not an item's number.")),
    },
    (Some(_), Some(_)) => {
      return refused("--show reads a question by its number or an item's questions, not both.");
    }
    (None, None) => return refused("--show names a question's number, or --item names the item."),
  };
  let client = match item_cli::client() {
    Ok(client) => client,
    Err(why) => {
      eprintln!("ask: {why}");

      return ExitCode::FAILURE;
    }
  };

  match job_ask::show(&client, shown).await {
    Ok(readings) => {
      for reading in readings {
        match serde_json::to_string(&reading) {
          Ok(line) => println!("{line}"),
          Err(why) => {
            eprintln!("ask: {why}");

            return ExitCode::FAILURE;
          }
        }
      }

      ExitCode::SUCCESS
    }
    Err(why) => {
      eprintln!("{why}");

      ExitCode::FAILURE
    }
  }
}
