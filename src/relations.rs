//! Who reaches what, as the account service's relations answer it (docs/api.md, "Access"): the service names
//! each thing it keeps as a relation object, writes the person an item is for as its owner, and asks whether the
//! person a call acts for holds a relation on what the call touches. It keeps no permission rule of its own, and
//! a check the account service does not answer allows nothing. The platform mode decides here alone whether
//! anything is judged: standalone holds every relation without asking and writes none; console asks the account
//! service, and allows nothing it does not answer as held.

use std::time::Duration;

use bmo_app_service::{CALLER_KEY, Chain, Designed, Verdict};
use bmo_job_client::Code;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::platform_mode::PlatformMode;
use crate::refusal::Refusal;

/// Owning an item: written for the person its work is for.
pub const OWNER: &str = "owner";
/// Changing a thing; owning it, and governing it, are also editing it.
pub const EDITOR: &str = "editor";
/// Reading a thing; editing it is also reading it.
pub const VIEWER: &str = "viewer";
/// Belonging to a group; it stands alone, and implies nothing else.
pub const MEMBER: &str = "member";
/// The right of a service to act for the people of a kind.
pub const ACT_FOR: &str = "act_for";

/// The namespace this service's objects, its declaration and its key stand under.
pub const NAMESPACE: &str = "job";

/// An item.
pub fn item_object(id: i64) -> String {
  format!("job/item:{id}")
}

/// A queue.
pub fn queue_object(name: &str) -> String {
  format!("job/queue:{name}")
}

/// A goal.
pub fn goal_object(id: &str) -> String {
  format!("job/goal:{id}")
}

/// A tag.
pub fn tag_object(id: &str) -> String {
  format!("job/tag:{id}")
}

/// Every tag: what a list or a new tag, which name no one tag, is judged on where a unit makes it.
pub const TAGS_OBJECT: &str = "job/tag:*";

/// Every goal: what a list or a new goal, which name no one goal, is judged on where a unit makes it.
pub const GOALS_OBJECT: &str = "job/goal:*";

/// The service as a whole: what no item or queue stands for, such as the event stream, subscriptions, scopes
/// and label values.
pub const SERVICE_OBJECT: &str = "job/service:root";

/// Every item: what a call that names no one item, as a list or a raise, is judged on where a unit makes it.
pub const ITEMS_OBJECT: &str = "job/item:*";

/// Every queue: what a list of queues is judged on where a unit makes it.
pub const QUEUES_OBJECT: &str = "job/queue:*";

/// The readiness the health route answers.
pub const HEALTH_OBJECT: &str = "job/health:root";

/// The units that speak as the supervisor of the work stand as its members.
pub const SUPERVISOR_OBJECT: &str = "job/role:supervisor";

/// The people of this service a unit acts for: the person of `account`.
pub fn person_object(account: i64) -> String {
  format!("{NAMESPACE}/user:{account}")
}

/// A person as a subject.
pub fn user(account: i64) -> String {
  format!("user:{account}")
}

