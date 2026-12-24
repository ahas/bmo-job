//! What the tool host says to a placed tool and what it answers (bmo-pocket's `docs/mcp-host.md`, 「A call」),
//! and the way this repository's tools reach the job service, the agency and the receiver.
//!
//! One call is handed on standard input as one JSON object and answered on standard output as the host's tool
//! result. A record carries the holder, the namespaces, the capabilities, the grants and the variables, and a
//! field this crate does not read is ignored rather than refused, so a newer host neither breaks a call nor has
//! to change every tool.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

pub mod acting;
pub mod credential;
pub mod item_changes;
pub mod labels;
pub mod leases;
pub mod operator;
pub mod queues;
pub mod reassign;

/// The protocol version every manifest and every handed object names.
pub const PROTOCOL: u32 = 1;

/// The name of the run's agent.
pub const AGENT_VARIABLE: &str = "BMO_RUN_AGENT";
/// The name of the room the run answers.
pub const CHAT_VARIABLE: &str = "BMO_RUN_CHAT";
/// The data root every call reads, handed in the record's variables.
pub const DATA_ROOT_VARIABLE: &str = "BMO_DATA_DIR";

/// One session's record, as much of it as these tools read. Fields the record carries and this does not name
/// are ignored.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
  #[serde(default)]
  pub holder_name: String,
  #[serde(default)]
  pub namespaces: BTreeSet<String>,
  #[serde(default)]
  pub capabilities: BTreeSet<String>,
  #[serde(default)]
  pub variables: BTreeMap<String, String>,
  /// The account the session acts for, as its issuer wrote it; none for the deployment's own callers.
  #[serde(default)]
  pub owner_account: Option<String>,
  #[serde(default)]
  pub labels: Labels,
}

/// The session's labels, as much of them as these tools read.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Labels {
  /// The folder of the place the session runs in, whose `run.json` names the current run's variables.
  #[serde(default)]
  pub place: Option<PathBuf>,
}

impl Session {
  /// A variable of the run the call is made in: the one of the run the record's place names, else the record's.
  pub fn run_variable(&self, name: &str) -> Option<String> {
    self
      .labels
      .place
      .as_deref()
      .and_then(|place| placed_variable(place, name))
      .or_else(|| self.variables.get(name).cloned())
      .filter(|value| !value.trim().is_empty())
  }
}

/// A variable of the run a place's `run.json` names: none where the file does not read, the run is a person's line
/// or the value is blank.
pub fn placed_variable(place: &Path, name: &str) -> Option<String> {
  let run: Value = serde_json::from_str(&std::fs::read_to_string(place.join("run.json")).ok()?).ok()?;

  if run.get("person").and_then(Value::as_bool) == Some(true) {
    return None;
  }

  run
    .get("env")?
    .get(name)?
    .as_str()
    .filter(|value| !value.trim().is_empty())
    .map(str::to_owned)
}

/// One call handed by the host.
#[derive(Clone, Debug, Deserialize)]
pub struct Handed {
  pub protocol: u32,
  #[serde(default)]
  pub kind: String,
  #[serde(default)]
  pub entry: String,
  #[serde(default)]
  pub arguments: Value,
  #[serde(default)]
  pub session: Session,
  /// The call's socket back into the host, where it was handed one.
  #[serde(default)]
  pub callback: Option<PathBuf>,
}

/// The host's tool result.
#[derive(Clone, Debug, Serialize)]
pub struct Answer {
  pub content: Vec<Value>,
  #[serde(rename = "isError")]
  pub is_error: bool,
  #[serde(rename = "structuredContent", skip_serializing_if = "Option::is_none")]
  pub structured: Option<Value>,
}

impl Answer {
  /// A plain text answer.
  pub fn text(text: impl Into<String>) -> Self {
    Self {
      content: vec![json!({ "type": "text", "text": text.into() })],
      is_error: false,
      structured: None,
    }
  }

  /// A reading answered as one line each, and as the object `reading.json` declares.
  pub fn lines(lines: Vec<String>) -> Self {
    let text = if lines.is_empty() { "Nothing stands there now.".to_owned() } else { lines.join("\n") };
    let structured = json!({ "lines": lines });

    Self {
      content: vec![json!({ "type": "text", "text": text })],
      is_error: false,
      structured: Some(structured),
    }
  }

