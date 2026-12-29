//! What the root package's tests share: the root the repository's checks read from, and the service run in
//! process on loopback over a scratch database, its clock moved by hand, taking the shared token and the
//! tokens of three callers, one of them supervising the work, and asking an account service of the test's own
//! what a person reaches.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bmo_job::relations::Relations;
use bmo_job::{Access, App, Caller, Clock, DeliveryPolicy, Questions, Store, Unattended};
use bmo_job_client::{
  ApprovalGiven, ConversationEntry, ConversationPiece, Item, ItemChange, ItemState, JobClient, LeaseWait,
  NewItem,
};
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::task::JoinHandle;
use tool_call::Service as Reached;

pub const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// The shared token every test's service takes, which names no caller.
pub const TOKEN: &str = "test-token";

/// The caller a person approves through, and its token.
pub const APPROVER: &str = "desk";
pub const APPROVER_TOKEN: &str = "desk-token";

/// The person who approves through it: the test's account service has them govern every item, as it does a
/// person who governs every owner.
pub const APPROVER_ACCOUNT: i64 = 41;

/// A caller with a token of its own, and its token.
pub const CALLER: &str = "tester";
pub const CALLER_TOKEN: &str = "caller-token";

/// The caller every test's service marks as supervising the work, and its token.
pub const SUPERVISOR: &str = "lead";
pub const SUPERVISOR_TOKEN: &str = "supervisor-token";

/// A person who owns items in platform mode, and one who is a stranger to them.
pub const OWNER: i64 = 7;
pub const STRANGER: i64 = 8;

/// The wait of a lease ask that does not wait.
pub const AT_ONCE: LeaseWait = LeaseWait { wait_ms: None };

/// How long a test waits for what a process or a stream should give it.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// An item to be raised in `queue`.
pub fn raised(queue: &str, title: &str) -> NewItem {
  NewItem {
    title: title.to_owned(),
    goal: format!("the goal of {title}"),
    queue_name: queue.to_owned(),
    ..NewItem::default()
  }
}

/// An item to be raised in the `build` queue.
pub fn build_item(title: &str) -> NewItem {
  raised("build", title)
}

/// A change that moves an item to `state`.
pub fn moved(state: ItemState) -> ItemChange {
  ItemChange {
    state: Some(state),
    ..ItemChange::default()
  }
}

/// The service as a tool of the service's own reaches it.
pub fn reached(service: &Service) -> Reached {
  Reached::new(service.url.clone(), TOKEN)
}

/// An item raised for `account`, which platform mode keeps a draft.
pub async fn platform_draft(service: &Service, title: &str, account: i64) -> Item {
  let item = service
    .client()
    .create_item(&NewItem {
      account: Some(account),
      ..build_item(title)
    })
    .await
    .expect("raised");
  assert_eq!(item.state, ItemState::Draft);
  item
}

/// One message of an item's conversation, as a caller gives it: `at` left out stands for the write's own time,
/// and a `message` of none is the filer naming no number (docs/api.md, Items, 「Its three texts」).
pub fn piece(message: Option<i64>, speaker: &str, at: Option<i64>, text: &str) -> ConversationPiece {
  ConversationPiece {
    message_id: message,
    speaker_name: speaker.to_owned(),
    at,
    text: text.to_owned(),
  }
}

/// The same message as the item answers it once written at `at`.
pub fn entry(message: Option<i64>, speaker: &str, at: i64, text: &str) -> ConversationEntry {
  ConversationEntry {
    message_id: message,
    speaker_name: speaker.to_owned(),
    at,
    text: text.to_owned(),
  }
}

/// The tokens every test's service takes.
pub fn access() -> Access {
  Access::shared(TOKEN)
    .with(APPROVER_TOKEN, Caller::named(APPROVER))
    .and_then(|access| access.with(CALLER_TOKEN, Caller::named(CALLER)))
    .and_then(|access| access.with(SUPERVISOR_TOKEN, Caller::named(SUPERVISOR).supervising()))
    .expect("the tokens differ")
}

/// Where every test's clock starts.
pub const START: i64 = 1_700_000_000_000;

