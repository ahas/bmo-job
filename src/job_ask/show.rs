//! A question, or an item's questions, read and waited on for nothing.

use bmo_job_client::{ClientFailure, JobClient, Question, QuestionQuery, QuestionState};
use serde::Serialize;

use super::words::settled_answer;
use super::{MOST, settling_reply};

/// What `--show` reads: one question by its number, or every question asked about an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
  Question(i64),
  Item(i64),
}

/// A question as a caller reads it: the question as the service keeps it, and the line a person settled it with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
  #[serde(flatten)]
  pub question: Question,
  pub answer: Option<String>,
}

/// The questions `--show` names, read once: nothing is opened, waited on or told.
pub async fn show(client: &JobClient, shown: Shown) -> Result<Vec<Reading>, String> {
  let questions = match shown {
    Shown::Question(id) => {
      vec![client.question(id).await.map_err(|why| format!("ask: question #{id}: {why}"))?]
    }
    Shown::Item(item) => {
      client.item(item).await.map_err(|why| format!("ask: item #{item}: {why}"))?;
      item_questions(client, item, None)
        .await
        .map_err(|why| format!("ask: item #{item}: {why}"))?
    }
  };
  let mut readings = Vec::with_capacity(questions.len());

  for question in questions {
    let answer = match question.state {
      QuestionState::Answered => settling_reply(client, question.id)
        .await
        .map_err(|why| format!("ask: question #{}: {why}", question.id))?
        .map(|reply| settled_answer(&reply)),
      _ => None,
    };

    readings.push(Reading { question, answer });
  }

  Ok(readings)
}

// The questions asked about an item, in key order: those in `states` where it names some, else every one.
pub(super) async fn item_questions(
  client: &JobClient,
  item: i64,
  states: Option<&str>,
) -> Result<Vec<Question>, ClientFailure> {
  let mut query = QuestionQuery {
    item_id: Some(item),
    state: states.map(str::to_owned),
    limit: Some(MOST),
    ..QuestionQuery::default()
  };
  let mut questions = Vec::new();

  loop {
    let page = client.questions(&query).await?;

    query.after = page.items.last().map(|question| question.id);
    questions.extend(page.items);

    if !page.more {
      return Ok(questions);
    }
  }
}