  /// An answer carrying a value a program reads beside its text.
  pub fn structured(value: Value) -> Self {
    let text = serde_json::to_string_pretty(&value).unwrap_or_default();

    Self {
      content: vec![json!({ "type": "text", "text": text })],
      is_error: false,
      structured: Some(value),
    }
  }

  /// A failure saying why in English.
  pub fn refusal(why: impl Into<String>) -> Self {
    Self {
      content: vec![json!({ "type": "text", "text": why.into() })],
      is_error: true,
      structured: None,
    }
  }
}

/// The last part of a full name, `<namespace>/<name>`: the entry a manifest declares.
pub fn entry_name(entry: &str) -> &str {
  entry.rsplit('/').next().unwrap_or(entry)
}

/// The one call this process was handed, read off standard input.
fn read_handed() -> Result<Handed, String> {
  let mut text = String::new();
  std::io::stdin()
    .lock()
    .read_to_string(&mut text)
    .map_err(|why| format!("the call could not be read: {why}"))?;

  serde_json::from_str(&text).map_err(|why| format!("the call does not read: {why}"))
}

// One answer written on standard output.
fn write_answer(answer: &Answer) -> std::process::ExitCode {
  let text = match serde_json::to_string(answer) {
    Ok(text) => text,
    Err(why) => {
      eprintln!("the answer could not be written: {why}");
      return std::process::ExitCode::FAILURE;
    }
  };

  match std::io::stdout().lock().write_all(text.as_bytes()) {
    Ok(()) => std::process::ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("the answer could not be written: {why}");
      std::process::ExitCode::FAILURE
    }
  }
}

/// A tool executable's whole main: the one call read from standard input, handed to `answer` where it is a call of
/// this protocol, and its answer written on standard output.
pub async fn run_call(answer: impl AsyncFnOnce(&Handed) -> Answer) -> std::process::ExitCode {
  let handed = match read_handed() {
    Ok(handed) => handed,
    Err(why) => {
      eprintln!("{why}");
      return std::process::ExitCode::FAILURE;
    }
  };

  if handed.protocol != PROTOCOL {
    return write_answer(&Answer::refusal(format!(
      "this tool speaks protocol {PROTOCOL}, and was handed {}",
      handed.protocol
    )));
  }

  if handed.kind != "call" {
    return write_answer(&Answer::refusal(format!("this tool answers calls alone, not {}", handed.kind)));
  }

  write_answer(&answer(&handed).await)
}

/// A variable this process's environment holds, or one an env file's `KEY=value` lines hold.
pub fn variable(name: &str, file: &BTreeMap<String, String>) -> Option<String> {
  std::env::var(name)
    .ok()
    .or_else(|| file.get(name).cloned())
    .map(|value| value.trim().to_owned())
    .filter(|value| !value.is_empty())
}

/// The `KEY=value` lines of an env file, none where it does not stand. A file that stands and does not read is
/// refused naming it, rather than read as one naming nothing.
pub fn env_file(path: &Path) -> Result<BTreeMap<String, String>, String> {
  match std::fs::read_to_string(path) {
    Ok(text) => Ok(
      text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect(),
    ),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
    Err(error) => Err(format!("{} does not read: {error}", path.display())),
  }
}

/// The text a token file holds, trimmed, or none where it does not stand.
pub fn token_file(path: &Path) -> Option<String> {
  std::fs::read_to_string(path)
    .ok()
    .map(|text| text.trim().to_owned())
    .filter(|text| !text.is_empty())
}

/// The data root: the record's `BMO_DATA_DIR`, else this process's. Where neither names it, the call is refused
/// naming the variable.
pub fn data_root(session: &Session) -> Result<PathBuf, String> {
  data_root_named(session, std::env::var(DATA_ROOT_VARIABLE).ok())
}

/// `data_root` with this process's variable passed in.
pub fn data_root_named(session: &Session, process: Option<String>) -> Result<PathBuf, String> {
  session
    .variables
    .get(DATA_ROOT_VARIABLE)
    .cloned()
    .or(process)
    .map(PathBuf::from)
    .ok_or_else(|| {
      format!(
        "the data root is set nowhere: no {DATA_ROOT_VARIABLE} in the session's record or the environment"
      )
    })
}

/// An address under a listen setting, `127.0.0.1:13103` read as `http://127.0.0.1:13103`.
pub fn address(listen: &str) -> String {
  if listen.contains("://") {
    listen.trim_end_matches('/').to_owned()
  } else {
    format!("http://{}", listen.trim_end_matches('/'))
  }
}

