//! The entries that change a row: it is filed, words are added to it, it is let wait, its labels and state are
//! set, and it is approved or the approval taken back (docs/tools.md, 「The todo tool」).

use serde_json::{Value, json};

use tool_call::acting::RunAccount;
use tool_call::labels;
use tool_call::{Answer, Handed, Service, queue_name, turn_agent, turn_room};

use crate::{AddArgs, AppendArgs, ApproveArgs, SetArgs, WAITING_WHY, WaitArgs, resolve, text};

/// The labels a filed row carries: the model where one is named, and the account the session acts for where it acts
/// for one, so the row is that account's (docs/tools.md, 「The todo tool」).
pub fn filed_labels(model: Option<String>, account: Option<i64>) -> serde_json::Map<String, Value> {
  let mut labels = serde_json::Map::new();

  if let Some(model) = model {
    labels.insert("model".to_owned(), json!(model));
  }

  if let Some(account) = account {
    labels.insert("account".to_owned(), json!(account.to_string()));
  }

  labels
}

pub(crate) async fn add(service: &Service, run: RunAccount, arguments: &Value, handed: &Handed) -> Answer {
  let args: AddArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_add: {why}")),
  };
  let goal = args.goal.trim();

  if goal.is_empty() {
    return Answer::refusal(
      "todo_add: a row's goal is the one thing it asks for. Name it as `goal`, in the words the work is to reach, \
       and what stands around the work as `background`.",
    );
  }

  let background = args.background.map(|part| part.trim().to_owned()).filter(|part| !part.is_empty());
  let scope = args.chat.or_else(|| turn_room(&handed.session)).map(|chat| chat.to_string());
  let requester = args.requester.or_else(|| turn_agent(&handed.session));
  let account = run.account;
  let labels = filed_labels(args.model, account);
  let queue = match queue_name(&handed.session) {
    Ok(queue) => queue,
    Err(why) => return Answer::refusal(format!("todo_add: {why}")),
  };
  let mut body = json!({
    "title": args.title,
    "goal": goal,
    "queueName": queue,
    "requesterName": requester,
    "scope": scope,
    "labels": labels,
  });

  if let Some(background) = background {
    body["background"] = json!(background);
  }

  // The row is the account's the run acts as, filed as the platform's so it stays a draft until an approval of a
  // person holding editor on it opens it (docs/tools.md, 「The todo tool」).
  if let Some(account) = account {
    body["account"] = json!(account);
  }

  match tool_call::post(&service.for_platform(), "/items", &body).await {
    Ok(item) => {
      let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
      let state = text(&item, "state").unwrap_or_default();
      answered_row(json!({ "id": id, "state": state }), &run)
    }
    Err(why) => Answer::refusal(why),
  }
}

pub(crate) async fn append(service: &Service, arguments: &Value, handed: &Handed) -> Answer {
  let args: AppendArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_append: {why}")),
  };
  let Some(actor) = args.by.or_else(|| turn_agent(&handed.session)) else {
    return Answer::refusal(
      "todo_append: nobody is named as the words' writer: this session names no agent. Pass `by`, whose words they are.",
    );
  };
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let body = json!({ "text": args.text, "actorName": actor });

  match tool_call::post(service, &format!("/items/{id}/notes"), &body).await {
    Ok(_) => Answer::text(format!(
      "Added the words to item #{id} as a note: they reach the job running on it as what you added, and they \
       change nothing else. A note widens no step of the plan the job runs in, writes no text of the item and \
       stops no work, so the stage under way runs on to its end. Where the words make that stage wrong, taking \
       it down is the stop's own road (`bmo/job_reassign`); where they change what the work is, rewrite the item \
       (`POST /items/{id}/rewrites`) so the words stand in its conversation and the new words in its goal, and \
       write the steps behind the work again."
    )),
    Err(why) => Answer::refusal(why),
  }
}

/// Why the orderer lets an item wait, kept on it as its `waiting-why` label and said in a note, so the queue's
/// standing says the orderer's own reason. A wait carries its reason: a call naming none or a blank one is refused.
pub async fn wait(service: &Service, arguments: &Value, handed: &Handed) -> Answer {
  let args: WaitArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_wait: {why}")),
  };
  let why = args.why.trim();
  if why.is_empty() {
    return Answer::refusal("todo_wait: a wait carries its reason; say why in it.".to_owned());
  }
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
  let mut labels = serde_json::Map::new();
  labels.insert(WAITING_WHY.to_owned(), json!(why));

  match labels::relabel(service, &[id], &labels).await {
    Ok(answered) => {
      if let Some(refused) = members(&answered, "refused").first() {
        return Answer::refusal(labels::refused_line(refused));
      }
    }
    Err(refused) => return Answer::refusal(refused),
  }

  let actor = turn_agent(&handed.session).unwrap_or_else(|| "agent-session".to_owned());
  let note = json!({ "text": format!("Let wait: {why}"), "actorName": actor });

  match tool_call::post(service, &format!("/items/{id}/notes"), &note).await {
    Ok(_) => Answer::text(format!("Item #{id} waits: {why}")),
    Err(refused) => Answer::refusal(refused),
  }
}

