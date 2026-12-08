//! Who reaches what, as the account service's relations answer it (docs/api.md, "Access"): the service names
//! each thing it keeps as a relation object, writes the person an item is for as its owner, and asks whether the
//! person a call acts for holds a relation on what the call touches. It keeps no permission rule of its own, and
//! a check the account service does not answer allows nothing. The platform mode decides here alone whether
//! anything is judged: standalone holds every relation without asking and writes none; console asks the account
//! service, and allows nothing it does not answer as held.

use bmo_job_client::Code;
use serde::{Deserialize, Serialize};

use crate::platform_mode::PlatformMode;
use crate::refusal::Refusal;

/// Owning an item: written for the person its work is for.
pub const OWNER: &str = "owner";
/// Changing a thing; owning it, and governing it, are also editing it.
pub const EDITOR: &str = "editor";
/// Reading a thing; editing it is also reading it.
pub const VIEWER: &str = "viewer";

/// An item.
pub fn item_object(id: i64) -> String {
  format!("job/item:{id}")
}

/// A queue.
pub fn queue_object(name: &str) -> String {
  format!("job/queue:{name}")
}

/// The service as a whole: what no item or queue stands for, such as the event stream, subscriptions, scopes
/// and label values.
pub const SERVICE_OBJECT: &str = "job/service:root";

/// A person as a subject.
pub fn user(account: i64) -> String {
  format!("user:{account}")
}

/// One relation: a subject, a relation and an object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tuple {
  pub subject: String,
  pub relation: &'static str,
  pub object: String,
}

impl Tuple {
  /// The person of `account` in `relation` to `object`.
  pub fn person(account: i64, relation: &'static str, object: String) -> Self {
    Self {
      subject: user(account),
      relation,
      object,
    }
  }
}

/// How relations are judged: by nobody in standalone mode, by the account service in console mode, where the
/// settings name one, and the client its calls travel on.
#[derive(Debug, Clone)]
pub struct Relations {
  judging: Judging,
}

#[derive(Debug, Clone)]
enum Judging {
  Standalone,
  Console(Option<Reach>),
}

#[derive(Debug, Clone)]
struct Reach {
  address: String,
  token: String,
  http: reqwest::Client,
}

impl Relations {
  /// The relations of `mode`: in console mode the account service `accounts` names, its address and token.
  pub fn of(mode: PlatformMode, accounts: Option<(&str, &str)>) -> Self {
    match (mode, accounts) {
      (PlatformMode::Standalone, _) => Self::standalone(),
      (PlatformMode::Console, Some((address, token))) => Self::at(address, token),
      (PlatformMode::Console, None) => Self::none(),
    }
  }

  /// Standalone mode: every relation holds without asking, and none is written.
  pub fn standalone() -> Self {
    Self {
      judging: Judging::Standalone,
    }
  }

  /// Console mode with no account service: every call made for a person is answered as unchecked.
  pub fn none() -> Self {
    Self {
      judging: Judging::Console(None),
    }
  }

  /// Console mode with the account service at `address`, called with `token` on the road the transport gives that
  /// address. A blank address or token names no account service.
  pub fn at(address: &str, token: &str) -> Self {
    let address = address.trim().trim_end_matches('/').to_owned();
    let token = token.trim().to_owned();
    if address.is_empty() || token.is_empty() {
      return Self::none();
    }
    let http = bmo_app_transport::apply(reqwest::Client::builder().no_proxy(), &address)
      .build()
      .unwrap_or_default();
    Self {
      judging: Judging::Console(Some(Reach {
        address,
        token,
        http,
      })),
    }
  }

  fn reach(&self) -> Result<&Reach, Refusal> {
    match &self.judging {
      Judging::Console(Some(reach)) => Ok(reach),
      Judging::Console(None) | Judging::Standalone => Err(unchecked(
        "No account service is named in the settings ([accounts]), so no person's call is checked.",
      )),
    }
  }

  /// Whether each relation holds, in the order asked.
  pub async fn checks(&self, asked: &[Tuple]) -> Result<Vec<bool>, Refusal> {
    #[derive(Serialize)]
    struct Checks<'a> {
      checks: &'a [Tuple],
    }
    #[derive(Deserialize)]
    struct Allowed {
      allowed: Vec<bool>,
    }
    if asked.is_empty() {
      return Ok(Vec::new());
    }
    if let Judging::Standalone = self.judging {
      return Ok(vec![true; asked.len()]);
    }
    let reach = self.reach()?;
    let answer = reach
      .http
      .post(format!("{}/relations/checks", reach.address))
      .bearer_auth(&reach.token)
      .json(&Checks { checks: asked })
      .send()
      .await
      .and_then(reqwest::Response::error_for_status)
      .map_err(|error| {
        unchecked(&format!("The account service did not answer a relation check: {error}."))
      })?;
    let answer: Allowed = answer.json().await.map_err(|error| {
      unchecked(&format!("The account service's answer to a check does not read: {error}."))
    })?;
    if answer.allowed.len() != asked.len() {
      return Err(unchecked("The account service answered a different number of checks than were asked."));
    }
    Ok(answer.allowed)
  }

  /// Whether the person of `account` holds `relation` on `object`.
  pub async fn holds(&self, account: i64, relation: &'static str, object: String) -> Result<bool, Refusal> {
    Ok(
      self
        .checks(&[Tuple::person(account, relation, object)])
        .await?
        .first()
        .copied()
        .unwrap_or(false),
    )
  }

  /// Lets the call on only where the person of `account` holds `relation` on `object`; `what` names the thing in
  /// the refusal.
  pub async fn require(
    &self,
    account: i64,
    relation: &'static str,
    object: String,
    what: &str,
  ) -> Result<(), Refusal> {
    if self.holds(account, relation, object.clone()).await? {
      return Ok(());
    }
    Err(forbidden(account, relation, &object, what))
  }

  /// Writes one relation, and answers whether it was written: standalone mode keeps no relation and writes none.
  /// One that stands already changes nothing.
  pub async fn write(&self, tuple: &Tuple) -> Result<bool, Refusal> {
    if let Judging::Standalone = self.judging {
      return Ok(false);
    }
    let reach = self.reach()?;
    reach
      .http
      .put(format!("{}/relations", reach.address))
      .bearer_auth(&reach.token)
      .json(tuple)
      .send()
      .await
      .and_then(reqwest::Response::error_for_status)
      .map(|_| true)
      .map_err(|error| {
        unchecked(&format!(
          "The account service did not write that {} is {} of {}: {error}.",
          tuple.subject, tuple.relation, tuple.object
        ))
      })
  }
}

fn unchecked(sentence: &str) -> Refusal {
  Refusal::new(Code::AccessUnchecked, sentence)
    .next("Ask again once the account service answers; until then no call made for a person is allowed.")
}

/// The refusal of a call the person of `account` may not make, for want of `relation` on `object`.
pub fn forbidden(account: i64, relation: &'static str, object: &str, what: &str) -> Refusal {
  Refusal::new(
    Code::Forbidden,
    format!("The person of account {account} does not hold {relation} on {what} ({object})."),
  )
  .who_may(format!(
    "Whoever holds {relation} on {object} in the account service: its owner, and whoever governs that owner."
  ))
  .next("Ask its owner, or whoever governs it, to grant the relation in the account service.")
}
