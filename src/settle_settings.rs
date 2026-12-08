//! Settings that stand from an earlier release brought to what this release reads (docs/deploy.md, 「Settings
//! from an earlier release」): the install writes a settings file whole only where none stands, so a machine's
//! settings keep the keys an earlier release read and lack the sections it did not, and its deployment settles them.

use std::path::{Path, PathBuf};

use crate::settings::Settings;

/// The key of the account service's address in the file its install writes for the units that ask it.
pub const ADDRESS_KEY: &str = "WEB_ADDRESS";

/// The keys a caller's table held for an earlier release and this release no longer reads: `approves`, once the
/// mark that the caller's approval opened a draft, which the account service's relations judge now.
pub const RETIRED_CALLER_KEYS: &[&str] = &["approves"];

/// What a settings file came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
  /// The retired keys taken out, each named by its path, `callers.<name>.<key>`.
  pub dropped: Vec<String>,
  /// What became of `[accounts]`.
  pub accounts: Accounts,
  /// Where the file as it stood is kept, where it was changed.
  pub kept: Option<PathBuf>,
}

/// What became of the settings' `[accounts]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accounts {
  /// The settings named the account service already.
  Stood,
  /// The section was added.
  Added,
  /// The machine holds no account service to name: why.
  NoService(String),
}

/// Settles the settings at `settings`: takes out the retired caller keys, and adds `[accounts]` where the settings
/// name none, the address `ADDRESS_KEY` holds in the environment file `service` and the token file `token_file`.
/// The result is read as this release's settings, the account service's token read, whether or not it changed, so
/// settings this release could not start on refuse here. A changed file replaces the old one, which is kept as
/// `<file>.before-settle` where no such copy stands.
pub fn settle(settings: &Path, service: &Path, token_file: &Path) -> Result<Settled, String> {
  let settings = std::fs::canonicalize(settings)
    .map_err(|error| format!("{} could not be found: {error}", settings.display()))?;
  let text = std::fs::read_to_string(&settings)
    .map_err(|error| format!("{} could not be read: {error}", settings.display()))?;
  let mut document: toml_edit::DocumentMut =
    text.parse().map_err(|error| format!("{} does not read: {error}", settings.display()))?;

  let dropped = drop_retired(&mut document);
  let accounts = name_accounts(&mut document, service, token_file)?;
  let written = document.to_string();

  let read: Settings = toml::from_str(&written)
    .map_err(|error| format!("{} would not read as settings: {error}", settings.display()))?;
  read.accounts()?;

  if dropped.is_empty() && accounts != Accounts::Added {
    return Ok(Settled {
      dropped,
      accounts,
      kept: None,
    });
  }
  let kept = with_suffix(&settings, ".before-settle");
  if !kept.exists() {
    std::fs::copy(&settings, &kept)
      .map_err(|error| format!("{} could not be kept: {error}", kept.display()))?;
  }
  let fresh = with_suffix(&settings, ".settled");
  std::fs::write(&fresh, written)
    .map_err(|error| format!("{} could not be written: {error}", fresh.display()))?;
  let permissions = std::fs::metadata(&settings)
    .map_err(|error| format!("{} could not be read: {error}", settings.display()))?
    .permissions();
  std::fs::set_permissions(&fresh, permissions)
    .map_err(|error| format!("{} could not take the file's mode: {error}", fresh.display()))?;
  std::fs::rename(&fresh, &settings)
    .map_err(|error| format!("{} could not be replaced: {error}", settings.display()))?;
  Ok(Settled {
    dropped,
    accounts,
    kept: Some(kept),
  })
}

/// Takes the retired keys out of every caller's table, and names each one taken.
fn drop_retired(document: &mut toml_edit::DocumentMut) -> Vec<String> {
  let mut dropped = Vec::new();
  let Some(callers) = document.get_mut("callers").and_then(toml_edit::Item::as_table_like_mut) else {
    return dropped;
  };
  for (name, caller) in callers.iter_mut() {
    let Some(caller) = caller.as_table_like_mut() else {
      continue;
    };
    for key in RETIRED_CALLER_KEYS {
      if caller.remove(key).is_some() {
        dropped.push(format!("callers.{name}.{key}"));
      }
    }
  }
  dropped
}

/// Adds `[accounts]` where the settings name none and the machine holds an account service.
fn name_accounts(
  document: &mut toml_edit::DocumentMut,
  service: &Path,
  token_file: &Path,
) -> Result<Accounts, String> {
  if document.contains_key("accounts") {
    return Ok(Accounts::Stood);
  }
  if !token_file.is_file() {
    return Ok(Accounts::NoService(format!("{} does not stand", token_file.display())));
  }
  let Some(address) = address_in(service)? else {
    return Ok(Accounts::NoService(format!("{} names no {ADDRESS_KEY}", service.display())));
  };
  let mut accounts = toml_edit::Table::new();
  accounts["address"] = toml_edit::value(address);
  accounts["token_file"] = toml_edit::value(token_file.to_string_lossy().into_owned());
  document["accounts"] = toml_edit::Item::Table(accounts);
  Ok(Accounts::Added)
}

/// The address the environment file names, none where the file or the key does not stand.
fn address_in(service: &Path) -> Result<Option<String>, String> {
  if !service.is_file() {
    return Ok(None);
  }
  let entries = dotenvy::from_path_iter(service)
    .map_err(|error| format!("{} does not read: {error}", service.display()))?;
  for entry in entries {
    let (key, value) = entry.map_err(|error| format!("{} does not read: {error}", service.display()))?;
    if key == ADDRESS_KEY {
      let value = value.trim().to_owned();
      return Ok(Some(value).filter(|value| !value.is_empty()));
    }
  }
  Ok(None)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
  let mut named = path.as_os_str().to_owned();
  named.push(suffix);
  PathBuf::from(named)
}