/// The agent the call acts for: the run's, else the record's holder.
pub fn turn_agent(session: &Session) -> Option<String> {
  session
    .run_variable(AGENT_VARIABLE)
    .or_else(|| Some(session.holder_name.clone()).filter(|holder| !holder.is_empty()))
}

/// The room the run answers, where it answers one; a run of no room names `0`.
pub fn turn_room(session: &Session) -> Option<i64> {
  session
    .run_variable(CHAT_VARIABLE)
    .and_then(|room| room.trim().parse().ok())
    .filter(|room| *room != 0)
}

/// The queue a filed item waits in: the first the deployment names, `todo` otherwise.
pub fn queue_name(session: &Session) -> Result<String, String> {
  queue_name_of(&data_root(session)?)
}

fn queue_name_of(root: &Path) -> Result<String, String> {
  let file = env_file(&root.join("env/agency.env"))?;
  Ok(
    variable("BMO_JOB_QUEUES", &file)
      .and_then(|queues| queues.split(',').map(str::trim).find(|one| !one.is_empty()).map(str::to_owned))
      .unwrap_or_else(|| "todo".to_owned()),
  )
}

/// One service a tool reaches: its base address, its bearer, and the person its calls act for, where they act for
/// one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
  pub url: String,
  pub token: String,
  /// The token a call refused under `token`, the calling unit's key, is made once more under.
  pub old_token: Option<String>,
  /// The account of the person every call acts for, sent as the job service's `Acting-Account`; none where the
  /// calls are the platform's own.
  pub acting: Option<i64>,
  /// The one room whose items the calls may name, for an agent held to one; none for every other.
  pub room: Option<i64>,
}

impl Service {
  /// A service reached with `token`, its calls the platform's own.
  pub fn new(url: impl Into<String>, token: impl Into<String>) -> Self {
    Self {
      url: url.into(),
      token: token.into(),
      old_token: None,
      acting: None,
      room: None,
    }
  }

  /// A service called under `key` with `token` behind it, else under `token`; none where neither stands.
  pub fn keyed(url: impl Into<String>, key: Option<String>, token: Option<String>) -> Option<Self> {
    let (token, old_token) = credential::bearers(key, token)?;

    Some(Self {
      old_token,
      ..Self::new(url, token)
    })
  }

  /// The same service, its calls the platform's own, as a session's filing is, and an approval its run's account
  /// does not reach (`acting`).
  pub fn for_platform(&self) -> Self {
    Self {
      acting: None,
      ..self.clone()
    }
  }

  /// Whether `item` stands in the room the calls are held to; every item does where they are held to none.
  pub fn reaches(&self, item: &Value) -> bool {
    self.room.is_none_or(|room| room_of(item) == Some(room))
  }

  /// `item` where the calls reach it, else the refusal naming it.
  pub fn held(&self, item: Value) -> Result<Value, Refused> {
    if self.reaches(&item) {
      return Ok(item);
    }

    let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);

    Err(Refused::unanswered(format!(
      "item #{id} is not of this room, and this agent works the items of its own room alone"
    )))
  }

  fn authorized(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    let request = request.bearer_auth(&self.token);
    match self.acting {
      Some(account) => request.header(bmo_job_client::ACTING_HEADER, account.to_string()),
      None => request,
    }
  }
}

// The unit a hosted tool calls as: it runs inside agency's tool host.
const HOST_NAMESPACE: &str = "agency";
// The unit the job service's own verbs call another unit as.
const JOB_NAMESPACE: &str = "job";

/// The job service: its settings under the data root, and the chat caller's token where the deployment keeps
/// one, since filing and approving are the chat agent's acts. Its calls act for the account the session acts for,
/// so the account service's relations judge what they reach.
pub fn job_service(session: &Session) -> Result<Service, String> {
  let root = data_root(session)?;
  let settings_path = root.join("env/bmo-job.toml");
  let settings: toml::Table = match std::fs::read_to_string(&settings_path) {
    Ok(text) => text
      .parse()
      .map_err(|error| format!("{} does not read as TOML: {error}", settings_path.display()))?,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
    Err(error) => return Err(format!("{} does not read: {error}", settings_path.display())),
  };
  let listen = settings
    .get("server")
    .and_then(|server| server.get("listen"))
    .and_then(toml::Value::as_str);
  let url = std::env::var("BMO_JOB_URL")
    .ok()
    .filter(|url| !url.is_empty())
    .or_else(|| listen.map(address))
    .ok_or_else(|| {
      "the job service's address is set nowhere: no BMO_JOB_URL and no server.listen in env/bmo-job.toml"
        .to_owned()
    })?;
  let token = std::env::var("BMO_JOB_TOKEN")
    .ok()
    .filter(|token| !token.is_empty())
    .or_else(|| token_file(&root.join("env/job-chat.token")))
    .or_else(|| token_file(&root.join("env/job.token")));
  let service = Service::keyed(url, credential::identity_key(&root, HOST_NAMESPACE), token)
    .ok_or_else(|| "the job service's token is set nowhere".to_owned())?;
  let acting = owner_account(session)?;

  Ok(Service { acting, ..service })
}

