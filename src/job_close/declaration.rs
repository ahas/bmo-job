//! What a close reads of a checkout's `testbed.toml` and of the record of what is deployed.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::checks::Record;

/// The commit the checkout's own deployment last put live (docs/deploy.md, "A job closes"): the record under
/// the deploy root its declaration names (`testbed.toml`, `[deploy] root`), else the platform's own record
/// under the data root where the checkout declares no root. None where no `deployed.json` stands there; a record
/// that stands and cannot be read, or a declared root under a home that is not set, is refused.
pub fn deployed_commit_of(root: &Path, data_root: &Path) -> Result<Option<String>, String> {
  match declared_deploy_root(root)? {
    Some(deploy_root) => deployed_commit_under(&deploy_root),
    None => deployed_commit_under(data_root),
  }
}

// Whether the checkout has a deploy tree, which the testbed's deployment needs: its declaration names a
// `[deploy] root`. A checkout with no `testbed.toml` has none; one whose `testbed.toml` does not read is refused,
// since the testbed refuses it too and nobody can tell whether it deploys until it is mended.
pub(super) fn names_deploy_tree(root: &Path) -> Result<bool, String> {
  let path = root.join("testbed.toml");
  let text = match std::fs::read_to_string(&path) {
    Ok(text) => text,
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(false),
    Err(why) => return Err(format!("{} cannot be read ({why}); mend it and close again", path.display())),
  };
  let declaration: Declaration = toml::from_str(&text).map_err(|why| {
    format!(
      "{} does not read as a declaration, so whether its repository deploys is unknown ({}); mend it and close again",
      path.display(),
      why.message()
    )
  })?;

  Ok(declaration.deploy.and_then(|deploy| deploy.root).is_some())
}

// The checkout's declaration, `testbed.toml` at its root; none where it stands absent or does not read.
pub(super) fn declaration(root: &Path) -> Option<Declaration> {
  let text = std::fs::read_to_string(root.join("testbed.toml")).ok()?;

  toml::from_str(&text).ok()
}

// The deploy root the checkout's declaration names, a bare `~` or `~/` standing for the home and a relative
// path taken from the checkout; none where it declares none or its declaration does not read.
fn declared_deploy_root(root: &Path) -> Result<Option<PathBuf>, String> {
  let Some(named) = declaration(root).and_then(|declared| declared.deploy?.root) else {
    return Ok(None);
  };
  let expanded = if named == "~" {
    home()?
  } else if let Some(rest) = named.strip_prefix("~/") {
    home()?.join(rest)
  } else {
    PathBuf::from(&named)
  };

  Ok(Some(if expanded.is_absolute() { expanded } else { root.join(expanded) }))
}

// The commit recorded as live under a deploy root, read from its `deployed.json`; none where that file does not
// stand.
fn deployed_commit_under(deploy_root: &Path) -> Result<Option<String>, String> {
  let path = deploy_root.join("deployed.json");
  let text = match std::fs::read_to_string(&path) {
    Ok(text) => text,
    Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(why) => return Err(format!("the deployment record {} cannot be read: {why}", path.display())),
  };
  let record: Record = serde_json::from_str(&text)
    .map_err(|why| format!("the deployment record {} does not read: {why}", path.display()))?;

  Ok(Some(record.commit))
}

pub(super) fn home() -> Result<PathBuf, String> {
  std::env::var_os("HOME")
    .map(PathBuf::from)
    .ok_or_else(|| "HOME is not set, so a path opening with ~ names no folder".to_owned())
}

#[derive(Deserialize)]
pub(super) struct Declaration {
  #[serde(default)]
  pub(super) name: Option<String>,
  #[serde(default)]
  deploy: Option<Deploy>,
  #[serde(default)]
  pub(super) test: Option<TestTable>,
  #[serde(default)]
  pub(super) check: Option<CheckTable>,
}

#[derive(Deserialize)]
pub(super) struct CheckTable {
  #[serde(default)]
  pub(super) base_libraries: Vec<String>,
  #[serde(default)]
  pub(super) shared_versions: Option<SharedVersions>,
}

#[derive(Deserialize)]
pub(super) struct SharedVersions {
  pub(super) repository: String,
}

#[derive(Deserialize)]
pub(super) struct TestTable {
  #[serde(default)]
  pub(super) silence_seconds: Option<u64>,
}

#[derive(Deserialize)]
struct Deploy {
  #[serde(default)]
  root: Option<String>,
}
