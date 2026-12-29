//! A refusal or failure as the service answers it: a status, a code, one English sentence, and where there is one
//! to say, who may do what was refused and the step the caller takes instead, in the application SDK's refusal.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bmo_job_client::Code;

/// Why a request was not done, in the common error shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
  pub code: Code,
  pub sentence: String,
  /// Who may do what was refused, where the service has one to name.
  pub who_may: Option<String>,
  /// The step the caller takes instead, where there is one.
  pub next: Option<String>,
}

impl Refusal {
  pub fn new(code: Code, sentence: impl Into<String>) -> Self {
    Self {
      code,
      sentence: sentence.into(),
      who_may: None,
      next: None,
    }
  }

  pub fn bad_request(sentence: impl Into<String>) -> Self {
    Self::new(Code::BadRequest, sentence)
  }

  pub fn not_found(sentence: impl Into<String>) -> Self {
    Self::new(Code::NotFound, sentence)
  }

  pub fn conflict(sentence: impl Into<String>) -> Self {
    Self::new(Code::Conflict, sentence)
  }

  pub fn gone(sentence: impl Into<String>) -> Self {
    Self::new(Code::Gone, sentence)
  }

  /// Who may do what was refused.
  pub fn who_may(mut self, who: impl Into<String>) -> Self {
    self.who_may = Some(who.into());
    self
  }

  /// The step the caller takes instead.
  pub fn next(mut self, next: impl Into<String>) -> Self {
    self.next = Some(next.into());
    self
  }

  /// The status the refusal is answered at, the one its code carries.
  pub fn status(&self) -> StatusCode {
    StatusCode::from_u16(self.code.status()).expect("every code's status is a status")
  }
}

impl From<Refusal> for bmo_app_service::Refusal {
  fn from(refusal: Refusal) -> Self {
    let Refusal {
      code,
      sentence,
      who_may,
      next,
    } = refusal;
    let mut answered = Self::new(code.as_str(), sentence);
    answered.who_may = who_may;
    answered.next = next;
    answered
  }
}

impl From<sqlx::Error> for Refusal {
  fn from(error: sqlx::Error) -> Self {
    Self::new(Code::Failed, format!("The database failed: {error}."))
  }
}

impl From<serde_json::Error> for Refusal {
  fn from(error: serde_json::Error) -> Self {
    Self::new(Code::Failed, format!("A stored value could not be read: {error}."))
  }
}

impl IntoResponse for Refusal {
  fn into_response(self) -> Response {
    answered(self.status(), self.into())
  }
}

/// The code and sentence of the refusal a response carries, for what reads a response on its way out.
#[derive(Debug, Clone)]
pub(crate) struct Refused {
  pub code: String,
  pub sentence: String,
}

/// The response of a refusal at `status`.
pub(crate) fn answered(status: StatusCode, refusal: bmo_app_service::Refusal) -> Response {
  let refused = Refused {
    code: refusal.code.clone(),
    sentence: refusal.error.clone(),
  };
  let mut response = bmo_app_service::refusal(status, refusal);
  response.extensions_mut().insert(refused);
  response
}
