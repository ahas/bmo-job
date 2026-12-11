//! Who a request is made by: the tokens the service takes, each naming its caller and whether it speaks as the
//! supervisor of the work, a unit's key, which the account service names the caller of, and the person a call acts
//! for (docs/api.md, "Access" and 「The addressee」; docs/settings.md, `[callers]`). What a person or a unit reaches
//! is the account service's to answer, never this one's.

use bmo_job_client::ApprovalKind;
use subtle::ConstantTimeEq;

/// The caller a request's token names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
  /// The caller's name in the settings, or none for the shared token.
  pub name: Option<String>,
  /// Whether the caller speaks as the supervisor of the work: it alone settles a question put to the supervisor
  /// or puts one to a person, permits a merge and makes a close of its own, and changes a leased item's plan
  /// ahead of the work. It is the protocol's voice, which grants no person anything.
  pub supervises: bool,
  /// The account of the person the call acts for, as its `Acting-Account` header names it; none where the call is
  /// the caller's own. Every call acting for a person has passed the account service's check before a route
  /// reads it.
  pub acting: Option<i64>,
  /// Whether the caller came in by its key rather than a token of the settings: the account service has judged
  /// what the call reaches, for the person it acts for where it names one, before any route reads it.
  pub keyed: bool,
}

impl Caller {
  /// The caller of the shared token: no named caller.
  pub fn shared() -> Self {
    Self {
      name: None,
      supervises: false,
      acting: None,
      keyed: false,
    }
  }

  /// A caller with a token of its own.
  pub fn named(name: &str) -> Self {
    Self {
      name: Some(name.to_owned()),
      supervises: false,
      acting: None,
      keyed: false,
    }
  }

  /// The unit `namespace`, which called under its own key.
  pub fn keyed(namespace: &str) -> Self {
    Self {
      keyed: true,
      ..Self::named(namespace)
    }
  }

  /// The same caller marked as supervising the work.
  pub fn supervising(self) -> Self {
    Self {
      supervises: true,
      ..self
    }
  }

  /// The same caller acting for the person of `account`.
  pub fn acting_for(self, account: Option<i64>) -> Self {
    Self {
      acting: account,
      ..self
    }
  }

  /// What an approval this caller gives counts as: a person's opens a draft, since a call reaches a change of
  /// an item for a person only where that person holds editor on it; the platform's is a recommendation.
  pub fn approval_kind(&self) -> ApprovalKind {
    if self.acting.is_some() {
      ApprovalKind::Approval
    } else {
      ApprovalKind::Recommendation
    }
  }
}

/// The tokens the service takes, each with the caller it names.
#[derive(Debug, Clone)]
pub struct Access {
  tokens: Vec<(String, Caller)>,
}

impl Access {
  /// The shared token alone.
  pub fn shared(token: &str) -> Self {
    Self {
      tokens: vec![(token.to_owned(), Caller::shared())],
    }
  }

  /// Adds a caller's own token. A token another entry already takes is refused, so a token names one caller.
  pub fn with(mut self, token: &str, caller: Caller) -> Result<Self, String> {
    if self.tokens.iter().any(|(taken, _)| taken == token) {
      let name = caller.name.as_deref().unwrap_or("the shared token");
      return Err(format!("the token of {name} is the token of another caller"));
    }
    self.tokens.push((token.to_owned(), caller));
    Ok(self)
  }

  /// The caller `given` names, or none. Every token is compared in constant time, whichever matches; an empty
  /// token, given or taken, matches nothing.
  pub fn caller(&self, given: &str) -> Option<&Caller> {
    let mut found = None;
    for (token, caller) in &self.tokens {
      if !given.is_empty() && !token.is_empty() && bool::from(given.as_bytes().ct_eq(token.as_bytes())) {
        found = Some(caller);
      }
    }
    found
  }
}
