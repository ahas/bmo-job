//! The wait for a question to be settled: the replies read, a supervisor that did not take it up woken again, and
//! the question withdrawn where the run is told to stop.

use std::future::Future;
use std::time::Duration;

use bmo_job_client::{
  ClientFailure, JobClient, NewReply, Page, Question, QuestionAddressee, QuestionChange, QuestionState,
  Reply, ReplySource, WaitQuery,
};

use super::receiver::{Notice, Receiver, Watch};
use super::room::{Destination, told_room, told_voice};
use super::words::{Line, heard_message, order_kind, order_line, settled_ending, wall_now};
use super::{Ending, MOST, closed, gone};
use crate::again::{Halt, Rests, until_answered};

// How long one read of the replies is held open; the wait goes on past it. While the supervisor's notice is
// watched, a read is held shorter, and no longer than the first rest before a wake, so a turn that ended with no
// word on the question is read soon after.
const HELD_OPEN_MS: i64 = 60_000;

const WATCHING_MS: i64 = 15_000;

// How often a supervisor that did not take a question up is woken again, the first rest before a wake when the
// run's environment names none, and the variable that names one (docs/cli.md, 「`bmo-job job ask`」).
pub(super) const MOST_WAKES: u32 = 6;

const FIRST_WAKE_MS: u64 = 60_000;

const WAKE_VARIABLE: &str = "BMO_JOB_ASK_WAKE_MS";