/// Delivery that retries at once and moves to failing after three failures, so no test waits on its backoff; a
/// failing subscription rests an hour, so only a test that sets its pace sees it tried again. A post waits an hour
/// for its answer, so a slow answer is never counted a failure.
pub fn quick_delivery() -> DeliveryPolicy {
  DeliveryPolicy {
    first_retry: Duration::from_millis(1),
    longest_retry: Duration::from_millis(4),
    failures_to_failing: 3,
    answer_within: Duration::from_secs(3_600),
    failing_retry: Duration::from_secs(3_600),
    ..DeliveryPolicy::default()
  }
}

/// An address nobody listens on: the socket holds its port, so no other test takes it, and every connection is
/// refused for as long as it is held.
pub fn unheard_address() -> (TcpSocket, String) {
  let socket = TcpSocket::new_v4().expect("a socket");
  socket.bind(([127, 0, 0, 1], 0).into()).expect("a loopback port");
  let url = format!("http://{}", socket.local_addr().expect("the port's address"));
  (socket, url)
}

/// The token the test's account service takes.
pub const ACCOUNTS_TOKEN: &str = "accounts-token";

/// A call the account service was made, by its route, and the `Caller-Key` it carried.
pub type Heard = (String, Option<String>);

/// A declaration the account service was made, the `Caller-Key` it came under and its body.
pub type Declaration = (Option<String>, serde_json::Value);

/// An account service of the test's own, answering `/relations/checks`, `PUT /relations`, `POST /callers/check` and
/// `PUT /relations/designed` the way the deployment's does: owning is also editing and editing also viewing, a
/// relation given for every object of a kind holds on each, and a governing person holds editor and viewer on
/// everything. Each relation written stands in memory; going down answers every call 503.
#[derive(Clone)]
pub struct Accounts {
  pub url: String,
  tuples: Arc<Mutex<BTreeSet<(String, String, String)>>>,
  governing: Arc<Mutex<BTreeSet<i64>>>,
  down: Arc<AtomicBool>,
  /// The subjects it knows no user for.
  gone: Arc<Mutex<BTreeSet<String>>>,
  /// Answers every write a 404 with no body, as an address with no such route does.
  unrouted: Arc<AtomicBool>,
  asked: Arc<AtomicUsize>,
  /// The keys the service knows, each the namespace of the unit it belongs to.
  keys: Arc<Mutex<BTreeMap<String, String>>>,
  /// What each call named as `Caller-Key`, by the route it came to.
  heard: Arc<Mutex<Vec<Heard>>>,
  /// Each declaration, with the key it came under.
  declared: Arc<Mutex<Vec<Declaration>>>,
  /// The status the declaration is answered with.
  declaring: Arc<AtomicUsize>,
}

#[derive(serde::Deserialize, serde::Serialize, Clone)]
pub struct TupleBody {
  pub subject: String,
  pub relation: String,
  pub object: String,
}

impl Accounts {
  pub async fn start() -> (Self, JoinHandle<()>) {
    use axum::Router;
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{post, put};

    fn bearer(headers: &HeaderMap) -> bool {
      headers.get("authorization").and_then(|value| value.to_str().ok())
        == Some(&format!("Bearer {ACCOUNTS_TOKEN}"))
    }

    #[derive(serde::Deserialize)]
    struct Checks {
      checks: Vec<TupleBody>,
    }

    async fn checks(
      State(accounts): State<Accounts>,
      headers: HeaderMap,
      axum::Json(asked): axum::Json<Checks>,
    ) -> Result<axum::Json<serde_json::Value>, StatusCode> {
      accounts.asked.fetch_add(1, Ordering::SeqCst);
      accounts.hear("checks", &headers);
      if accounts.down.load(Ordering::SeqCst) {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
      }
      if !bearer(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
      }
      let allowed: Vec<bool> = asked.checks.iter().map(|tuple| accounts.holds(tuple)).collect();
      Ok(axum::Json(serde_json::json!({ "allowed": allowed })))
    }

    async fn write(
      State(accounts): State<Accounts>,
      headers: HeaderMap,
      axum::Json(tuple): axum::Json<TupleBody>,
    ) -> Response {
      accounts.asked.fetch_add(1, Ordering::SeqCst);
      accounts.hear("write", &headers);
      if accounts.down.load(Ordering::SeqCst) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
      }
      if !bearer(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
      }
      if accounts.unrouted.load(Ordering::SeqCst) {
        return StatusCode::NOT_FOUND.into_response();
      }
      if accounts.gone.lock().expect("the gone").contains(&tuple.subject) {
        let error = format!("no {}", tuple.subject.replace(':', " "));
        let body = serde_json::json!({ "code": "not-found", "error": error });
        return (StatusCode::NOT_FOUND, axum::Json(body)).into_response();
      }
      accounts.grant_tuple(tuple);
      StatusCode::NO_CONTENT.into_response()
    }

