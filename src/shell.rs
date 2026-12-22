//! What the command's verbs read from the shell that runs them: who writes, the numbers it names, the data root and
//! the directory it runs in, and the signals it is stopped by.

use std::path::{Path, PathBuf};

// A number as a shell names it, with or without a leading `#`.
pub fn numbered(said: &str) -> Option<i64> {
  said.trim().trim_start_matches('#').parse().ok()
}

// A variable of the run this shell works in: where `BMO_AGENT_PLACE` names a place, the one of the run that place
// names and no other, else this process's.
pub fn run_variable(name: &str) -> Option<String> {
  match std::env::var_os("BMO_AGENT_PLACE").filter(|place| !place.is_empty()) {
    Some(place) => tool_call::placed_variable(Path::new(&place), name),
    None => std::env::var(name).ok().filter(|value| !value.trim().is_empty()),
  }
}

// Who the run writes as: the name given, else the run's agent, else the shell's user. Where none of them names
// anybody it is refused, naming all three.
pub fn writer(named: Option<String>) -> Result<String, String> {
  let set = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());

  named
    .filter(|name| !name.trim().is_empty())
    .or_else(|| run_variable("BMO_RUN_AGENT"))
    .or_else(|| set("USER"))
    .ok_or_else(|| {
      "nobody is named as the writer: no --by, and neither BMO_RUN_AGENT nor USER is set".to_owned()
    })
}

// What the run was told to stop by: the signals a run and its pane are ended with, heard from this call on.
pub fn told_to_stop() -> impl std::future::Future<Output = ()> + Send + 'static {
  use tokio::signal::unix::SignalKind;

  crate::told_to_stop(&[SignalKind::terminate(), SignalKind::interrupt(), SignalKind::hangup()])
}

// The run's stop as many waits hear it, heard from this call on: each future the returned call makes ends once
// the run is told to stop, at once where it already was.
pub fn stop_heard() -> impl Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Clone
{
  let (tell, heard) = tokio::sync::watch::channel(false);
  let told = told_to_stop();

  tokio::spawn(async move {
    told.await;
    let _ = tell.send(true);
  });

  move || {
    let mut heard = heard.clone();

    Box::pin(async move {
      if heard.wait_for(|told| *told).await.is_err() {
        std::future::pending::<()>().await;
      }
    })
  }
}

/// The platform's data root: the one the environment names, else the platform's default under the home directory.
/// Where neither variable is set it is refused, naming both.
pub fn data_root() -> Result<PathBuf, String> {
  std::env::var_os("BMO_DATA_DIR")
    .map(PathBuf::from)
    .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/bmo/data")))
    .ok_or_else(|| "the data root is set nowhere: neither BMO_DATA_DIR nor HOME is set".to_owned())
}

/// The directory the command runs in, refused where it cannot be read.
pub fn working_directory() -> Result<PathBuf, String> {
  std::env::current_dir().map_err(|why| format!("the working directory cannot be read: {why}"))
}