/// The account the session's record says it acts for: none where the record names none, the deployment's own
/// caller. One it names that is no positive account is refused rather than read as the platform's own.
pub fn owner_account(session: &Session) -> Result<Option<i64>, String> {
  let Some(named) = session.owner_account.as_deref().map(str::trim).filter(|named| !named.is_empty())
  else {
    return Ok(None);
  };
  match named.parse::<i64>() {
    Ok(account) if account > 0 => Ok(Some(account)),
    _ => Err(format!(
      "the session acts for {named:?}, which is no account, so no call is made for it"
    )),
  }
}

/// The agency's control port, from its own environment file, asked under the tool host's key first.
pub fn agency_service(session: &Session) -> Result<Service, String> {
  agency_asked_by(session, HOST_NAMESPACE)
}

/// The agency's control port as a verb of the job service's own reaches it, asked under the job service's key
/// first.
pub fn agency_service_of_job(session: &Session) -> Result<Service, String> {
  agency_asked_by(session, JOB_NAMESPACE)
}

fn agency_asked_by(session: &Session, unit: &str) -> Result<Service, String> {
  let root = data_root(session)?;
  let file = env_file(&root.join("env/agency.env"))?;
  let url = variable("BMO_AGENCY_URL", &file)
    .or_else(|| variable("AGENCY_CONTROL_PORT", &file).map(|port| address(&format!("127.0.0.1:{port}"))));
  let url = url.ok_or_else(|| "the agency's address is set nowhere".to_owned())?;
  let token = variable("AGENCY_CONTROL_TOKEN", &file)
    .or_else(|| variable("AGENCY_CONTROL_TOKEN_FILE", &file).and_then(|path| token_file(Path::new(&path))));

  Service::keyed(url, credential::identity_key(&root, unit), token)
    .ok_or_else(|| "the agency's token is set nowhere".to_owned())
}

/// The receiver, from its own environment file.
pub fn receiver_service(session: &Session) -> Result<Service, String> {
  let root = data_root(session)?;
  let file = env_file(&root.join("env/receiver.env"))?;
  let url = std::env::var("BMO_RECEIVER_URL")
    .ok()
    .filter(|url| !url.is_empty())
    .or_else(|| variable("RECEIVER_ADDRESS", &file))
    .ok_or_else(|| {
      "the receiver's address is set nowhere: no BMO_RECEIVER_URL in the environment and no RECEIVER_ADDRESS in env/receiver.env under the data root"
        .to_owned()
    })?;
  let token = std::env::var("RECEIVER_TOKEN")
    .ok()
    .filter(|token| !token.is_empty())
    .or_else(|| variable("RECEIVER_TOKEN", &file));

  Service::keyed(url, credential::identity_key(&root, HOST_NAMESPACE), token)
    .ok_or_else(|| {
      "the receiver's token is set nowhere: no RECEIVER_TOKEN in the environment or in env/receiver.env under the data root"
        .to_owned()
    })
}

/// The variable of the record naming the gate's address.
pub const GATE_URL_VARIABLE: &str = "BMO_GATE_URL";
/// The variable of the record naming the file the gate's token stands in.
pub const GATE_TOKEN_FILE_VARIABLE: &str = "BMO_GATE_TOKEN_FILE";

/// The gate the record names, by its address and its token file, asked under the tool host's key first; none where the
/// record names the address nowhere, or there is no key and no token.
pub fn gate_service(session: &Session) -> Option<Service> {
  let named = |name: &str| {
    session
      .variables
      .get(name)
      .map(|value| value.trim().to_owned())
      .filter(|value| !value.is_empty())
  };
  let url = named(GATE_URL_VARIABLE)?;
  let token = named(GATE_TOKEN_FILE_VARIABLE).and_then(|file| token_file(Path::new(&file)));
  let key = data_root(session).ok().and_then(|root| credential::identity_key(&root, HOST_NAMESPACE));

  Service::keyed(url.trim_end_matches('/'), key, token)
}

