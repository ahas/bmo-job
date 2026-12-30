//! The item's verbs from a shell (docs/cli.md, 「The item's verbs」): the account a worker leaves on its item when it ends it or stops
//! short, the step it leaves for a later stage of its item, and the row it raises for what it found, all through
//! the job service's own routes. A run moves no item's state: whoever ordered the work does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bmo_job_client::{JobClient, NewItem, NewReport, Report, ReportKind, ReviewKind, ReviewQuery};

use serde_json::{Value, json};
use tool_call::Service;
use tool_call::labels::{self, Named};

use crate::job_close::{waiting_commit, waiting_commits};
use crate::outside::outside_refusal;
use crate::shell::{numbered, run_variable};
use crate::{Settings, same_repository};

/// What a closing hands the service: the item, its report and what it could not reach, and the actor the
/// reports are kept under.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountArgs {
  pub done: i64,
  pub report: Option<String>,
  pub unfinished: Option<String>,
  pub by: String,
}

/// The client a verb reaches the job service with: the address and token the worker's run already carries
/// (docs/cli.md), else the deployment's settings beside the binary.
pub fn client() -> Result<JobClient, String> {
  let service = service()?;

  JobClient::new(&service.url, service.token).map_err(|why| why.to_string())
}

/// The mark the job runner puts on its own process and hands down the job's pane, which is how a program tells a
/// job's run from a supervisor's turn or a shell of a person's own.
const JOB_RUNNER_MARKER: &str = "BMO_TASK_LOCKED";

/// The variable naming the supervisors' own caller token, which the deployment's settings mark as supervising the
/// work (docs/settings.md, `[callers]`).
const SUPERVISOR_TOKEN: &str = "BMO_JOB_CHAT_TOKEN";

/// Whether this process runs inside a job.
pub fn in_job() -> bool {
  nonempty(JOB_RUNNER_MARKER).is_some()
}

/// The client a close reaches the job service with, and whether it closes by hand. A job's own run is the
/// deployment's shared caller, which the settings leave unmarked and whose merge a review must permit; outside a
/// job the supervisors' own caller is taken where the deployment names one, so a supervisor's or a person's own
/// hand close permits itself and is bound to no review (docs/api.md, 「Where its closes stand」).
pub fn closing_client() -> Result<(JobClient, bool), String> {
  let url = nonempty("BMO_JOB_URL");
  let from_file = |name: &str| std::env::var(name).ok().map(|path| PathBuf::from(path.trim()));

  if !in_job()
    && let (Some(url), Some(token)) = (
      url.as_deref(),
      nonempty(SUPERVISOR_TOKEN).or_else(|| {
        from_file(&format!("{SUPERVISOR_TOKEN}_FILE")).and_then(|path| std::fs::read_to_string(path).ok())
      }),
    )
    && !token.trim().is_empty()
  {
    return JobClient::new(url.trim_end_matches('/'), token.trim())
      .map(|client| (client, true))
      .map_err(|why| why.to_string());
  }

  client().map(|client| (client, false))
}

/// The job service's address and token, as `client` reaches it.
pub fn service() -> Result<Service, String> {
  let from_file = |name: &str| std::env::var(name).ok().map(|path| PathBuf::from(path.trim()));
  if let Some(url) = nonempty("BMO_JOB_URL") {
    let token = nonempty("BMO_JOB_TOKEN")
      .or_else(|| from_file("BMO_JOB_TOKEN_FILE").and_then(|path| std::fs::read_to_string(path).ok()))
      .map(|token| token.trim().to_owned())
      .filter(|token| !token.is_empty())
      .ok_or("BMO_JOB_URL names the job service but no BMO_JOB_TOKEN or BMO_JOB_TOKEN_FILE does")?;

    return Ok(Service::new(url.trim_end_matches('/'), token));
  }

  let settings = Settings::load(&settings_place())?;
  let listen = settings.server.listen.trim();
  let listen = listen
    .strip_prefix("0.0.0.0:")
    .map(|rest| format!("127.0.0.1:{rest}"))
    .or_else(|| listen.strip_prefix("[::]:").map(|rest| format!("[::1]:{rest}")))
    .unwrap_or_else(|| listen.to_owned());
  let base = if listen.starts_with("http://") || listen.starts_with("https://") {
    listen
  } else {
    format!("http://{listen}")
  };

  Ok(Service::new(base, settings.token()?))
}

