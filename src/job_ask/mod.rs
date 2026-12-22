//! `bmo job ask` from a job's own shell (docs/cli.md): a question put to the job's supervisor in the middle of a
//! job, in the item's room, which settles it itself or puts it to the owner, and the job's run waiting for it to be
//! settled. Its run is what waits, holding its checkout, so nothing else is held up.
//!
//! The wait ends on an event and on nothing else: a settling reply the supervisor or a person gave, the question
//! withdrawn, the run told to stop, or the supervisor or the owner talking instead of settling. No clock settles
//! it. A recommendation is shown to whoever answers and comes back only where a person settled the question with
//! it. A supervisor's notice the receiver lets go untaken wakes the supervisor again, and the question stays with
//! it.

mod receiver;
mod room;
mod show;
mod wait;
mod words;

use std::future::Future;

use bmo_job_client::{
  ClientFailure, JobClient, NewQuestion, NewReply, Question, QuestionAddressee, QuestionChange,
  QuestionState, Reply, WaitQuery,
};

use crate::again::{Halt, until_answered};
use crate::ask_words::say_refusal;
use crate::outside::outside_refusal;

pub use receiver::{Notice, Receiver, ReceiverFailure, Watch};
pub use room::{ACCOUNT_LABEL, Asker, Destination, asker_room};
use room::{orderer_of_item, told_room, told_voice};
use show::item_questions;
pub use show::{Reading, Shown, show};
use wait::{acknowledged, kept_watch, stopped, wait_on, withdrawn};
pub use words::{Line, order_line, settled_answer};
use words::{answerer, asked_refusal, options_refusal, order_kind, recommendation, refused, wall_now};

/// The exit of a call that comes back with talk instead of an answer: the question is still open.
pub const TALK_EXIT: u8 = 3;

/// The verb's forms, printed under every refusal of its words.
pub const USAGE: &str = "usage: bmo job ask --item <id> --question '<what is to be settled or done>' --why '<why you cannot settle it yourself, in one line>' --option '<one>' --option '<another>' --recommend <n>
       bmo job ask --talk <question> --say '<your answer>' [--option '<one>' --option '<another>' --recommend <n> [--question '<words>'] [--why '<words>']]
       bmo job ask --talk <question> --say '<words that ask nothing>' --ack
       bmo job ask --show <question>
       bmo job ask --item <id> --show";

// The states a question an ask stands as may be in: every one but those that will never be answered.
const STANDING: &str = "open,paused,answered";

// The most of a list one read takes.
const MOST: i64 = 500;

/// How a wait ended, as the job reads it. A question that cannot be answered any more is an `Err`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
  /// The supervisor or a person settled it: the answer the job carries on with.
  Settled(String),
  /// The owner's due time passed and its recommendation settled it: the one line the job carries on with, and the
  /// question's number.
  SettledOnRecommendation { question: i64, line: String },
  /// A person settled the same question before this ask: the line it was settled with, and its number. Nothing
  /// was opened and nobody was told.
  SettledBefore { question: i64, line: String },
  /// The owner talked instead of choosing: what the job is handed, and the question is still open.
  Talk(String),
}

/// A new question as the job asked it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewAsk {
  pub item: Option<i64>,
  pub question: String,
  pub options: Vec<String>,
  /// The option the job would take by itself, by the number the chat shows it under: 1 is the first.
  pub recommend: Option<i64>,
  pub why: String,
  /// Who asks: the question's asker, and the actor of what the job says in a talk.
  pub by: String,
}

/// The job's answer in a talk, and the question put again where the talk changed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkAsk {
  pub question: i64,
  pub say: String,
  pub options: Vec<String>,
  pub recommend: Option<i64>,
  pub text: Option<String>,
  pub why: Option<String>,
  /// The words ask nothing, an acknowledgement such as that the job waits: written on the question and handed to
  /// nobody.
  pub ack: bool,
}

// Whether a failure says the service no longer holds the question, rather than that it did not answer now.
fn gone(failure: &ClientFailure) -> bool {
  matches!(failure, ClientFailure::Answered { status: 404, .. })
}

async fn closed(client: &JobClient, id: i64, state: QuestionState) -> Result<(), ClientFailure> {
  let change = QuestionChange {
    state: Some(state),
    ..QuestionChange::default()
  };

  client.change_question(id, &change).await.map(drop)
}

