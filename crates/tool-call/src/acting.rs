//! The account an agent's run acts as, and an approval given as that account.
//!
//! An agent's run acts as its owner account, which the receiver answers for the agent (its `GET /acting-account`)
//! from the agency's own registration, never from anything the turn says. An approval given as that account opens
//! a draft that account holds `editor` on; one it does not reach is kept as the platform's recommendation, and the
//! item stays a draft (docs/api.md, 「Approvals」).

use serde_json::{Value, json};

use crate::{Refused, Service, Session, get, owner_account, patch, receiver_service, turn_agent};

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

// The receiver's refusals naming an agent that is no supervisor of an account, so held to no room.
const HELD_TO_NONE: [&str; 3] = ["unknown-supervisor", "units-supervisor", "no-owner-account"];

/// The one room the session's agent is held to, as the receiver names it in `room` beside the account the agent
/// acts as; none for an agent held to none. Refused where the receiver does not say.
pub async fn held_room(session: &Session) -> Result<Option<i64>, Refused> {
  let Some(agent) = turn_agent(session) else { return Ok(None) };
  let receiver = receiver_service(session).map_err(Refused::unanswered)?;

  match get(&receiver, "/acting-account", &[("supervisor", agent)]).await {
    Ok(said) => match &said["room"] {
      Value::Null => Ok(None),
      room => room
        .as_i64()
        .map(Some)
        .ok_or_else(|| Refused::unanswered(format!("the receiver named {room} as a room, which is none"))),
    },
    Err(why) if HELD_TO_NONE.iter().any(|code| why.is(code)) => Ok(None),
    Err(why) => Err(why),
  }
}

/// The account a session's run acts as, and why the receiver did not name it, where it was asked and refused or
/// did not answer.
#[derive(Clone, Debug, Default)]
pub struct RunAccount {
  pub account: Option<i64>,
  pub unread: Option<Refused>,
}

/// The account the session's run acts as: the receiver's answer for the turn's agent, else the account the
/// session's record names, else none. A receiver that did not name it is told of in what is answered.
pub async fn run_account(session: &Session) -> RunAccount {
  account_of(receiver_service(session).ok().as_ref(), session).await
}

/// As `run_account`, over the receiver given: none where the deployment names none.
pub async fn account_of(receiver: Option<&Service>, session: &Session) -> RunAccount {
  let named = |unread| RunAccount {
    account: owner_account(session).ok().flatten(),
    unread,
  };
  let (Some(agent), Some(receiver)) = (turn_agent(session), receiver) else {
    return named(None);
  };

  match agent_account(receiver, &agent).await {
    Ok(account) => RunAccount {
      account: Some(account),
      unread: None,
    },
    Err(why) => named(Some(why)),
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
