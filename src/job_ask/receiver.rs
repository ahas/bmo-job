//! The receiver as the verb reaches it: the order to the room's supervisor, the notice it becomes and the private
//! room of a person.

use std::path::{Path, PathBuf};

use bmo_job_client::Question;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tool_call::credential::{self, identity_key};

use super::room::Destination;
use crate::again::Unanswered;
use crate::relations::NAMESPACE;

// The receiver's code for a person it finds no private room for.
const PRIVATE_ROOM_MISSING: &str = "private-room-missing";

/// What a call to the receiver came to short of its answer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReceiverFailure {
  /// Nothing answered at its address, the connection broke, or it answered a 5xx: no answer, so the call is made
  /// again.
  #[error("the receiver gave no answer: {0}")]
  Unanswered(String),
  /// The receiver answered, refusing or with an answer that does not read.
  #[error("{0}")]
  Answered(String),
}

impl Unanswered for ReceiverFailure {
  fn is_unanswered(&self) -> bool {
    matches!(self, Self::Unanswered(_))
  }
}

// What a request to the receiver was answered, its answer where its status is a success: a 5xx is no answer, any other
// status a refusal of `route`.
async fn receiver_answer(
  sent: reqwest::Result<reqwest::Response>,
  route: &str,
) -> Result<reqwest::Response, ReceiverFailure> {
  let answer = sent.map_err(|why| ReceiverFailure::Unanswered(why.to_string()))?;

  checked(answer, route).await
}

// An answer of the receiver's kept where its status is a success: a 5xx is no answer, any other status a refusal
// of `route`.
async fn checked(answer: reqwest::Response, route: &str) -> Result<reqwest::Response, ReceiverFailure> {
  let status = answer.status();

  if status.is_server_error() {
    return Err(ReceiverFailure::Unanswered(format!("it answered {} to {route}", status.as_u16())));
  }

  if !status.is_success() {
    let said = answer.text().await.unwrap_or_default();

    return Err(ReceiverFailure::Answered(format!(
      "the receiver answered {} to {route}: {said}",
      status.as_u16()
    )));
  }

  Ok(answer)
}

/// Where an order to the room's supervisor stands (the receiver's `GET /instructions/{id}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
  /// Pending or handed: no turn has finished with it yet.
  Waiting,
  /// The round that carried it ended after the turn that took it ended.
  Delivered,
  /// Let go untaken: no turn will ever take it.
  LetGo,
}

/// The notice a question was last put before the room's supervisor with, the last reply before that notice, and how
/// many times the supervisor was woken again on it: kept on the question as its `toldAs`, so a rerun of the same ask
/// watches it, and counts its wakes, as the first run did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
  pub notice: i64,
  pub since: Option<i64>,
  #[serde(default)]
  pub wakes: u32,
}

impl Watch {
  /// The watch a question keeps, where it keeps one this verb wrote.
  pub fn kept(question: &Question) -> Option<Self> {
    question.told_as.as_deref().and_then(|kept| serde_json::from_str(kept).ok())
  }
}

/// The receiver as this verb reaches it: where the words are handed to the room's supervisor.
#[derive(Clone)]
pub struct Receiver {
  url: String,
  token: String,
  old_token: Option<String>,
  http: reqwest::Client,
}

impl Receiver {
  pub fn new(url: &str, token: &str) -> Self {
    Self {
      url: url.trim_end_matches('/').to_owned(),
      token: token.trim().to_owned(),
      old_token: None,
      // The road is the base's: the receiver's socket beside its port where one answers here.
      http: bmo_app_transport::apply(reqwest::Client::builder(), url)
        .build()
        .expect("a client with no TLS always builds"),
    }
  }

  /// The same receiver asked under `key`, the job service's own, with the token it held behind it for a call the
  /// receiver refuses. No key leaves the calls as they were.
  pub fn keyed(mut self, key: Option<String>) -> Self {
    if let Some(key) = key.filter(|key| *key != self.token) {
      self.old_token = Some(std::mem::replace(&mut self.token, key));
    }

    self
  }