// The question opened once. Where opening it went unanswered, the try may have landed, so the item's open
// questions are read before it is opened again, and one of the same asker, words and options is the one opened
// (docs/cli.md, 「`bmo-job job ask`」).
async fn opened_once(
  client: &JobClient,
  asked: &NewQuestion,
  stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<Question, Halt<ClientFailure>> {
  let mut tried = false;

  until_answered("ask", stop, || {
    let again = std::mem::replace(&mut tried, true);

    async move {
      if again && let Some(landed) = same_question(client, asked, "open").await? {
        return Ok(landed);
      }

      client.ask(asked).await
    }
  })
  .await
}

// The last question of the item in one of `states` that the same asker asked in the same words and options.
async fn same_question(
  client: &JobClient,
  asked: &NewQuestion,
  states: &str,
) -> Result<Option<Question>, ClientFailure> {
  let Some(item) = asked.item_id else {
    return Ok(None);
  };
  let questions = item_questions(client, item, Some(states)).await?;

  Ok(questions.into_iter().rev().find(|question| {
    question.asker_name == asked.asker_name
      && question.text == asked.text
      && question.choices == asked.choices
  }))
}

// The reply that settled a question, where one did.
async fn settling_reply(client: &JobClient, id: i64) -> Result<Option<Reply>, ClientFailure> {
  let mut query = WaitQuery {
    wait_ms: None,
    after: None,
    limit: Some(MOST),
  };

  loop {
    let page = client.replies(id, &query).await?;

    query.after = page.items.last().map(|reply| reply.id);

    if let Some(settling) = page.items.into_iter().find(|reply| reply.settles) {
      return Ok(Some(settling));
    }

    if !page.more {
      return Ok(None);
    }
  }
}

// The question an ask already stands as: one settled comes back with its answer, and one still waiting is waited
// on as it stands, told to nobody again.
async fn stood(
  client: &JobClient,
  receiver: &Receiver,
  question: Question,
  stop: impl Future<Output = ()>,
) -> Result<Ending, String> {
  let id = question.id;

  if question.state != QuestionState::Answered {
    eprintln!("ask: question #{id} was asked before and still waits; waiting on it again");

    let watch = Watch::kept(&question);

    return wait_on(client, receiver, question, watch, stop).await;
  }

  let mut stop = std::pin::pin!(stop);

  match until_answered("ask", stop.as_mut(), || settling_reply(client, id)).await {
    Ok(Some(reply)) => Ok(Ending::SettledBefore {
      question: id,
      line: settled_answer(&reply),
    }),
    Ok(None) => Err(format!("ask: question #{id} reads answered, yet no reply settled it")),
    Err(Halt::Answered(why)) => {
      Err(format!("ask: question #{id} was settled before, and its answer was not read: {why}"))
    }
    Err(Halt::Stopped) => {
      Err(format!("ask: the run was told to stop before question #{id}'s settled answer was read"))
    }
  }
}

/// A new question opened in the item's room for its supervisor, handed to that supervisor and waited on.
/// A question that could not be handed over is closed `unsent` and comes back as a failure: no option goes out with
/// it.
pub async fn ask(
  client: &JobClient,
  receiver: &Receiver,
  asked: &NewAsk,
  stop: impl Future<Output = ()>,
) -> Result<Ending, String> {
  if asked.question.trim().is_empty() {
    return Err(refused(
      "say what is to be settled or done: --question '<what is to be settled or done>'.",
    ));
  }

  if let Some(refusal) = options_refusal(&asked.options, asked.recommend) {
    return Err(refused(&refusal));
  }

  if asked.why.trim().is_empty() {
    return Err(refused(
      "say why you cannot settle it yourself: --why '<why you cannot settle it yourself, in one line>'.",
    ));
  }

  let Some(item) = asked.item.filter(|item| *item > 0) else {
    return Err(refused("name the item it is asked about: --item <id>."));
  };
  let recommend = asked.recommend.unwrap_or(1);

  if let Some(refusal) = asked_refusal(&asked.question, &asked.options, &asked.why, recommend) {
    return Err(refused(&refusal));
  }

  let mut stop = std::pin::pin!(stop);
  let mut opening = NewQuestion {
    item_id: Some(item),
    asker_name: asked.by.clone(),
    scope: None,
    // A job asks its supervisor, which settles it or puts it to the owner (docs/cli.md, 「`bmo-job job ask`」).
    addressee: Some(QuestionAddressee::Supervisor),
    // A job's question is about its own work, which no other account holds.
    addressee_account: None,
    text: asked.question.clone(),
    choices: asked.options.clone(),
    recommendation: recommendation(&asked.options, recommend, &asked.why),
    // No wait is named: the question goes to the supervisor, which holds it with no due time, and the owner's due
    // time is the one the supervisor's move gives them (docs/api.md, 「The due time」).
    wait_ms: None,
    told_by_asker: true,
    // A run's own ask may reach the person the work was asked for once its supervisor has let its time run out;
    // only the ask of whether a job may start is the supervisor's alone.
    supervisor_only: false,
  };

  // One question is one row, told once: one the same ask already stands as is not opened again.
  let standing = until_answered("ask", stop.as_mut(), || same_question(client, &opening, STANDING))
    .await
    .map_err(|halt| match halt {
      Halt::Answered(why) => format!("ask: the question was not put, and nothing was opened: {why}"),
      Halt::Stopped => "ask: the run was told to stop, and nothing was opened".to_owned(),
    })?;

  if let Some(question) = standing {
    return stood(client, receiver, question, stop).await;
  }

  // Nothing is opened until the room it goes to is known: the item's, else the private room of the person who
  // asked for it, so an asker who keeps none, or an item naming no asker, leaves no question.
  let stopped = || "ask: the run was told to stop, and nothing was opened".to_owned();
  let orderer = match orderer_of_item(client, item, stop.as_mut()).await {
    Ok(orderer) => orderer,
    Err(()) => return Err(stopped()),
  };
  let room = match orderer.room {
    Some(room) => room,
    None => asker_room(receiver, orderer.asker, stop.as_mut()).await.map_err(|halt| match halt {
      Halt::Answered(why) => format!("ask: the question was not put, and nothing was opened: {why}"),
      Halt::Stopped => stopped(),
    })?,
  };
  opening.scope = Some(room.to_string());
  let at = Destination {
    room,
    voice: orderer.voice.as_deref(),
  };

  let (question, watch) = put(client, receiver, &opening, &at, stop.as_mut()).await?;

  wait_on(client, receiver, question, watch, stop).await
}

// The question opened and handed to the room's supervisor under the order its addressee takes, told in the voice of
// the supervisor `voice` names: the question and the notice it was handed with where the receiver answered one,
// kept on a question the supervisor holds. A question that could not be handed over is closed `unsent`.
async fn put(
  client: &JobClient,
  receiver: &Receiver,
  opening: &NewQuestion,
  at: &Destination<'_>,
  mut stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<(Question, Option<Watch>), String> {
  let question = opened_once(client, opening, stop.as_mut()).await.map_err(|halt| match halt {
    Halt::Answered(why) => format!("ask: the question was not opened: {why}"),
    Halt::Stopped => "ask: the run was told to stop, and nothing was opened".to_owned(),
  })?;
  let item = question.item_id.unwrap_or_default();
  let order = order_line(&question, item, wall_now(), Line::Asked);
  let summary = format!("Question #{} awaits the {}", question.id, answerer(question.addressee));
  let kind = order_kind(question.addressee);
  let ordered =
    until_answered("ask", stop.as_mut(), || receiver.order(at, kind, question.id, &summary, &order)).await;

  match ordered {
    Ok(told) => {
      let watch = told.map(|notice| Watch {
        notice,
        since: None,
        wakes: 0,
      });

      kept_watch(client, receiver, &question, watch, stop).await?;

      Ok((question, watch))
    }
    Err(Halt::Stopped) => Err(withdrawn(client, receiver, question.id, None).await),
    Err(Halt::Answered(why)) => {
      let left =
        match until_answered("ask", stop.as_mut(), || closed(client, question.id, QuestionState::Unsent))
          .await
        {
          Ok(()) => String::new(),
          Err(Halt::Stopped) => return Err(withdrawn(client, receiver, question.id, None).await),
          Err(Halt::Answered(failed)) => format!("; closing it failed too: {failed}"),
        };

      Err(format!(
        "ask: question #{} could not be put to the {}, so nothing will ever answer it, and it is closed unsent: {why}{left}",
        question.id,
        answerer(question.addressee)
      ))
    }
  }
}

/// The job's answer in a talk put in the owner's room, the question put again where the answer changed it, and
/// the same question waited on again. A question settled while the job was writing is not answered into: the wait
/// finds it settled at once. A talk that could not be handed over leaves the question open and fails, for the job
/// to say again.
pub async fn talk(
  client: &JobClient,
  receiver: &Receiver,
  asked: &TalkAsk,
  stop: impl Future<Output = ()>,
) -> Result<Ending, String> {
  if asked.say.trim().is_empty() {
    return Err(refused("say what you answer them: --say '<your answer>'."));
  }

  if let Some(refusal) = outside_refusal(&[asked.say.as_str()]) {
    return Err(refused(&refusal));
  }

  if let Some(refusal) = say_refusal(&asked.say) {
    return Err(refused(&refusal));
  }

  if asked.ack && (!asked.options.is_empty() || asked.text.is_some() || asked.why.is_some()) {
    return Err(refused(
      "an acknowledgement asks nothing and leaves the question's words as they stand: leave out --option, --recommend, --question and --why.",
    ));
  }

  let mut stop = std::pin::pin!(stop);
  let question = match until_answered("ask", stop.as_mut(), || client.question(asked.question)).await {
    Ok(question) => question,
    Err(Halt::Answered(why)) => return Err(format!("ask: question #{}: {why}", asked.question)),
    Err(Halt::Stopped) => return stopped(client, receiver, asked.question, None).await,
  };

  if !matches!(question.state, QuestionState::Open | QuestionState::Paused) {
    return wait_on(client, receiver, question, None, stop).await;
  }

  if asked.ack {
    return acknowledged(client, receiver, question, &asked.say, stop).await;
  }

  let room = told_room(&question)
    .ok_or_else(|| format!("ask: question #{} stands in no room, so it takes no talk", question.id))?;
  let item = question.item_id.unwrap_or_default();
  let voice = match told_voice(client, item, stop.as_mut()).await {
    Ok(voice) => voice,
    Err(()) => return stopped(client, receiver, question.id, None).await,
  };
  let mut changed = false;
  let mut question = question;

  if !asked.options.is_empty() {
    if let Some(refusal) = options_refusal(&asked.options, asked.recommend) {
      return Err(refused(&refusal));
    }

    let recommend = asked.recommend.unwrap_or(1);
    let text = asked.text.clone().unwrap_or_else(|| question.text.clone());
    let why = asked
      .why
      .clone()
      .or_else(|| question.recommendation.as_ref().map(|kept| kept.why.clone()))
      .unwrap_or_default();

    if why.trim().is_empty() {
      return Err(refused("say why you cannot settle it yourself: --why '<why you ask, in one line>'."));
    }

    if let Some(refusal) = asked_refusal(&text, &asked.options, &why, recommend) {
      return Err(refused(&refusal));
    }

    let change = QuestionChange {
      text: Some(text.clone()),
      choices: Some(asked.options.clone()),
      recommendation: recommendation(&asked.options, recommend, &why),
      ..QuestionChange::default()
    };

    question =
      match until_answered("ask", stop.as_mut(), || client.change_question(question.id, &change)).await {
        Ok(changed) => changed,
        Err(Halt::Answered(why)) => return Err(format!("ask: {why}")),
        Err(Halt::Stopped) => return stopped(client, receiver, question.id, None).await,
      };
    changed = true;
  }

  let order = order_line(&question, item, wall_now(), Line::Replied { changed });
  let summary = format!("Question #{} goes on in talk", question.id);

  let at = Destination {
    room,
    voice: voice.as_deref(),
  };
  let ordered = until_answered("ask", stop.as_mut(), || {
    receiver.order(&at, "question-talk", question.id, &summary, &order)
  })
  .await;

  let told = match ordered {
    Ok(told) => told,
    Err(Halt::Answered(why)) => {
      return Err(format!(
        "ask: your answer did not reach the room, and question #{} stays open; say it again: {why}",
        question.id
      ));
    }
    Err(Halt::Stopped) => return stopped(client, receiver, question.id, None).await,
  };

  let said = NewReply {
    choice: None,
    text: asked.say.clone(),
    actor_name: question.asker_name.clone(),
    settles: Some(false),
  };

  let reply = match until_answered("ask", stop.as_mut(), || client.reply(question.id, &said)).await {
    Ok(reply) => reply,
    Err(Halt::Answered(why)) => return Err(format!("ask: {why}")),
    Err(Halt::Stopped) => return stopped(client, receiver, question.id, None).await,
  };

  // The job's answer wakes the supervisor's turn on a question it holds, and that turn is watched as the first was.
  let watch = told.map(|notice| Watch {
    notice,
    since: Some(reply.id),
    wakes: 0,
  });

  kept_watch(client, receiver, &question, watch, stop.as_mut()).await?;

  let watch = watch.filter(|_| question.addressee == QuestionAddressee::Supervisor);

  wait_on(client, receiver, question, watch, stop).await
}