/// The settings file: the one the environment names, else `settings.toml` in the working directory, else the
/// release's own file beside the binary.
fn settings_place() -> PathBuf {
  let named = Settings::place();
  if named.exists() {
    return named;
  }

  std::env::current_exe()
    .ok()
    .and_then(|exe| exe.parent().map(Path::to_path_buf))
    .and_then(|bin| bin.parent().map(|release| release.join("settings.toml")))
    .filter(|beside| beside.exists())
    .unwrap_or(named)
}

fn nonempty(name: &str) -> Option<String> {
  std::env::var(name)
    .ok()
    .map(|value| value.trim().to_owned())
    .filter(|value| !value.is_empty())
}

/// Whether the item's review stands open (docs/api.md, "Reviews"): it holds an entry, and its last is not
/// `accepted`.
async fn review_open(client: &JobClient, item: i64) -> Result<bool, String> {
  let mut after = None;
  let mut last = None;

  loop {
    let query = ReviewQuery {
      after,
      limit: Some(500),
      ..ReviewQuery::default()
    };
    let page = client
      .reviews(item, &query)
      .await
      .map_err(|why| format!("item {item}'s review could not be read: {why}"))?;

    if let Some(entry) = page.items.last() {
      after = Some(entry.id);
      last = Some(entry.kind);
    }

    if !page.more {
      return Ok(last.is_some_and(|kind| kind != ReviewKind::Accepted));
    }
  }
}

/// The label that names a held report the unfinished note of finished work (docs/cli.md, 「The item's verbs」),
/// telling it from a hold's reason and a stop-here account, both held reports with no labels. The service does
/// not read it; whoever shows the item's reports does.
pub const UNFINISHED_ACCOUNT_LABEL: (&str, &str) = ("account", "unfinished");

/// The run's account of the finished work left on the item: its unfinished note kept as a held report labelled
/// so and its account as a final report. The item's state stays as it stands: it is done once whoever ordered the
/// work takes it — its review, or whoever puts a waiting commit live —, and the last line says which it waits on.
/// Each answer is printed as its JSON on a line.
pub async fn close(client: &JobClient, args: &AccountArgs) -> Result<Vec<String>, String> {
  if args.done <= 0 {
    return Err("job account names the item by a positive number".to_owned());
  }

  let by = args.by.trim();
  if by.is_empty() {
    return Err("the closing names who writes it with --by, BMO_RUN_AGENT or USER".to_owned());
  }

  let texts = [
    args.report.as_deref().unwrap_or_default(),
    args.unfinished.as_deref().unwrap_or_default(),
  ];

  if let Some(refusal) = outside_refusal(&texts) {
    return Err(refusal);
  }

  let mut lines = vec![];

  if let Some(unfinished) = args.unfinished.as_deref().map(str::trim).filter(|said| !said.is_empty()) {
    let (key, value) = UNFINISHED_ACCOUNT_LABEL;
    let labels = BTreeMap::from([(key.to_owned(), value.to_owned())]);
    let kept = report(client, args.done, ReportKind::Held, unfinished, by, labels).await?;

    lines.push(serde_json::to_string(&kept).unwrap_or_default());
  }

  if let Some(account) = args.report.as_deref().map(str::trim).filter(|said| !said.is_empty()) {
    let kept = report(client, args.done, ReportKind::Final, account, by, BTreeMap::new()).await?;

    lines.push(serde_json::to_string(&kept).unwrap_or_default());
  }

  let stands = client
    .item(args.done)
    .await
    .map_err(|why| format!("item {} could not be read: {why}", args.done))?;

  lines.push(
    match waiting_commit(&stands) {
      Some(commit) => serde_json::json!({
        "itemId": args.done,
        "state": stands.state,
        "waitsOn": "deployment",
        "commit": commit,
        "commits": waiting_commits(&stands.close_record),
      }),
      None if review_open(client, args.done).await? => {
        serde_json::json!({ "itemId": args.done, "state": stands.state, "waitsOn": "review" })
      }
      None => serde_json::json!({ "itemId": args.done, "state": stands.state, "waitsOn": "orderer" }),
    }
    .to_string(),
  );

  Ok(lines)
}