/// A client for calls to `url`, on the road the base's transport gives the unit standing there.
fn client_for(url: &str) -> reqwest::Client {
  bmo_app_transport::apply(reqwest::Client::builder(), url)
    .build()
    .expect("a client with no TLS always builds")
}

/// Why a call of a service route did not answer: the code the service refused it with, where it answered one, and
/// the sentence, read as `<sentence> (<code>)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
  /// The service's code, none where it was not reached or did not answer in the error shape.
  pub code: Option<String>,
  pub sentence: String,
  /// Who may do what was refused, where the service said it.
  pub who_may: Option<String>,
  /// The step the caller takes instead, where the service said it.
  pub next: Option<String>,
}

impl Refused {
  /// A failure with no answer of the service's own: it was not reached, or what it answered did not read.
  pub fn unanswered(sentence: impl Into<String>) -> Self {
    Self {
      code: None,
      sentence: sentence.into(),
      who_may: None,
      next: None,
    }
  }

  /// A refusal a tool makes itself, saying who may act and what to do next.
  pub fn judged(sentence: impl Into<String>, who_may: impl Into<String>, next: impl Into<String>) -> Self {
    Self {
      code: None,
      sentence: sentence.into(),
      who_may: Some(who_may.into()),
      next: Some(next.into()),
    }
  }

  /// Whether the service refused it with this code.
  pub fn is(&self, code: &str) -> bool {
    self.code.as_deref() == Some(code)
  }
}

impl std::fmt::Display for Refused {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    let said = match &self.code {
      Some(code) => format!("{} ({code})", self.sentence),
      None => self.sentence.clone(),
    };
    formatter.write_str(&said)?;
    if (self.who_may.is_some() || self.next.is_some()) && !said.ends_with(['.', '!', '?']) {
      formatter.write_str(".")?;
    }
    if let Some(who_may) = &self.who_may {
      write!(formatter, " Who may: {who_may}.")?;
    }
    if let Some(next) = &self.next {
      write!(formatter, " Next: {next}")?;
    }
    Ok(())
  }
}

impl From<Refused> for String {
  fn from(refused: Refused) -> Self {
    refused.to_string()
  }
}

fn failure(status: reqwest::StatusCode, body: &str) -> Refused {
  let said: Value = serde_json::from_str(body).unwrap_or(Value::Null);
  let code = said.get("code").and_then(Value::as_str).unwrap_or("error");
  let error = said.get("error").and_then(Value::as_str).unwrap_or(body).trim();

  let said_text = |key: &str| said.get(key).and_then(Value::as_str).map(str::to_owned);

  Refused {
    code: Some(code.to_owned()),
    sentence: if error.is_empty() { status.to_string() } else { error.to_owned() },
    who_may: said_text("whoMay"),
    next: said_text("next"),
  }
}

async fn answered(response: reqwest::Response) -> Result<Value, Refused> {
  let status = response.status();
  let text = response
    .text()
    .await
    .map_err(|why| Refused::unanswered(format!("the answer could not be read: {why}")))?;

  if !status.is_success() {
    return Err(failure(status, &text));
  }

  if text.trim().is_empty() {
    return Ok(Value::Null);
  }

  serde_json::from_str(&text).map_err(|why| Refused::unanswered(format!("the answer does not read: {why}")))
}

fn unreached(service: &Service) -> impl FnOnce(reqwest::Error) -> Refused + '_ {
  move |why| Refused::unanswered(format!("{} could not be reached: {why}", service.url))
}

// One authorized request sent, once more under the old token where the key is refused.
async fn sent(service: &Service, request: reqwest::RequestBuilder) -> Result<reqwest::Response, Refused> {
  credential::send(request, service.old_token.as_deref(), &service.url)
    .await
    .map_err(unreached(service))
}

/// A read of one service route.
pub async fn get(service: &Service, path: &str, query: &[(&str, String)]) -> Result<Value, Refused> {
  let mut request = service.authorized(client_for(&service.url).get(format!("{}{}", service.url, path)));

  for (key, value) in query {
    request = request.query(&[(key, value)]);
  }

  let response = sent(service, request).await?;

  answered(response).await
}