/// The subject of the platform's own, which owns what no person does.
pub const SYSTEM: &str = "system:root";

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

  /// The platform's own subject in `relation` to `object`.
  pub fn system(relation: &'static str, object: String) -> Self {
    Self {
      subject: SYSTEM.to_owned(),
      relation,
      object,
    }
  }

  /// `account` the owner of `object`, or the platform where the object is no person's.
  pub fn owner(account: Option<i64>, object: String) -> Self {
    match account {
      Some(account) => Self::person(account, OWNER, object),
      None => Self::system(OWNER, object),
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
  /// The key the service calls the account service under, where it holds one.
  key: Option<String>,
  http: reqwest::Client,
  chain: Chain,
}

/// Why a relation was not written, each with the refusal it is answered with.
#[derive(Debug, Clone)]
pub enum Unwritten {
  /// The account service knows no user or organisation the tuple names, so asking again changes nothing.
  NoSubject(Refusal),
  /// The account service gave no such answer, and the write may be taken later.
  Unchecked(Refusal),
}

impl From<Unwritten> for Refusal {
  fn from(unwritten: Unwritten) -> Self {
    match unwritten {
      Unwritten::NoSubject(refusal) | Unwritten::Unchecked(refusal) => refusal,
    }
  }
}

/// How long one call to the account service waits for an answer.
const WAIT: Duration = Duration::from_secs(15);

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
    let chain = Chain::new(&address, &token, NAMESPACE, WAIT)
      .with_road(|builder, address| bmo_app_transport::apply(builder.no_proxy(), address));
    Self {
      judging: Judging::Console(Some(Reach {
        address,
        token,
        key: None,
        http,
        chain,
      })),
    }
  }

  /// The same relations with every call to the account service made under `key`, the service's own, which the
  /// account service takes for the namespace `job` and allows to write the objects of that namespace alone. No key
  /// leaves the calls as they were.
  pub fn keyed(mut self, key: Option<String>) -> Self {
    if let Judging::Console(Some(reach)) = &mut self.judging {
      reach.key = key.map(|key| key.trim().to_owned()).filter(|key| !key.is_empty());
      reach.chain = reach.chain.clone().keyed(reach.key.clone());
    }
    self
  }

  /// Whether the account service is named, so a key a call carries can be asked about.
  pub fn names_accounts(&self) -> bool {
    matches!(self.judging, Judging::Console(Some(_)))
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
      .signed(reach.http.post(format!("{}/relations/checks", reach.address)))
      .json(&Checks { checks: asked })
      .send()
      .await
      .and_then(reqwest::Response::error_for_status)
      .map_err(|error| {
        unchecked(&format!(
          "The account service did not answer a relation check: {}.",
          with_causes(&error)
        ))
      })?;
    let answer: Allowed = answer.json().await.map_err(|error| {
      unchecked(&format!(
        "The account service's answer to a check does not read: {}.",
        with_causes(&error)
      ))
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

  /// What the account service says of the unit `key` belongs to: its namespace, and whether it holds `relation` on
  /// `object`, for the person of `acting` where one is named also whether it acts for them and they hold it. A key
  /// the account service does not know has no namespace and holds nothing; a service that does not answer is
  /// refused as unchecked, so nothing is allowed on a guess.
  pub async fn caller_holds(
    &self,
    key: &str,
    relation: &str,
    object: &str,
    acting: Option<i64>,
  ) -> Result<Verdict, Refusal> {
    let reach = self.reach()?;
    let person = acting.map(user);
    reach
      .chain
      .check_caller(key, relation, object, person.as_deref())
      .await
      .map_err(|error| unchecked(&format!("The account service did not answer a caller check: {error}.")))
  }

  /// Declares the relations of this service's design to the account service under its key, again each `pause`
  /// while the account service does not answer, and answers why where it refuses them or no key stands.
  pub async fn declare(&self, lines: &[Designed], pause: Duration) -> Result<(), String> {
    let reach = self.reach().map_err(|refusal| refusal.sentence)?;
    let Some(key) = &reach.key else {
      return Err("the service holds no key to declare its relations under".to_owned());
    };
    reach
      .chain
      .declare_when_answered(key, lines, pause)
      .await
      .map_err(|refused| refused.to_string())
  }

  /// Writes one relation, and answers whether it was written: standalone mode keeps no relation and writes none.
  /// One that stands already changes nothing.
  pub async fn write(&self, tuple: &Tuple) -> Result<bool, Unwritten> {
    if let Judging::Standalone = self.judging {
      return Ok(false);
    }
    let reach = self.reach().map_err(Unwritten::Unchecked)?;
    let refused = |why: &str| {
      unchecked(&format!(
        "The account service did not write that {} is {} of {}: {why}.",
        tuple.subject, tuple.relation, tuple.object
      ))
    };
    let answer = reach
      .signed(reach.http.put(format!("{}/relations", reach.address)))
      .json(tuple)
      .send()
      .await
      .map_err(|error| Unwritten::Unchecked(refused(&with_causes(&error))))?;
    let Err(error) = answer.error_for_status_ref() else {
      return Ok(true);
    };
    if answer.status() == StatusCode::NOT_FOUND
      && let Ok(NotWritten { code, error }) = answer.json().await
      && code == "not-found"
    {
      return Err(Unwritten::NoSubject(refused(&error)));
    }
    Err(Unwritten::Unchecked(refused(&with_causes(&error))))
  }
}

/// The body of the account service's refusal of a write.
#[derive(Deserialize)]
struct NotWritten {
  code: String,
  error: String,
}

impl Reach {
  /// The call carrying the account service's bearer, and the service's key where it holds one.
  fn signed(&self, call: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    let call = call.bearer_auth(&self.token);
    match &self.key {
      Some(key) => call.header(CALLER_KEY, key),
      None => call,
    }
  }
}

/// The error and every cause beneath it, in one line: the client's own words leave out why a call failed.
fn with_causes(error: &reqwest::Error) -> String {
  let mut words = error.to_string();
  let mut cause = std::error::Error::source(error);
  while let Some(error) = cause {
    words.push_str(": ");
    words.push_str(&error.to_string());
    cause = error.source();
  }
  words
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