// The notice a question the supervisor holds was put before it with, kept on the question so a rerun watches it.
// Keeping it is the rerun's help and no condition of this wait: a service that refuses it is said and passed by.
// Told to stop meanwhile, the run withdraws the question and takes the notice back, as a stop in the wait does.
pub(super) async fn kept_watch(
  client: &JobClient,
  receiver: &Receiver,
  question: &Question,
  watch: Option<Watch>,
  stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<(), String> {
  let Some(watch) = watch.filter(|_| question.addressee == QuestionAddressee::Supervisor) else {
    return Ok(());
  };
  let change = QuestionChange {
    told_as: serde_json::to_string(&watch).ok(),
    ..QuestionChange::default()
  };

  match until_answered("ask", stop, || client.change_question(question.id, &change)).await {
    Ok(_) => Ok(()),
    Err(Halt::Answered(why)) => {
      eprintln!("ask: the notice of question #{} was not kept on it: {why}", question.id);

      Ok(())
    }
    Err(Halt::Stopped) => Err(withdrawn(client, receiver, question.id, Some(watch.notice)).await),
  }
}

// Whether the supervisor did not take up the question its notice put before it: the notice was let go untaken,
// or the round that carried it ended after its turn ended while no word of the supervisor's stands on the question
// past the last reply before the notice (docs/cli.md, 「`bmo-job job ask`」).
async fn not_taken_up(
  client: &JobClient,
  receiver: &Receiver,
  id: i64,
  watch: Watch,
) -> Result<bool, String> {
  match receiver.notice(watch.notice).await.map_err(|why| why.to_string())? {
    Notice::Waiting => Ok(false),
    Notice::LetGo => Ok(true),
    Notice::Delivered => {
      let mut query = WaitQuery {
        wait_ms: None,
        after: watch.since,
        limit: Some(MOST),
      };

      loop {
        let page = client.replies(id, &query).await.map_err(|why| why.to_string())?;

        if page.items.iter().any(|reply| reply.source == ReplySource::Supervisor) {
          return Ok(false);
        }

        query.after = page.items.last().map(|reply| reply.id);

        if !page.more {
          return Ok(true);
        }
      }
    }
  }
}

// The first rest before the supervisor is woken again, in milliseconds: what the run's environment names, or a
// minute.
fn first_wake_ms() -> u64 {
  std::env::var(WAKE_VARIABLE)
    .ok()
    .and_then(|named| named.trim().parse::<u64>().ok())
    .filter(|ms| *ms > 0)
    .unwrap_or(FIRST_WAKE_MS)
}

// The rest before the supervisor is woken again on a question it has been woken on `wakes` times: the first rest,
// doubled for each wake before.
fn wake_rest(wakes: u32) -> Duration {
  Duration::from_millis(first_wake_ms().saturating_mul(1 << wakes.min(16)))
}

// A question its supervisor did not take up, handed to the room's supervisor anew as `question-for-supervisor`, never
// to the owner (docs/cli.md, 「`bmo-job job ask`」): the watch on the new notice, its count of wakes one more. A
// receiver that refuses the order counts the wake as made, so the next rest is longer.
async fn woken(
  client: &JobClient,
  receiver: &Receiver,
  question: &Question,
  watched: Watch,
  heard_through: Option<i64>,
  mut stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<Watch, String> {
  let id = question.id;
  let wakes = watched.wakes + 1;
  let room = told_room(question)
    .ok_or_else(|| format!("ask: question #{id} stands in no room, so its supervisor cannot be woken"))?;
  let item = question.item_id.unwrap_or_default();
  let voice = match told_voice(client, item, stop.as_mut()).await {
    Ok(voice) => voice,
    Err(()) => return Err(withdrawn(client, receiver, id, None).await),
  };
  let order = order_line(question, item, wall_now(), Line::Woken(wakes));
  let summary = format!("Question #{id} still awaits the supervisor");
  let kind = order_kind(QuestionAddressee::Supervisor);
  let at = Destination {
    room,
    voice: voice.as_deref(),
  };
  let ordered =
    until_answered("ask", stop.as_mut(), || receiver.order(&at, kind, id, &summary, &order)).await;
  let since = heard_through.max(watched.since);

  match ordered {
    Ok(Some(notice)) => {
      let watch = Watch {
        notice,
        since,
        wakes,
      };

      kept_watch(client, receiver, question, Some(watch), stop).await?;
      eprintln!(
        "ask: the supervisor did not take up question #{id} (its notice was let go untaken, or the turn that took it ended with no word on it), so it is woken again, {wakes} of {MOST_WAKES}; the question stays with it"
      );

      Ok(watch)
    }
    Ok(None) => Ok(Watch { wakes, ..watched }),
    Err(Halt::Answered(why)) => {
      eprintln!("ask: the supervisor could not be woken again on question #{id}: {why}");

      Ok(Watch { wakes, ..watched })
    }
    Err(Halt::Stopped) => Err(withdrawn(client, receiver, id, None).await),
  }
}

// The job's words that ask nothing, written on the question and handed to nobody, and the same question waited on
// again: the notice kept on it is watched as it stood, so the acknowledgement wakes nobody and asks no word.
pub(super) async fn acknowledged(
  client: &JobClient,
  receiver: &Receiver,
  question: Question,
  say: &str,
  mut stop: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Result<Ending, String> {
  let said = NewReply {
    choice: None,
    text: say.to_owned(),
    actor_name: question.asker_name.clone(),
    settles: Some(false),
  };

  match until_answered("ask", stop.as_mut(), || client.reply(question.id, &said)).await {
    Ok(_) => {}
    Err(Halt::Answered(why)) => return Err(format!("ask: {why}")),
    Err(Halt::Stopped) => return stopped(client, receiver, question.id, None).await,
  }

  let watch = Watch::kept(&question).filter(|_| question.addressee == QuestionAddressee::Supervisor);

  wait_on(client, receiver, question, watch, stop).await
}

// The run told to stop: the question withdrawn and what was queued for it taken back.
pub(super) async fn stopped(
  client: &JobClient,
  receiver: &Receiver,
  id: i64,
  told: Option<i64>,
) -> Result<Ending, String> {
  Err(withdrawn(client, receiver, id, told).await)
}

// The question withdrawn as the run was told to stop, what was queued for it taken back, and what the job is told.
pub(super) async fn withdrawn(
  client: &JobClient,
  receiver: &Receiver,
  id: i64,
  told: Option<i64>,
) -> String {
  let closing = closed(client, id, QuestionState::Withdrawn).await;

  if let Some(told) = told {
    receiver.take_back(told).await;
  }

  let left = closing
    .err()
    .map_or_else(String::new, |failed| format!("; withdrawing it failed: {failed}"));

  format!("ask: the run was told to stop, and question #{id} is withdrawn unanswered{left}")
}

// The question and its replies read until the supervisor or a person settles it, or one of them talks. A stop
// withdraws it. While the supervisor holds it, its notice is read too: a supervisor that did not take it up is woken
// again after a rest that doubles with each wake, and past the last wake nobody is; the question stays with the
// supervisor either way. A service that does not answer is asked again, since a restart is no answer, and so is
// keeping where the job heard through; a service that no longer holds the question ends the wait.
pub(super) async fn wait_on(
  client: &JobClient,
  receiver: &Receiver,
  question: Question,
  watch: Option<Watch>,
  stop: impl Future<Output = ()>,
) -> Result<Ending, String> {
  let mut question = question;
  let mut watch = watch;
  let mut after = question.heard_through;
  let mut stop = std::pin::pin!(stop);
  let mut rests = Rests::default();
  let watching_ms = i64::try_from(first_wake_ms()).map_or(WATCHING_MS, |first| first.min(WATCHING_MS));
  // When the supervisor that did not take the question up is woken again, once a rest has passed.
  let mut wake_at: Option<tokio::time::Instant> = None;

  loop {
    let id = question.id;
    let told = watch.map(|watched| watched.notice);

    if question.addressee == QuestionAddressee::Supervisor
      && let Some(watched) = watch
    {
      let read = tokio::select! {
        () = &mut stop => return stopped(client, receiver, id, told).await,
        read = not_taken_up(client, receiver, id, watched) => read,
      };

      match read {
        Ok(false) => wake_at = None,
        Ok(true) if watched.wakes >= MOST_WAKES => {
          eprintln!(
            "ask: the supervisor was woken {MOST_WAKES} times on question #{id} and has not taken it up; it stays with the supervisor, and nobody is woken again"
          );
          watch = None;

          continue;
        }
        Ok(true) => {
          let at = *wake_at.get_or_insert_with(|| tokio::time::Instant::now() + wake_rest(watched.wakes));

          if tokio::time::Instant::now() >= at {
            watch = Some(woken(client, receiver, &question, watched, after, stop.as_mut()).await?);
            wake_at = None;

            continue;
          }
        }
        Err(why) => {
          eprintln!("ask: the supervisor's notice of question #{id} was not read: {why}; reading it again");
          tokio::select! {
            () = &mut stop => return stopped(client, receiver, id, told).await,
            () = tokio::time::sleep(rests.take()) => {}
          }

          continue;
        }
      }
    }

    // A read is held shorter while the notice is watched, and no longer than until a wake is due.
    let hold = match (watch.is_some(), wake_at) {
      (false, _) => HELD_OPEN_MS,
      (true, None) => watching_ms,
      (true, Some(at)) => {
        let left = at.saturating_duration_since(tokio::time::Instant::now()).as_millis();

        i64::try_from(left).unwrap_or(watching_ms).clamp(1, watching_ms)
      }
    };
    let looked = tokio::select! {
      () = &mut stop => return stopped(client, receiver, id, told).await,
      looked = look(client, id, after, question.addressee, hold) => looked,
    };
    let (current, page) = match looked {
      Ok(Some(looked)) => {
        rests = Rests::default();
        looked
      }
      Ok(None) => {
        return Err(format!("ask: question #{id} was closed unanswered, and no answer is coming"));
      }
      Err(failure) if gone(&failure) => {
        return Err(format!("ask: the service no longer holds question #{id}"));
      }
      Err(failure) => {
        eprintln!("ask: {failure}; asking again");
        tokio::select! {
          () = &mut stop => return stopped(client, receiver, id, told).await,
          () = tokio::time::sleep(rests.take()) => {}
        }

        continue;
      }
    };

    // The supervisor put it to the owner: its notice is done with, and their answer is waited on.
    if question.addressee == QuestionAddressee::Supervisor && current.addressee == QuestionAddressee::Person
    {
      if let Some(notice) = watch.take().map(|watched| watched.notice) {
        receiver.take_back(notice).await;
      }

      eprintln!("ask: the supervisor put question #{id} to the owner; waiting on their answer");
    }

    // The supervisor took it back from the owner: it holds it itself, so there is no notice to watch.
    if question.addressee == QuestionAddressee::Person && current.addressee == QuestionAddressee::Supervisor
    {
      eprintln!("ask: the supervisor took question #{id} back from the owner; waiting on it");
    }

    let asker = question.asker_name.clone();
    let told = watch.map(|watched| watched.notice);
    question = current;

    let mut heard = vec![];

    for reply in page.items {
      after = Some(reply.id);

      if reply.settles {
        if let Some(told) = told {
          receiver.take_back(told).await;
        }

        return Ok(settled_ending(&reply));
      }

      if reply.actor_name != asker {
        heard.push(reply);
      }
    }

    if !heard.is_empty() {
      let change = QuestionChange {
        heard_through: after,
        ..QuestionChange::default()
      };

      return match until_answered("ask", stop.as_mut(), || client.change_question(id, &change)).await {
        Ok(_) => Ok(Ending::Talk(heard_message(id, &heard))),
        Err(Halt::Answered(why)) => Err(format!("ask: {why}")),
        Err(Halt::Stopped) => stopped(client, receiver, id, told).await,
      };
    }
  }
}

// One look at the question: none where it was closed unanswered, else the question as it stands and the replies
// past the cursor, the read held open for a while where none stands yet and the question is still put to whom the
// wait last saw it put to, so a move to the owner is told at once.
async fn look(
  client: &JobClient,
  id: i64,
  after: Option<i64>,
  holding: QuestionAddressee,
  hold_ms: i64,
) -> Result<Option<(Question, Page<Reply>)>, ClientFailure> {
  let current = client.question(id).await?;

  if matches!(current.state, QuestionState::Withdrawn | QuestionState::Unsent) {
    return Ok(None);
  }

  let query = WaitQuery {
    wait_ms: (current.addressee == holding).then_some(hold_ms),
    after,
    limit: None,
  };

  client.replies(id, &query).await.map(|page| Some((current, page)))
}