/// A POST of one JSON body.
pub async fn post(service: &Service, path: &str, body: &Value) -> Result<Value, Refused> {
  let request = service
    .authorized(client_for(&service.url).post(format!("{}{}", service.url, path)))
    .json(body);
  let response = sent(service, request).await?;

  answered(response).await
}

/// A PATCH of one JSON body.
pub async fn patch(service: &Service, path: &str, body: &Value) -> Result<Value, Refused> {
  let request = service
    .authorized(client_for(&service.url).patch(format!("{}{}", service.url, path)))
    .json(body);
  let response = sent(service, request).await?;

  answered(response).await
}

/// A DELETE of one route, answered with what it answers, null where it answers nothing.
pub async fn delete(service: &Service, path: &str) -> Result<Value, Refused> {
  let request = service.authorized(client_for(&service.url).delete(format!("{}{}", service.url, path)));
  let response = sent(service, request).await?;

  answered(response).await
}

/// The item a call names: its number, with or without a leading `#`, where what was said is one, else the first
/// unfinished item whose title holds the words and, where none is, the first item that does.
pub async fn item_named(service: &Service, said: &str) -> Result<Value, Refused> {
  let trimmed = said.trim();

  if let Ok(id) = trimmed.trim_start_matches('#').parse::<i64>() {
    return service.held(get(service, &format!("/items/{id}"), &[]).await?);
  }

  let found = get(service, "/items", &[("q", trimmed.to_owned()), ("limit", "50".to_owned())]).await?;
  let items = found.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
  let unfinished = |item: &&Value| !finished(item);
  let reached: Vec<&Value> = items.iter().filter(|item| service.reaches(item)).collect();

  reached
    .iter()
    .copied()
    .find(unfinished)
    .or_else(|| reached.first().copied())
    .cloned()
    .ok_or_else(|| Refused::unanswered(format!("there is no item {said:?} in the queue")))
}

// The room an item was asked in, by agency's rule (its `queue::orderer::room_of`): its `roomId`, else the room its
// `scope` names.
fn room_of(item: &Value) -> Option<i64> {
  item["roomId"]
    .as_i64()
    .or_else(|| item["scope"].as_str().and_then(|scope| scope.trim().parse().ok()))
    .or_else(|| item["scope"].as_i64())
    .filter(|room| *room != 0)
}

/// Whether an item stands in one of the final states, `done`, `dropped` or `merged`.
pub fn finished(item: &Value) -> bool {
  matches!(item.get("state").and_then(Value::as_str), Some("done" | "dropped" | "merged"))
}

/// One entry called on the call's own socket back into the host, answered as the host answers a call.
pub async fn call_back(socket: &Path, entry: &str, arguments: Value) -> Result<Value, String> {
  let at = socket.display();
  let stream = UnixStream::connect(socket)
    .await
    .map_err(|why| format!("{at} could not be reached: {why}"))?;
  let (reading, mut writing) = stream.into_split();
  let mut line = serde_json::to_string(&json!({ "kind": "call", "entry": entry, "arguments": arguments }))
    .map_err(|why| format!("what was asked could not be written: {why}"))?;

  line.push('\n');
  writing
    .write_all(line.as_bytes())
    .await
    .map_err(|why| format!("{at} could not be asked: {why}"))?;

  let mut answer = String::new();
  BufReader::new(reading)
    .read_line(&mut answer)
    .await
    .map_err(|why| format!("{at} could not be read: {why}"))?;

  if answer.trim().is_empty() {
    return Err(format!("{at} answered nothing"));
  }

  serde_json::from_str(&answer).map_err(|why| format!("the answer of {at} does not read: {why}"))
}

/// The text a tool result carries, joined from its content pieces.
pub fn result_text(result: &Value) -> String {
  result
    .get("content")
    .and_then(Value::as_array)
    .map(|pieces| {
      pieces
        .iter()
        .filter_map(|piece| piece.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
    })
    .unwrap_or_default()
}

/// Whether a tool result marks itself failed.
pub fn result_failed(result: &Value) -> bool {
  result.get("isError").and_then(Value::as_bool).unwrap_or(false)
}

/// The value a tool result carries structured, where it carries one.
pub fn result_structured(result: &Value) -> Option<Value> {
  result.get("structuredContent").cloned().filter(|value| !value.is_null())
}