    #[derive(serde::Deserialize)]
    struct CallerAsk {
      key: String,
      relation: String,
      object: String,
      #[serde(rename = "for")]
      acting_for: Option<String>,
    }

    async fn callers(
      State(accounts): State<Accounts>,
      headers: HeaderMap,
      axum::Json(ask): axum::Json<CallerAsk>,
    ) -> Result<axum::Json<serde_json::Value>, StatusCode> {
      accounts.asked.fetch_add(1, Ordering::SeqCst);
      accounts.hear("callers", &headers);
      if accounts.down.load(Ordering::SeqCst) {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
      }
      if !bearer(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
      }
      let Some(caller) = accounts.keys.lock().expect("the keys").get(&ask.key).cloned() else {
        return Ok(axum::Json(serde_json::json!({ "caller": null, "holds": false })));
      };
      let service = format!("service:{caller}");
      let holds = match &ask.acting_for {
        None => accounts.holds(&TupleBody {
          subject: service,
          relation: ask.relation,
          object: ask.object,
        }),
        Some(person) => {
          let namespace = ask.object.split_once('/').map_or("", |(namespace, _)| namespace);
          let account = person.strip_prefix("user:").and_then(|id| id.parse::<i64>().ok());
          account.is_some()
            && accounts.holds(&TupleBody {
              subject: service,
              relation: "act_for".to_owned(),
              object: format!("{namespace}/{person}"),
            })
            && accounts.holds(&TupleBody {
              subject: person.clone(),
              relation: ask.relation,
              object: ask.object,
            })
        }
      };
      Ok(axum::Json(serde_json::json!({ "caller": caller, "holds": holds })))
    }