async fn report(
  client: &JobClient,
  item: i64,
  kind: ReportKind,
  body: &str,
  by: &str,
  labels: BTreeMap<String, String>,
) -> Result<Report, String> {
  client
    .add_report(
      item,
      &NewReport {
        kind,
        body: body.to_owned(),
        actor_name: by.to_owned(),
        labels,
      },
    )
    .await
    .map_err(|why| format!("item {item} did not keep its report: {why}"))
}

/// What a job leaves on an item it stops short on: its account of what is finished and where the next run picks
/// up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StopHereArgs {
  pub item: i64,
  pub report: Option<String>,
  pub by: String,
}

/// The run's account left on the item as a held report. The item's state stays as it stands: holding it is its
/// orderer's.
pub async fn stop_here(client: &JobClient, args: &StopHereArgs) -> Result<Vec<String>, String> {
  let by = args.by.trim();
  if by.is_empty() {
    return Err("the account names who writes it with --by, BMO_RUN_AGENT or USER".to_owned());
  }

  let Some(account) = args.report.as_deref().map(str::trim).filter(|said| !said.is_empty()) else {
    return Err(
      "--stop-here takes --report '<what is finished and where the next run picks up>'".to_owned(),
    );
  };

  if let Some(refusal) = outside_refusal(&[account]) {
    return Err(refusal);
  }

  let kept = report(client, args.item, ReportKind::Held, account, by, BTreeMap::new()).await?;

  Ok(vec![serde_json::to_string(&kept).unwrap_or_default()])
}

/// A row a job raises out of its own work: its own goal, and the background where the goal does not carry what is
/// going on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddArgs {
  pub title: String,
  /// What the row is to reach: its own goal.
  pub goal: String,
  /// What stands around the work; left out, the row carries no background.
  pub background: Option<String>,
  pub raised_by: Option<i64>,
  /// The repositories the row's work is in, the first its assignee; the raising item's where none is named.
  pub repositories: Vec<String>,
  pub from_todo: Option<String>,
  pub by: String,
}

/// The label naming every repository a row's work spans (docs/cli.md, 「The item's verbs」). The service does not
/// read it; whoever lends a run its checkouts does.
pub const REPOSITORIES_LABEL: &str = "repositories";

/// The label naming the supervisor that ordered an item (docs/cli.md, 「`bmo-job job ask`」), agency's own, written
/// when its supervisor files one. The service does not read it; whoever tells of the item speaks in that voice.
pub const ORDERED_BY: &str = "ordered-by";

// Whether a raise may name this orderer: its label's list holds it, or the label has no list.
async fn takes_orderer(client: &JobClient, name: &str) -> Result<bool, String> {
  match client.label_values(ORDERED_BY).await {
    Ok(list) => Ok(list.values.iter().any(|allowed| allowed == name)),
    Err(why) if why.status() == Some(404) => Ok(true),
    Err(why) => Err(format!("the list of {ORDERED_BY} names could not be read: {why}")),
  }
}