/// Labels merged onto the items a call names, each changed or refused on its own, a line for each; the call is a
/// refusal only where nothing changed.
pub async fn set(service: &Service, handed: &Handed) -> Answer {
  let args: SetArgs = match serde_json::from_value(handed.arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_set: {why}")),
  };
  let change = match args.change.change() {
    Ok(change) => change,
    Err(refused) => return Answer::refusal(refused.to_string()),
  };

  if change.names_anything() {
    return match change_one(service, args.item, args.items, args.waiting, args.labels, &change).await {
      Ok(lines) => Answer::lines(lines),
      Err(refused) => Answer::refusal(refused.to_string()),
    };
  }

  let Some(labels) = args.labels else {
    return Answer::refusal(
      "todo_set names nothing to change: give labels, or one item's state, place, title, brief or notices",
    );
  };
  let merge = match labels::merge_of(&labels) {
    Ok(merge) => merge,
    Err(why) => return Answer::refusal(why),
  };
  let named = match labels::Named::of(args.item, args.items, args.waiting) {
    Ok(named) => named,
    Err(why) => return Answer::refusal(why),
  };
  let ids = match named.ids(service).await {
    Ok(ids) => ids,
    Err(why) => return Answer::refusal(why),
  };
  let answered = match labels::relabel(service, &ids, &merge).await {
    Ok(answered) => answered,
    Err(why) => return Answer::refusal(why),
  };
  let changed: Vec<String> = members(&answered, "changed").iter().map(labels::changed_line).collect();
  let refused: Vec<String> = members(&answered, "refused").iter().map(labels::refused_line).collect();

  if changed.is_empty() {
    return Answer::refusal(refused.join("\n"));
  }

  Answer::lines(changed.into_iter().chain(refused).collect())
}

/// One item's state, place, words or notices changed, where the account service lets the person the session acts
/// for change it, and then its labels where the call names them too.
async fn change_one(
  service: &Service,
  item: Option<String>,
  items: Option<Vec<i64>>,
  waiting: Option<String>,
  labels: Option<Value>,
  change: &tool_call::item_changes::Change,
) -> Result<Vec<String>, tool_call::Refused> {
  let one = match labels::Named::of(item, items, waiting) {
    Ok(labels::Named::One(one)) => one,
    _ => {
      return Err(tool_call::Refused::unanswered(
        "a change of an item's state, place, title, brief or notices names one item, by item: its number or title; \
         nothing was changed",
      ));
    }
  };
  let merge = labels
    .as_ref()
    .map(labels::merge_of)
    .transpose()
    .map_err(tool_call::Refused::unanswered)?;

  let item = tool_call::item_named(service, &one).await?;

  // A merge writes onto the item merged into as well, so that one has to be reached too.
  if let Some(into) = change.merged_into
    && service.room.is_some()
  {
    tool_call::item_named(service, &into.to_string()).await?;
  }

  let mut lines = tool_call::item_changes::change(service, &item, change).await?;

  if let Some(merge) = merge {
    let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);
    let answered = labels::relabel(service, &[id], &merge).await?;

    lines.extend(members(&answered, "changed").iter().map(labels::changed_line));
    lines.extend(members(&answered, "refused").iter().map(labels::refused_line));
  }

  Ok(lines)
}

fn members<'a>(answered: &'a Value, key: &str) -> &'a [Value] {
  answered.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

// A row's answer, saying why the receiver did not name the run's account where it did not.
fn answered_row(mut answer: Value, run: &RunAccount) -> Answer {
  if let Some(why) = &run.unread {
    answer["accountNotRead"] = json!(why.to_string());
  }

  Answer::structured(answer)
}

/// `bmo/todo_approve`: an approval of an item given as the account the run acts as, or its withdrawal with
/// `unapprove`.
pub async fn approve(service: &Service, run: RunAccount, arguments: &Value) -> Answer {
  let args: ApproveArgs = match serde_json::from_value(arguments.clone()) {
    Ok(args) => args,
    Err(why) => return Answer::refusal(format!("todo_approve: {why}")),
  };
  let item = match resolve(service, &args.item).await {
    Ok(item) => item,
    Err(why) => return Answer::refusal(why),
  };
  let id = item.get("id").and_then(Value::as_i64).unwrap_or(0);

  // A withdrawal moves the item back to draft, which takes its approvals off (bmo-job's `docs/api.md`, 「Approvals」).
  let platform = service.for_platform();
  let (moved, recommended, actor) = if args.unapprove {
    match tool_call::patch(&platform, &format!("/items/{id}"), &json!({ "state": "draft" })).await {
      Ok(moved) => (moved, None, "withdrawal"),
      Err(why) => return Answer::refusal(why),
    }
  } else {
    // The approval is the run's account's: it opens what that account holds editor on and is kept as a
    // recommendation elsewhere (docs/tools.md, 「The todo tool」).
    match tool_call::acting::approve_as(service, run.account, id).await {
      Ok(approved) => (approved.item, approved.recommended, "approval"),
      Err(why) => return Answer::refusal(why),
    }
  };

  let state = text(&moved, "state").unwrap_or_default();
  let mut answer = json!({ "id": id, "state": state });

  if let Some(why) = recommended {
    answer["recommendation"] = json!(why.to_string());
  }

  // The approval or withdrawal stands whatever becomes of the note, so a note refused is told beside it.
  if let Some(note) = args.note.filter(|note| !note.trim().is_empty())
    && let Err(why) = tool_call::post(
      &platform,
      &format!("/items/{id}/notes"),
      &json!({ "text": note, "actorName": actor }),
    )
    .await
  {
    answer["noteNotAdded"] = json!(why.to_string());
  }

  answered_row(answer, &run)
}