    async fn designed(
      State(accounts): State<Accounts>,
      headers: HeaderMap,
      axum::Json(body): axum::Json<serde_json::Value>,
    ) -> StatusCode {
      accounts.asked.fetch_add(1, Ordering::SeqCst);
      let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);
      accounts.declared.lock().expect("the declarations").push((key, body));
      match accounts.declaring.load(Ordering::SeqCst) {
        0 => StatusCode::NO_CONTENT,
        status => StatusCode::from_u16(status as u16).expect("a status"),
      }
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
    let address = listener.local_addr().expect("the port's address");
    let accounts = Self {
      url: format!("http://{address}"),
      tuples: Arc::default(),
      governing: Arc::new(Mutex::new(BTreeSet::from([APPROVER_ACCOUNT]))),
      down: Arc::default(),
      gone: Arc::default(),
      unrouted: Arc::default(),
      asked: Arc::default(),
      keys: Arc::default(),
      heard: Arc::default(),
      declared: Arc::default(),
      declaring: Arc::default(),
    };
    let app = Router::new()
      .route("/relations/checks", post(checks))
      .route("/relations", put(write))
      .route("/callers/check", post(callers))
      .route("/relations/designed", put(designed))
      .with_state(accounts.clone());
    let task = tokio::spawn(async move {
      let _ = axum::serve(listener, app).await;
    });
    (accounts, task)
  }

  fn holds(&self, asked: &TupleBody) -> bool {
    if let Some(account) = asked.subject.strip_prefix("user:").and_then(|id| id.parse::<i64>().ok())
      && asked.relation != "owner"
      && self.governing.lock().expect("the governing").contains(&account)
    {
      return true;
    }
    let reaching: &[&str] = match asked.relation.as_str() {
      "viewer" => &["viewer", "editor", "owner"],
      "editor" => &["editor", "owner"],
      "owner" => &["owner"],
      "member" => &["member"],
      "act_for" => &["act_for"],
      _ => &[],
    };
    let wide = asked.object.rsplit_once(':').map(|(kind, _)| format!("{kind}:*"));
    let tuples = self.tuples.lock().expect("the relations");
    reaching.iter().any(|relation| {
      [Some(asked.object.clone()), wide.clone()]
        .into_iter()
        .flatten()
        .any(|object| tuples.contains(&(asked.subject.clone(), (*relation).to_owned(), object)))
    })
  }

  fn hear(&self, route: &str, headers: &axum::http::HeaderMap) {
    let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);
    self.heard.lock().expect("the heard").push((route.to_owned(), key));
  }

  fn grant_tuple(&self, tuple: TupleBody) {
    self
      .tuples
      .lock()
      .expect("the relations")
      .insert((tuple.subject, tuple.relation, tuple.object));
  }

  /// Writes that the person of `account` holds `relation` on `object`.
  pub fn grant(&self, account: i64, relation: &str, object: &str) {
    self.grant_tuple(TupleBody {
      subject: format!("user:{account}"),
      relation: relation.to_owned(),
      object: object.to_owned(),
    });
  }

  /// Whether the person of `account` is written as `relation` of `object`, as written and nothing implied.
  pub fn written(&self, account: i64, relation: &str, object: &str) -> bool {
    self.tuples.lock().expect("the relations").contains(&(
      format!("user:{account}"),
      relation.to_owned(),
      object.to_owned(),
    ))
  }

  /// Gives `subject`, a person, a unit's service or the platform, `relation` on `object`.
  pub fn give(&self, subject: &str, relation: &str, object: &str) {
    self.grant_tuple(TupleBody {
      subject: subject.to_owned(),
      relation: relation.to_owned(),
      object: object.to_owned(),
    });
  }

  /// Whether `subject` is written as `relation` of `object`, as written and nothing implied.
  pub fn written_for(&self, subject: &str, relation: &str, object: &str) -> bool {
    self.tuples.lock().expect("the relations").contains(&(
      subject.to_owned(),
      relation.to_owned(),
      object.to_owned(),
    ))
  }

  /// Makes `key` the key of the unit of `namespace`.
  pub fn know_key(&self, key: &str, namespace: &str) {
    self.keys.lock().expect("the keys").insert(key.to_owned(), namespace.to_owned());
  }

  /// The `Caller-Key` each check, caller check and write carried, in the order the calls came.
  pub fn keys_heard(&self) -> Vec<Heard> {
    self.heard.lock().expect("the heard").clone()
  }

  /// Each declaration made, the key it came under and its body.
  pub fn declarations(&self) -> Vec<Declaration> {
    self.declared.lock().expect("the declarations").clone()
  }

  /// Answers every declaration with `status`, where it is not the success `0` stands for.
  pub fn refuse_declarations(&self, status: u16) {
    self.declaring.store(usize::from(status), Ordering::SeqCst);
  }

  /// How many calls the service was made, checks and writes alike.
  pub fn asked(&self) -> usize {
    self.asked.load(Ordering::SeqCst)
  }

  /// Forgets the person of `account`, whose writes are then answered as for no user.
  pub fn remove(&self, account: i64) {
    self.gone.lock().expect("the gone").insert(format!("user:{account}"));
  }

  /// Answers every write 404 with no body while `unrouted`.
  pub fn set_unrouted(&self, unrouted: bool) {
    self.unrouted.store(unrouted, Ordering::SeqCst);
  }

  /// Answers every call 503 while `down`.
  pub fn set_down(&self, down: bool) {
    self.down.store(down, Ordering::SeqCst);
  }
}

/// Console mode asking the test's account service, as every test's service judges unless it says otherwise.
pub fn asking(accounts: &Accounts) -> Relations {
  Relations::at(&accounts.url, ACCOUNTS_TOKEN)
}

/// The service running in this process, taken down when it is dropped.
pub struct Service {
  pub url: String,
  pub clock: Clock,
  pub store: Store,
  pub app: App,
  pub accounts: Accounts,
  _dir: TempDir,
  tasks: Vec<JoinHandle<()>>,
}

impl Drop for Service {
  fn drop(&mut self) {
    self.app.stop();
    self.tasks.iter().for_each(JoinHandle::abort);
  }
}

impl Service {
  pub async fn start() -> Self {
    Self::start_with(quick_delivery()).await
  }

  pub async fn start_with(policy: DeliveryPolicy) -> Self {
    Self::start_on(policy, Unattended::default(), Questions::default(), access(), asking, START).await
  }

