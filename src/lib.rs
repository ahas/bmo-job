//! The job service: a todo kept as middleware (docs/api.md). It stores items, their notes, reports and work
//! orders, queues, leases, questions and subscriptions, serves them over HTTP, tells every change as an event,
//! and delivers the events its subscribers asked for. The service never executes; the one unit it asks is the
//! account service, whose relations say what a person reaches and who owns each item. A verb of its command that
//! puts words before a person reaches the receiver from its own process (docs/cli.md).

pub mod access;
pub mod again;
pub mod ask_cli;
pub mod ask_words;
pub mod clock;
pub mod close_cli;
pub mod close_line;
pub mod close_watch;
pub mod declared;
pub mod delivery;
pub mod item_cli;
pub mod job_ask;
pub mod job_close;
pub mod operate_cli;
pub mod outside;
pub mod owners;
pub mod platform_mode;
pub mod refusal;
pub mod relations;
pub mod server;
pub mod settings;
pub mod settle_settings;
pub mod shell;
pub mod store;
pub mod unanswered;

use std::path::Path;
use std::time::Duration;

use bmo_app_service::identity_key;
use tokio::net::TcpListener;
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::task::JoinHandle;

pub use access::{Access, Caller};
pub use clock::Clock;
pub use delivery::DeliveryPolicy;
pub use platform_mode::PlatformMode;
pub use server::{App, router};
pub use settings::{Questions, Settings, Unattended};
pub use store::Store;

/// What a repository's name may begin with and be named without.
const NAME_PREFIX: &str = "bmo-";

/// Whether two repository names name one repository: the same once their ends are trimmed and a leading
/// `bmo-` is taken off each. A record written under either name is read under both (docs/api.md,
/// 「Where its closes stand」).
pub fn same_repository(declared: &str, asked: &str) -> bool {
  bare(declared) == bare(asked)
}

// A name with its ends trimmed and a leading `bmo-` taken off.
fn bare(name: &str) -> String {
  let name = name.trim();
  name.strip_prefix(NAME_PREFIX).unwrap_or(name).to_owned()
}

/// The version the job service's health and its command name: the set's version the build was made at,
/// which the testbed hands the build as `BMO_VERSION`, else the manifest's placeholder (bmo-chat's
/// `docs/conventions.md`, 「Versions」).
pub const VERSION: &str = match option_env!("BMO_VERSION") {
  Some(version) => version,
  None => env!("CARGO_PKG_VERSION"),
};

/// How often the service looks for what has come due.
const SWEEP_EVERY: Duration = Duration::from_secs(1);

/// The service's own work beside its routes: the sweep of what comes due, and webhook delivery.
pub fn spawn_background(store: Store, policy: DeliveryPolicy) -> Vec<JoinHandle<()>> {
  let sweeping = store.clone();
  let sweep = tokio::spawn(async move {
    let mut every = tokio::time::interval(SWEEP_EVERY);
    loop {
      every.tick().await;
      if let Err(refusal) = sweeping.sweep().await {
        eprintln!("bmo-job: the sweep failed: {}", refusal.sentence);
      }
    }
  });
  let delivery = tokio::spawn(delivery::deliver(store, policy));
  vec![sweep, delivery]
}

/// Serves the routes on `listener` until `stop` resolves.
pub async fn serve_on(
  listener: TcpListener,
  app: App,
  stop: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
  // Both roads answer the router: the address bound, and the machine's socket beside its port.
  bmo_app_transport::serving(listener, router(app)).with_graceful_shutdown(stop).await
}

/// Serves the service by its settings, judging as `mode` says, until it is told to stop, by an interrupt or a
/// termination signal, heard from its first moment. Once it listens it says the address on one line of its standard
/// output, the port the system gave where the settings name port 0. Standalone mode reads no account service. Where
/// one is named, the service calls it under its key, read from the data root `data_root`, and declares its relations
/// to it in the background.
pub async fn serve(settings: Settings, mode: PlatformMode, data_root: &Path) -> Result<(), String> {
  let stop = told_to_stop(&[SignalKind::interrupt(), SignalKind::terminate()]);
  let access = settings.access()?;
  let accounts = match mode {
    PlatformMode::Standalone => None,
    PlatformMode::Console => settings.accounts()?,
  };
  let key = accounts.as_ref().and_then(|_| match identity_key(data_root, relations::NAMESPACE) {
    Ok(key) => Some(key),
    Err(why) => {
      eprintln!(
        "bmo-job: {why}, so no relation is declared and the account service is called without a key"
      );
      None
    }
  });
  let relations = relations::Relations::of(
    mode,
    accounts.as_ref().map(|(address, token)| (address.as_str(), token.as_str())),
  )
  .keyed(key.clone());
  let store = Store::open(&settings.database.url, Clock::System)
    .await
    .map_err(|refusal| refusal.sentence)?
    .with_question_wait(settings.questions.wait_ms);
  let listener = TcpListener::bind(&settings.server.listen)
    .await
    .map_err(|error| format!("{} could not be listened on: {error}", settings.server.listen))?;
  let listening = listener
    .local_addr()
    .map_err(|error| format!("{} has no address: {error}", settings.server.listen))?;
  println!("bmo-job: listening on {listening}");
  let mut background = spawn_background(store.clone(), DeliveryPolicy::default());
  if key.is_some() {
    background.push(tokio::spawn(declared::keep_declared(relations.clone(), declared::PAUSE)));
  }
  if accounts.is_some() {
    background.push(tokio::spawn(owners::keep_writing_owners(
      store.clone(),
      relations.clone(),
      owners::RETRY_EVERY,
    )));
  }
  let app = App::new(store, access).relations(relations).unattended(settings.unattended.clone());
  let stopping = app.clone();
  let served = serve_on(listener, app, async move {
    stop.await;
    stopping.stop();
  })
  .await;
  background.iter().for_each(JoinHandle::abort);
  served.map_err(|error| format!("the server failed: {error}"))
}

/// A wait that ends once the process is told to stop by a signal of one of `kinds`. Each handler is installed by
/// this call rather than by the wait's first poll, so a signal that comes in between is heard instead of ending
/// the process by its default. A kind whose handler cannot be installed is left out, and with none installed the
/// wait never ends.
pub fn told_to_stop(kinds: &[SignalKind]) -> impl Future<Output = ()> + Send + use<> {
  let mut heard: Vec<Signal> = kinds.iter().filter_map(|kind| signal(*kind).ok()).collect();

  async move {
    if heard.is_empty() {
      return std::future::pending().await;
    }

    futures_util::future::select_all(heard.iter_mut().map(|one| Box::pin(one.recv()))).await;
  }
}
