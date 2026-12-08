//! The account an agent's run acts as, and an approval given as that account.
//!
//! An agent's run acts as its owner account, which the receiver answers for the agent (its `GET /acting-account`)
//! from the agency's own registration, never from anything the turn says. An approval given as that account opens
//! a draft that account holds `editor` on; one it does not reach is kept as the platform's recommendation, and the
//! item stays a draft (docs/api.md, 「Approvals」).

use serde_json::{Value, json};

use crate::{Refused, Service, Session, get, patch, receiver_service, turn_agent};

/// The account the agent's run acts as, as the receiver answers it.
pub async fn agent_account(receiver: &Service, agent: &str) -> Result<i64, Refused> {
  let said = get(receiver, "/acting-account", &[("supervisor", agent.to_owned())]).await?;
  let account = said.get("account");

  account
    .and_then(Value::as_i64)
    .or_else(|| account.and_then(Value::as_str).and_then(|text| text.trim().parse().ok()))
    .filter(|account| *account > 0)
    .ok_or_else(|| Refused::unanswered(format!("the receiver named no account the agent {agent} acts as")))
}

/// The account the session's run acts as: the receiver's answer for the turn's agent, else the account the
/// session's record names, else none.
pub async fn run_account(session: &Session) -> Option<i64> {
  let named = || session.owner_account.as_deref().and_then(|account| account.trim().parse().ok());
  let Some(agent) = turn_agent(session) else {
    return named();
  };
  let Ok(receiver) = receiver_service(session) else {
    return named();
  };

  match agent_account(&receiver, &agent).await {
    Ok(account) => Some(account),
    Err(_) => named(),
  }
}

/// What an approval came to: the item as it stands after it, and why it was kept as a recommendation where the
/// account did not reach the item.
#[derive(Clone, Debug)]
pub struct Approved {
  pub item: Value,
  pub recommended: Option<Refused>,
}

/// Approves item `id` as `account`. Where no account is named, or the service refuses that account as reaching
/// no further (`forbidden`) or cannot check it (`access-unchecked`), the approval is the platform's, kept as a
/// recommendation.
pub async fn approve_as(job: &Service, account: Option<i64>, id: i64) -> Result<Approved, Refused> {
  let path = format!("/items/{id}");
  let change = json!({ "approval": {} });
  let platform = job.for_platform();
  let why = match account {
    Some(account) => {
      let person = Service {
        acting: Some(account),
        ..platform.clone()
      };
      match patch(&person, &path, &change).await {
        Ok(item) => {
          return Ok(Approved {
            item,
            recommended: None,
          });
        }
        Err(why) if why.is("forbidden") || why.is("access-unchecked") => why,
        Err(why) => return Err(why),
      }
    }
    None => Refused::unanswered("the run acts as no account"),
  };
  let item = patch(&platform, &path, &change).await?;

  Ok(Approved {
    item,
    recommended: Some(why),
  })
}