  /// The service whose calls made for a person are judged by the relations `judging` makes of the test's account
  /// service.
  pub async fn start_judging(judging: impl FnOnce(&Accounts) -> Relations) -> Self {
    Self::start_on(quick_delivery(), Unattended::default(), Questions::default(), access(), judging, START)
      .await
  }

  /// The service whose questions wait `wait_ms` on whoever holds them at the most.
  pub async fn start_with_question_wait(wait_ms: i64) -> Self {
    Self::start_on(quick_delivery(), Unattended::default(), Questions { wait_ms }, access(), asking, START)
      .await
  }

  /// The service whose raised items open by themselves where they carry one of `labels`.
  pub async fn start_unattended(labels: &[&str]) -> Self {
    let unattended = Unattended {
      labels: labels.iter().map(|label| (*label).to_owned()).collect(),
    };
    Self::start_on(quick_delivery(), unattended, Questions::default(), access(), asking, START).await
  }

  /// The service taking `access` in place of every test's tokens.
  pub async fn start_taking(access: Access) -> Self {
    Self::start_on(quick_delivery(), Unattended::default(), Questions::default(), access, asking, START)
      .await
  }

  async fn start_on(
    policy: DeliveryPolicy,
    unattended: Unattended,
    questions: Questions,
    access: Access,
    judging: impl FnOnce(&Accounts) -> Relations,
    begin: i64,
  ) -> Self {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let url = format!("sqlite://{}?mode=rwc", dir.path().join("job.db").display());
    let clock = Clock::manual(begin);
    let store = Store::open(&url, clock.clone())
      .await
      .expect("the store opens")
      .with_question_wait(questions.wait_ms);
    let (accounts, answering) = Accounts::start().await;
    let app = App::new(store.clone(), access).relations(judging(&accounts)).unattended(unattended);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
    let address = listener.local_addr().expect("the port's address");
    let mut tasks = bmo_job::spawn_background(store.clone(), policy);
    tasks.push(answering);
    let served = app.clone();
    tasks.push(tokio::spawn(async move {
      let _ = bmo_job::serve_on(listener, served, std::future::pending()).await;
    }));
    Self {
      url: format!("http://{address}"),
      clock,
      store,
      app,
      accounts,
      _dir: dir,
      tasks,
    }
  }

  /// The service's scratch directory, which a command run beside it takes as its data root.
  pub fn data_root(&self) -> &std::path::Path {
    self._dir.path()
  }

  /// A client with the shared token.
  pub fn client(&self) -> JobClient {
    self.client_with(TOKEN)
  }

  /// A client with the approver's token, acting for the person who approves through it.
  pub fn approver(&self) -> JobClient {
    self.client_with(APPROVER_TOKEN).acting_for(APPROVER_ACCOUNT)
  }

  /// A client with the caller's token, acting for the person of `account`.
  pub fn person(&self, account: i64) -> JobClient {
    self.client_with(CALLER_TOKEN).acting_for(account)
  }

  /// A client with the token of the caller that supervises the work.
  pub fn supervisor(&self) -> JobClient {
    self.client_with(SUPERVISOR_TOKEN)
  }

  /// A client with `token`.
  pub fn client_with(&self, token: &str) -> JobClient {
    JobClient::new(&self.url, token).expect("the client takes the address")
  }

  /// A request on the raw route, with the token.
  pub fn raw(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
    reqwest::Client::new().request(method, format!("{}{path}", self.url)).bearer_auth(TOKEN)
  }

  /// Moves the clock on and tells what has come due.
  pub async fn pass(&self, ms: i64) {
    self.clock.advance(ms);
    self.store.sweep().await.expect("the sweep runs");
  }

  /// Raises an item in `queue` for the platform and opens it with the approver's approval.
  pub async fn open_item(&self, queue: &str, title: &str) -> Item {
    let client = self.client();
    let item = client
      .create_item(&NewItem {
        title: title.to_owned(),
        goal: format!("the goal of {title}"),
        queue_name: queue.to_owned(),
        ..NewItem::default()
      })
      .await
      .expect("the item is raised");
    let opened = self
      .approver()
      .change_item(
        item.id,
        &ItemChange {
          approval: Some(ApprovalGiven::default()),
          ..ItemChange::default()
        },
      )
      .await
      .expect("the item is approved");
    assert_eq!(opened.state, ItemState::Open);
    opened
  }
}