/// The row raised in the queue and scope of the item it was raised from, a draft until a person approves it,
/// assigned to the first repository named, else to the raising item's own. Where two repositories or more are
/// named, each once in the order given, the whole list is its label `repositories`, joined with commas.
pub async fn add(client: &JobClient, args: &AddArgs) -> Result<String, String> {
  if args.title.trim().is_empty() {
    return Err("--add takes --title '<title>'".to_owned());
  }

  if args.goal.trim().is_empty() {
    return Err(
      "--add takes --goal '<what the row is to reach>' (--judgement is the same field), and --background '<what \
       stands around the work>' where the goal alone leaves whoever reads the row guessing"
        .to_owned(),
    );
  }

  let Some(raised_by) = args.raised_by else {
    return Err("--add takes --raised-by <your item>".to_owned());
  };
  let from = client
    .item(raised_by)
    .await
    .map_err(|why| format!("item {raised_by} could not be read: {why}"))?;
  let mut labels = BTreeMap::new();

  if let Some(strands) = args.from_todo.as_deref().map(str::trim).filter(|strands| !strands.is_empty()) {
    labels.insert("from-todo".to_owned(), strands.to_owned());
  }

  // A row raised out of an item is the same supervisor's work: it carries that item's orderer, so a question
  // about it is told in the voice its orderer's own notices use. A name the published list no longer holds is left
  // behind, since the service refuses a raise that sets it.
  if let Some(ordered_by) = from
    .labels
    .get(ORDERED_BY)
    .map(String::as_str)
    .map(str::trim)
    .filter(|name| !name.is_empty())
    && takes_orderer(client, ordered_by).await?
  {
    labels.insert(ORDERED_BY.to_owned(), ordered_by.to_owned());
  }

  let mut repositories: Vec<&str> = Vec::with_capacity(args.repositories.len());

  for repository in args.repositories.iter().map(|repository| repository.trim()) {
    if !repository.is_empty() && !repositories.contains(&repository) {
      repositories.push(repository);
    }
  }

  if repositories.len() > 1 {
    labels.insert(REPOSITORIES_LABEL.to_owned(), repositories.join(","));
  }

  let by = args.by.trim();
  let assignee = repositories.first().map(|repository| (*repository).to_owned()).or(from.assignee_name);
  let raised = client
    .create_item(&NewItem {
      title: args.title.trim().to_owned(),
      goal: args.goal.trim().to_owned(),
      background: args
        .background
        .as_deref()
        .map(str::trim)
        .filter(|words| !words.is_empty())
        .map(str::to_owned),
      queue_name: from.queue_name,
      assignee_name: assignee,
      requester_name: (!by.is_empty()).then(|| by.to_owned()),
      scope: from.scope,
      labels,
      raised_by: Some(raised_by),
      ..NewItem::default()
    })
    .await
    .map_err(|why| format!("the row was not raised: {why}"))?;

  Ok(serde_json::to_string(&raised).unwrap_or_default())
}

/// The label naming the order an item's repositories are deployed in, `<first>><then>` pairs joined with commas
/// (docs/cli.md, 「The item's verbs」). The service does not read it; whoever deploys does.
pub const DEPLOY_ORDER_LABEL: &str = "deploy-order";

/// One more pair on the item's deploy order, and the whole order as it then stands. A pair the label already
/// holds writes nothing; one that would close a ring with it is refused. What the label holds stays as written.
pub async fn deploy_order(service: &Service, item: i64, first: &str, then: &str) -> Result<String, String> {
  let (first, then) = (first.trim(), then.trim());

  if [first, then].iter().any(|name| name.is_empty() || name.contains([',', '>'])) {
    return Err("--first and --then each name one repository".to_owned());
  }

  if same_repository(first, then) {
    return Err(format!("{first} and {then} are one repository, which has no order with itself"));
  }

  let read = tool_call::get(service, &format!("/items/{item}"), &[]).await?;
  let held = read["labels"][DEPLOY_ORDER_LABEL].as_str().unwrap_or_default().trim();
  let pairs: Vec<(&str, &str)> = held.split(',').filter_map(|part| part.split_once('>')).collect();

  if pairs.iter().any(|(a, b)| same_repository(a, first) && same_repository(b, then)) {
    return Ok(held.to_owned());
  }

  if goes_before(&pairs, then, first) {
    return Err(format!(
      "item {item} already orders {then} before {first} ({held}), so {first} before {then} would close a ring; \
       nothing was changed. Where the standing order is wrong, its orderer changes the label {DEPLOY_ORDER_LABEL}"
    ));
  }

  let added = format!("{first}>{then}");
  let order = if held.is_empty() { added } else { format!("{held},{added}") };
  let merge = serde_json::Map::from_iter([(DEPLOY_ORDER_LABEL.to_owned(), json!(order))]);
  let answered = labels::relabel(service, &[item], &merge).await?;

  if let Some(refused) = answered["refused"].as_array().and_then(|refused| refused.first()) {
    return Err(labels::refused_line(refused));
  }

  Ok(order)
}

// Whether the pairs lead from `first` to `then`, directly or through others.
fn goes_before(pairs: &[(&str, &str)], first: &str, then: &str) -> bool {
  let mut reached = vec![first];
  let mut at = 0;

  while let Some(&repository) = reached.get(at) {
    for &(before, after) in pairs {
      if same_repository(before, repository) && !reached.iter().any(|seen| same_repository(seen, after)) {
        reached.push(after);
      }
    }

    at += 1;
  }

  reached.iter().any(|repository| same_repository(repository, then))
}