  /// The receiver as the run's environment names it, else as its env file under the data root does, asked under the
  /// job service's key where the data root holds one.
  pub fn of_process(data_root: &Path) -> Result<Self, String> {
    let key = identity_key(data_root, NAMESPACE);
    let named = |name: &str| {
      std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
    };

    if let Some(url) = named("BMO_RECEIVER_URL") {
      let token = named("BMO_RECEIVER_TOKEN")
        .or_else(|| named("BMO_RECEIVER_TOKEN_FILE").and_then(|file| std::fs::read_to_string(file).ok()))
        .ok_or(
          "BMO_RECEIVER_URL names the receiver but no BMO_RECEIVER_TOKEN or BMO_RECEIVER_TOKEN_FILE does",
        )?;

      return Ok(Self::new(&url, &token).keyed(key));
    }

    let file: PathBuf = data_root.join("env/receiver.env");
    let kept = std::fs::read_to_string(&file)
      .map_err(|why| format!("the receiver's address is named nowhere: {}: {why}", file.display()))?;
    let value = |name: &str| {
      kept.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;

        (key.trim() == name).then(|| value.trim().trim_matches(['"', '\'']).to_owned())
      })
    };
    let url =
      value("RECEIVER_ADDRESS").ok_or_else(|| format!("{} names no RECEIVER_ADDRESS", file.display()))?;
    let token =
      value("RECEIVER_TOKEN").ok_or_else(|| format!("{} names no RECEIVER_TOKEN", file.display()))?;

    Ok(Self::new(&url, &token).keyed(key))
  }

  // One request under the receiver's first bearer, once more under the old token where the key is refused.
  async fn sent(&self, request: reqwest::RequestBuilder) -> reqwest::Result<reqwest::Response> {
    credential::send(request.bearer_auth(&self.token), self.old_token.as_deref(), "the receiver").await
  }

  /// An account's private room, as the receiver's `GET /accounts/{account}/private-room` names it; none where it
  /// answers `private-room-missing`.
  pub async fn private_room(&self, account: i64) -> Result<Option<i64>, ReceiverFailure> {
    let route = "GET /accounts/{account}/private-room";
    let answer = self
      .sent(self.http.get(format!("{}/accounts/{account}/private-room", self.url)))
      .await
      .map_err(|why| ReceiverFailure::Unanswered(why.to_string()))?;

    if answer.status() == reqwest::StatusCode::NOT_FOUND {
      let said: Value = answer.json().await.unwrap_or(Value::Null);

      if said["code"].as_str() == Some(PRIVATE_ROOM_MISSING) {
        return Ok(None);
      }

      return Err(ReceiverFailure::Answered(format!("the receiver answered 404 to {route}: {said}")));
    }

    let answer = checked(answer, route).await?;
    let found: Value = answer
      .json()
      .await
      .map_err(|why| ReceiverFailure::Answered(format!("the receiver's {route} does not read: {why}")))?;

    found["room"]
      .as_i64()
      .map(Some)
      .ok_or_else(|| ReceiverFailure::Answered(format!("the receiver's {route} names no room")))
  }

  /// An order queued for the room's supervisor, told in the voice of the supervisor the destination names where
  /// that answers the room: the instruction's number where the receiver answers one.
  pub async fn order(
    &self,
    at: &Destination<'_>,
    kind: &str,
    number: i64,
    summary: &str,
    order: &str,
  ) -> Result<Option<i64>, ReceiverFailure> {
    let request = self.http.post(format!("{}/instructions", self.url)).json(&json!({
      "room": at.room,
      "said": { "order": order },
      "agentName": at.voice,
      "sort": "job",
      "kind": format!("{kind}:{number}"),
      "summary": summary,
      "events": [format!("{kind}:#{number}")],
      "run": Value::Null,
    }));
    let answer = receiver_answer(self.sent(request).await, "POST /instructions").await?;
    let kept: Value = answer.json().await.unwrap_or(Value::Null);

    Ok(kept["id"].as_i64())
  }

  /// A pending order withdrawn, where it has not reached the supervisor yet.
  pub async fn withdraw(&self, id: i64) -> Result<(), ReceiverFailure> {
    let answer = self.sent(self.http.delete(format!("{}/instructions/{id}", self.url))).await;

    receiver_answer(answer, "DELETE /instructions/{id}").await.map(|_| ())
  }

  // The order taken back as a courtesy to the supervisor: what the job is told stands whether or not this lands,
  // and one that does not is said.
  pub(super) async fn take_back(&self, id: i64) {
    if let Err(why) = self.withdraw(id).await {
      eprintln!("ask: the order #{id} queued for the supervisor was not withdrawn: {why}");
    }
  }

  /// Where an order stands as the receiver reads it back: still waiting for a turn, delivered once the round that
  /// carried it ended after its turn ended, or let go untaken, which it answers as gone.
  pub async fn notice(&self, id: i64) -> Result<Notice, ReceiverFailure> {
    let answer = self
      .sent(self.http.get(format!("{}/instructions/{id}", self.url)))
      .await
      .map_err(|why| ReceiverFailure::Unanswered(why.to_string()))?;

    if answer.status() == reqwest::StatusCode::NOT_FOUND {
      return Ok(Notice::LetGo);
    }

    let answer = checked(answer, "GET /instructions").await?;
    let kept: Value = answer.json().await.map_err(|why| ReceiverFailure::Unanswered(why.to_string()))?;

    Ok(match kept["state"].as_str() {
      Some("delivered") => Notice::Delivered,
      _ => Notice::Waiting,
    })
  }
}
