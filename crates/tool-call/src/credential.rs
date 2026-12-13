//! A call to another unit: under the calling unit's key first, and once more under its old token where the callee
//! refuses the key 401 or 403, being still a release that knows no key. The second answer stands.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{RequestBuilder, Response, StatusCode};

// Whether the retry was told of already in this process.
static SAID: AtomicBool = AtomicBool::new(false);

/// The key the unit `namespace` calls under, `env/identity/<namespace>.token` of the data root.
pub fn identity_key(root: &Path, namespace: &str) -> Option<String> {
  crate::token_file(&root.join("env/identity").join(format!("{namespace}.token")))
}

/// The bearer a call is made under first and the old token behind it: the key where there is one, else the token
/// alone; none where neither stands.
pub fn bearers(key: Option<String>, token: Option<String>) -> Option<(String, Option<String>)> {
  match key {
    Some(key) => {
      let old = token.filter(|token| *token != key);

      Some((key, old))
    }
    None => token.map(|token| (token, None)),
  }
}

/// `request`, which carries its first bearer, sent; and once more under `old` where `callee` answers 401 or 403.
/// Neither credential is said.
pub async fn send(request: RequestBuilder, old: Option<&str>, callee: &str) -> reqwest::Result<Response> {
  let (http, first) = request.build_split();
  let first = first?;
  let again = old.and_then(|old| {
    let mut again = first.try_clone()?;
    let mut bearer = HeaderValue::try_from(format!("Bearer {old}")).ok()?;

    bearer.set_sensitive(true);
    again.headers_mut().insert(AUTHORIZATION, bearer);

    Some(again)
  });
  let answer = http.execute(first).await?;

  match again {
    Some(again) if matches!(answer.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
      if !SAID.swap(true, Ordering::Relaxed) {
        eprintln!("{callee} refused the key; the call is made once more under the old token");
      }

      http.execute(again).await
    }
    _ => Ok(answer),
  }
}