/// Labels set and taken off on the items a shell names (docs/cli.md, 「The item's verbs」): by their numbers, or every
/// waiting item carrying a label.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetArgs {
  pub items: Vec<i64>,
  pub waiting: Option<String>,
  /// Each `<key>=<value>` set.
  pub set: Vec<String>,
  /// Each key taken off.
  pub unset: Vec<String>,
}

/// The labels merged onto the items named through `PATCH /items`: each item changed printed as its JSON, then each
/// refused with the step that mends it. Answers the lines and whether every item changed.
pub async fn set(service: &Service, args: &SetArgs) -> Result<(Vec<String>, bool), String> {
  let mut merge = serde_json::Map::new();

  for said in &args.set {
    let Some((key, value)) = said.split_once('=').filter(|(key, _)| !key.trim().is_empty()) else {
      return Err(format!("--label {said:?} is not <key>=<value>"));
    };

    merge.insert(key.trim().to_owned(), json!(value.trim()));
  }

  for key in args.unset.iter().map(|key| key.trim()).filter(|key| !key.is_empty()) {
    merge.insert(key.to_owned(), Value::Null);
  }

  if merge.is_empty() {
    return Err("set takes --label <key>=<value> or --unset <key>, at least one".to_owned());
  }

  let named = Named::of(None, Some(args.items.clone()), args.waiting.clone()).map_err(
    |_| "set names the items by their numbers, or every waiting one with --waiting <label>, not both",
  )?;
  let ids = named.ids(service).await?;
  let answered = labels::relabel(service, &ids, &merge).await?;
  let mut lines = Vec::new();
  let listed = |key: &str| answered.get(key).and_then(Value::as_array).cloned().unwrap_or_default();

  for item in listed("changed") {
    lines.push(item.to_string());
  }

  let refused = listed("refused");

  for mut one in refused.iter().cloned() {
    let code = one.get("code").and_then(Value::as_str).unwrap_or_default().to_owned();

    one["next"] = json!(labels::next_step(&code));
    lines.push(one.to_string());
  }

  Ok((lines, refused.is_empty()))
}

// `job account`: the account of an item's finished work left on it from a shell outside a job, each report kept
// printed as JSON and then what the item waits on.
pub async fn job_account(
  item: String,
  report: Option<String>,
  unfinished: Option<String>,
  by: String,
) -> Result<(), String> {
  if in_job() {
    return Err(format!(
      "a job does not leave item {item}'s account with job account: run bmo job done in this job's shell once \
       nothing of its work is left but the close, the deployment and checks on the live system"
    ));
  }

  let done = numbered(&item).ok_or_else(|| format!("account {item:?} is not an item number"))?;
  let client = client()?;
  let args = AccountArgs {
    done,
    report,
    unfinished,
    by,
  };

  for line in close(&client, &args).await? {
    println!("{line}");
  }

  Ok(())
}

// `job add`: a row raised out of the run's own work, printed as it was filed.
pub async fn job_add(mut args: AddArgs, raised_by: Option<String>) -> Result<(), String> {
  args.raised_by = match raised_by.as_deref() {
    Some(said) => {
      Some(numbered(said).ok_or_else(|| format!("--raised-by {said:?} is not an item number"))?)
    }
    None => None,
  };

  let client = client()?;

  println!("{}", add(&client, &args).await?);

  Ok(())
}