/// A stand-in in front of a peer on loopback, standing for that peer's restarts: it passes each connection
/// through while the peer is up; going down cuts every connection it holds and every new one until it comes up
/// again; and it can let a request reach the peer and cut the connection before the answer comes back.
pub struct Relay {
  pub url: String,
  state: Arc<RelayState>,
  task: JoinHandle<()>,
}

#[derive(Default)]
struct RelayState {
  down: AtomicBool,
  answers_to_cut: AtomicUsize,
  cuts: AtomicUsize,
  live: Mutex<Vec<JoinHandle<()>>>,
}

impl Drop for Relay {
  fn drop(&mut self) {
    self.task.abort();
    self.state.live.lock().expect("the live connections").iter().for_each(JoinHandle::abort);
  }
}

impl Relay {
  /// A relay in front of the peer at `url`, answering at the same path on a port of its own.
  pub async fn before(url: &str) -> Self {
    let target = url::Url::parse(url).expect("the peer's address");
    let peer = format!(
      "{}:{}",
      target.host_str().expect("the peer's host"),
      target.port_or_known_default().expect("the peer's port")
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
    let mut url = target.clone();
    url
      .set_port(Some(listener.local_addr().expect("the relay's address").port()))
      .expect("a port");
    let state = Arc::new(RelayState::default());
    let serving = Arc::clone(&state);
    let task = tokio::spawn(async move {
      while let Ok((inbound, _)) = listener.accept().await {
        if serving.down.load(Ordering::SeqCst) {
          serving.cuts.fetch_add(1, Ordering::SeqCst);
          drop(inbound);
          continue;
        }
        let one = tokio::spawn(relay_one(inbound, peer.clone(), Arc::clone(&serving)));
        let mut live = serving.live.lock().expect("the live connections");
        live.retain(|connection| !connection.is_finished());
        live.push(one);
      }
    });

    Self {
      url: url.as_str().trim_end_matches('/').to_owned(),
      state,
      task,
    }
  }

  /// The peer goes down: every connection standing is cut, and every new one is cut as it comes.
  pub fn go_down(&self) {
    self.state.down.store(true, Ordering::SeqCst);
    let live: Vec<_> = self.state.live.lock().expect("the live connections").drain(..).collect();
    for connection in live {
      if !connection.is_finished() {
        connection.abort();
        self.state.cuts.fetch_add(1, Ordering::SeqCst);
      }
    }
  }

  /// The peer is up again.
  pub fn come_up(&self) {
    self.state.down.store(false, Ordering::SeqCst);
  }

  /// The next `count` new connections reach the peer, and are cut once it begins to answer.
  pub fn cut_answers(&self, count: usize) {
    self.state.answers_to_cut.store(count, Ordering::SeqCst);
  }

  /// How many connections were cut so far.
  pub fn cuts(&self) -> usize {
    self.state.cuts.load(Ordering::SeqCst)
  }

  /// Waits, within a bound, until `count` connections were cut, so a caller is known to have met the cut.
  pub async fn until_cut(&self, count: usize) {
    for _ in 0..1_200 {
      if self.cuts() >= count {
        return;
      }
      tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the relay cut {} connections, not {count}", self.cuts());
  }
}

async fn relay_one(mut inbound: TcpStream, peer: String, state: Arc<RelayState>) {
  let Ok(mut outbound) = TcpStream::connect(&peer).await else {
    return;
  };
  let cut_answer = state
    .answers_to_cut
    .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1))
    .is_ok();
  if !cut_answer {
    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
    return;
  }
  let (mut asked, _) = inbound.split();
  let (mut answered, mut asking) = outbound.split();
  let mut first = [0_u8; 1];
  tokio::select! {
    _ = tokio::io::copy(&mut asked, &mut asking) => {}
    _ = answered.read(&mut first) => {}
  }
  state.cuts.fetch_add(1, Ordering::SeqCst);
}

/// A question as a run asks it: carrying its first choice as the recommendation where the test names none, since
/// every question a run asks carries one (docs/api.md, 「Questions」).
pub fn recommended(mut question: bmo_job_client::NewQuestion) -> bmo_job_client::NewQuestion {
  if question.recommendation.is_none() && !question.supervisor_only {
    question.recommendation =
      question.choices.first().map(|first| bmo_job_client::QuestionRecommendation {
        answer: first.clone(),
        why: "The work needs it.".to_owned(),
      });
  }
  question
}
