//! The leases standing now as the queue tool's entries and `bmo-job lease` read and break them, through the job
//! service's own routes (bmo-job's `docs/tools.md`, 「The queue, its holds and its leases」). A lease broken gives its
//! item back to `open` and stops nothing: the holder's run goes on to its end.

use serde_json::Value;

use crate::{Refused, Service, delete, get};

/// The most leases one reading asks for.
const MOST: &str = "500";

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
  value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> i64 {
  value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// One lease as one line: its key, its item, its holder, its queue and when it runs out.
pub fn lease_line(lease: &Value) -> String {
  let title = lease.get("item").map(|item| text(item, "title")).unwrap_or_default();

  format!(
    "lease {} · #{} {title} · held by {} · queue {} · runs out at {}",
    number(lease, "id"),
    number(lease, "itemId"),
    text(lease, "holderName"),
    text(lease, "queueName"),
    number(lease, "expiresAt"),
  )
}

/// A lease whole: its line, and what of its item it holds fixed and why.
pub fn lease_lines(lease: &Value) -> Vec<String> {
  let mut lines = vec![lease_line(lease)];

  if let Some(frozen) = lease.get("frozen").filter(|frozen| !frozen.is_null()) {
    let listed = |key: &str| {
      frozen
        .get(key)
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
    };
    let reason = frozen.get("reason").and_then(Value::as_str).unwrap_or("no reason given");

    lines.push(format!(
      "holds fixed: fields [{}] · labels [{}] · {reason}",
      listed("fields"),
      listed("labels")
    ));
  }

  lines
}

/// The leases standing now, a line each, narrowed to a holder or a queue where named.
pub async fn list(
  service: &Service,
  holder: Option<&str>,
  queue: Option<&str>,
) -> Result<Vec<String>, Refused> {
  let mut query = vec![("limit", MOST.to_owned())];

  if let Some(holder) = holder.map(str::trim).filter(|holder| !holder.is_empty()) {
    query.push(("holderName", holder.to_owned()));
  }

  if let Some(queue) = queue.map(str::trim).filter(|queue| !queue.is_empty()) {
    query.push(("queueName", queue.to_owned()));
  }

  let page = get(service, "/leases", &query).await?;

  Ok(
    page
      .get("items")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .map(lease_line)
      .collect(),
  )
}

/// One lease.
pub async fn show(service: &Service, lease: i64) -> Result<Vec<String>, Refused> {
  Ok(lease_lines(&get(service, &format!("/leases/{lease}"), &[]).await?))
}

/// One lease broken: read first, so the answer names the item and the holder whose run goes on.
pub async fn remove(service: &Service, lease: i64) -> Result<Vec<String>, Refused> {
  let standing = get(service, &format!("/leases/{lease}"), &[]).await?;

  delete(service, &format!("/leases/{lease}")).await?;

  Ok(vec![format!(
    "Broke lease {lease}: item #{} is open again and the next lease may take it. Nothing was stopped: the run {} \
     holds goes on to its end.",
    number(&standing, "itemId"),
    text(&standing, "holderName"),
  )])
}
