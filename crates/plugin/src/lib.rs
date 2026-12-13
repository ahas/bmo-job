//! The job service's harness plugin, `bmo-job` (docs/api.md, "The harness plugin").
//!
//! `bmo-job mcp` starts the MCP server this crate serves: the draft's tools, each one route called through
//! bmo-job-client, and the item and queue resources its notifications name. The skill beside this crate, in
//! `skills/bmo-job`, tells a harness how to use it. The crate also makes the service's whole OpenAPI
//! document, which states the tools under `x-tools`.

mod harness;
mod openapi;
mod server;
mod tools;

use std::path::{Path, PathBuf};

use bmo_job_client::JobClient;
use rmcp::ServiceExt;
use rmcp::transport::stdio;

pub use harness::{Harness, pushed_message, updated_resources};
pub use openapi::{openapi, openapi_json};
pub use server::JobServer;
pub use tools::{Answered, JobTool, LeaseTaken, ToolFailure, tools};

/// The version the MCP server names itself at: the set's version the build was made at, which the testbed
/// hands the build as `BMO_VERSION`, else the manifest's placeholder (bmo-chat's `docs/conventions.md`,
/// 「Versions」).
pub const VERSION: &str = match option_env!("BMO_VERSION") {
  Some(version) => version,
  None => env!("CARGO_PKG_VERSION"),
};

/// How the server is started: the service it reaches, and what it does first for its harness.
#[derive(Debug, Clone, Default)]
pub struct Start {
  /// The base address the service's routes stand at.
  pub service: String,
  /// The service's bearer token.
  pub token: String,
  /// The file of the launcher's unit key, sent first where it holds one, the token behind it.
  pub key_file: Option<PathBuf>,
  /// The account whose person every call is made for; left out, the calls are the platform's (docs/api.md,
  /// "Access").
  pub account: Option<i64>,
  /// The account an approval is given as; one it does not reach is kept as the caller's recommendation.
  pub approval_account: Option<i64>,
  /// The holder the queues named at the start are subscribed for.
  pub holder: Option<String>,
  /// Queues to be told of from the start.
  pub queues: Vec<String>,
  /// The experimental capability events are pushed on as messages.
  pub channel: Option<String>,
  /// Tools left out of what the server offers, by name.
  pub without: Vec<String>,
}

// The client the calls are made with: under the key of the file named, the token behind it, else the token alone.
fn client(service: &str, token: String, key_file: Option<&Path>) -> Result<JobClient, String> {
  let key = key_file.and_then(|file| match std::fs::read_to_string(file) {
    Ok(text) => Some(text.trim().to_owned()).filter(|key| !key.is_empty()),
    Err(error) => {
      eprintln!(
        "bmo-job: the key file {} does not read, so the token alone is sent: {error}",
        file.display()
      );
      None
    }
  });
  let client = match key {
    Some(key) => JobClient::new(service, key).map(|client| client.falling_back_to(token)),
    None => JobClient::new(service, token),
  };

  client.map_err(|failure| failure.to_string())
}

/// The names of `without` that are no tool of the plugin.
pub fn unknown_tools(without: &[String]) -> Vec<String> {
  let known: Vec<&str> = tools().iter().map(|tool| tool.name).collect();

  without.iter().filter(|name| !known.contains(&name.as_str())).cloned().collect()
}

/// Serves the MCP server on standard input and output until the harness ends the session, then gives back
/// what it kept.
pub async fn serve_stdio(start: Start) -> Result<(), String> {
  let unknown = unknown_tools(&start.without);
  if !unknown.is_empty() {
    return Err(format!("--without names no tool of the plugin: {}", unknown.join(", ")));
  }
  let client = client(&start.service, start.token, start.key_file.as_deref())?;
  let client = match start.account {
    Some(account) => client.acting_for(account),
    None => client,
  };
  let harness = Harness::approving(client, start.approval_account, start.channel);
  if !start.queues.is_empty() {
    let holder = start.holder.ok_or("queues named at the start need a holder name")?;
    harness
      .subscribe_to_queues(&holder, &start.queues)
      .await
      .map_err(|failure| format!("the queues could not be subscribed to: {failure}"))?;
  }
  let renewing = tokio::spawn(std::sync::Arc::clone(&harness).renew());
  let served = JobServer::new(std::sync::Arc::clone(&harness))
    .without(&start.without)
    .serve(stdio())
    .await;
  let ended = match served {
    Ok(running) => running
      .waiting()
      .await
      .map(|_| ())
      .map_err(|error| format!("the MCP session failed: {error}")),
    Err(error) => Err(format!("the MCP session did not start: {error}")),
  };
  renewing.abort();
  // What the server kept is let go before it exits; the release waits for the service's answer.
  harness.let_go().await;
  ended
}