// `job set`: the labels merged onto the items named, each changed or refused printed on a line of its own; it ends
// 1 where any item was refused.
pub async fn job_set(
  items: Vec<String>,
  waiting: Option<String>,
  labels: Vec<String>,
  unset: Vec<String>,
  flags: crate::operate_cli::ItemFlags,
) -> ExitCode {
  let change = match flags.change() {
    Ok(change) => change,
    Err(why) => {
      eprintln!("job set: refused — {why}");
      return ExitCode::FAILURE;
    }
  };

  // One item's state, place, words or notices are the operator's change, made first; its labels, where named too,
  // are then merged as any other's.
  if change.names_anything() {
    let [item] = items.as_slice() else {
      eprintln!(
        "job set: refused — a change of an item's state, place, title, brief or notices names one item by its \
         number, and no --waiting; nothing was changed"
      );
      return ExitCode::FAILURE;
    };

    if waiting.is_some() {
      eprintln!("job set: refused — --waiting names labels alone; nothing was changed");
      return ExitCode::FAILURE;
    }

    if crate::operate_cli::ended("job set", crate::operate_cli::item_set(item, &change).await)
      != ExitCode::SUCCESS
    {
      return ExitCode::FAILURE;
    }

    if labels.is_empty() && unset.is_empty() {
      return ExitCode::SUCCESS;
    }
  }

  let mut numbers = Vec::with_capacity(items.len());

  for said in &items {
    match numbered(said) {
      Some(number) => numbers.push(number),
      None => {
        eprintln!("job set: {said:?} is not an item number");
        return ExitCode::FAILURE;
      }
    }
  }

  let args = SetArgs {
    items: numbers,
    waiting,
    set: labels,
    unset,
  };
  let answered = match service() {
    Ok(service) => set(&service, &args).await,
    Err(why) => Err(why),
  };

  match answered {
    Ok((lines, every)) => {
      for line in lines {
        println!("{line}");
      }

      if every { ExitCode::SUCCESS } else { ExitCode::FAILURE }
    }
    Err(why) => {
      eprintln!("job set: {why}");
      ExitCode::FAILURE
    }
  }
}

// `job stop-here`: the run's account left on the item, printed as it was kept.
pub async fn job_stop_here(item: String, report: Option<String>, by: String) -> Result<(), String> {
  let item = numbered(&item).ok_or_else(|| format!("stop-here {item:?} is not an item number"))?;
  let client = client()?;

  for line in stop_here(&client, &StopHereArgs { item, report, by }).await? {
    println!("{line}");
  }

  Ok(())
}

// `job deploy-order`: the pair added to the item's order, and the whole order printed.
pub async fn job_deploy_order(item: String, first: String, then: String) -> Result<(), String> {
  let number = numbered(&item).ok_or_else(|| format!("deploy-order {item:?} is not an item number"))?;
  let order = deploy_order(&service()?, number, &first, &then).await?;

  println!("{DEPLOY_ORDER_LABEL}: {order}");

  Ok(())
}

// `job reassign`: the move made for the run's agent, a line a step, or the refusal saying why, who may act and the
// next step.
pub async fn job_reassign(item: String, moved: tool_call::reassign::Move) -> ExitCode {
  let refused = |why: &str| {
    eprintln!("reassign: refused — {why}");
    ExitCode::FAILURE
  };
  // A harness's shell, and a job's run within it, may set any variable it likes, the agent's name among them: the
  // verb is a person's shell's alone, and a supervisor moves work through its hosted entry, whose agent is the
  // record's holder.
  if let Some(variable) = ["CLAUDE_PID", "BMO_RUN_NAME"]
    .into_iter()
    .find(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty()))
  {
    return refused(&format!(
      "this shell is a harness's or a job's ({variable} is set), and its variables can name any agent: a supervisor \
       moves work with its hosted bmo/job_reassign; nothing was stopped or changed"
    ));
  }

  let Some(number) = numbered(&item) else {
    return refused(&format!("{item:?} is not an item number"));
  };

  if let Err(why) = moved.labels() {
    return refused(&why);
  }

  let agent = run_variable("BMO_RUN_AGENT").unwrap_or_default();

  if agent.trim().is_empty() {
    return refused(
      "this shell names no BMO_RUN_AGENT, and a job is stopped only for an agent named in the shell; set \
       BMO_RUN_AGENT and run it again",
    );
  }
  let reached = service().and_then(|job| {
    let agency = tool_call::agency_service_of_job(&tool_call::Session::default())?;
    Ok((job, agency))
  });
  let (job, agency) = match reached {
    Ok(reached) => reached,
    Err(why) => return refused(&format!("{why}: nothing was stopped or changed")),
  };
  let read = match tool_call::get(&job, &format!("/items/{number}"), &[]).await {
    Ok(read) => read,
    Err(why) => return refused(&format!("item {number} could not be read: {why}")),
  };
  let reach = tool_call::reassign::Reach {
    job: &job,
    agency: &agency,
    agent: &agent,
  };

  match tool_call::reassign::reassign(reach, &read, &moved).await {
    Ok(lines) => {
      for line in lines {
        println!("{line}");
      }

      ExitCode::SUCCESS
    }
    Err(why) => refused(&why),
  }
}
