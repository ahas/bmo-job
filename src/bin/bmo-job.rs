//! The `bmo-job` command (docs/cli.md): the service, its MCP server, and its OpenAPI document.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use bmo_job::close_watch::Running;
use bmo_job::job_ask::{self, Ending, NewAsk, Receiver, Shown, TALK_EXIT, TalkAsk};
use bmo_job::job_close::{self, Closing, JobCloseArgs, Standing, Stands};
use bmo_job::settle_settings::Accounts;
use bmo_job::todo_cli::{self, AddArgs, StopHereArgs, TodoArgs};
use bmo_job::{PlatformMode, Settings};
use bmo_job_client::JobClient;
use bmo_job_plugin::Start;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "bmo-job", version = bmo_job::VERSION, about = "A todo kept as middleware.")]
struct Command {
  #[command(subcommand)]
  verb: Verb,
}

#[derive(Subcommand)]
enum Verb {
  /// Every noun this command carries, one a line, which `bmo` reads to know which commands are this unit's.
  Nouns,
  /// The work of a job at its end, handed over to the repository's deployment.
  Job {
    #[command(subcommand)]
    verb: JobVerb,
  },
  /// Serves the API by the settings file.
  Serve,
  /// Serves the harness tools over MCP on standard input and output, reaching the service at an address.
  Mcp {
    /// The base address the service's routes stand at.
    #[arg(long, value_name = "url")]
    service: String,
    /// The service's bearer token.
    #[arg(long, env = "BMO_JOB_TOKEN", hide_env_values = true)]
    token: String,
    /// The file of the launcher's unit key, sent before the token.
    #[arg(long, value_name = "path", env = "BMO_JOB_KEY_FILE")]
    key_file: Option<PathBuf>,
    /// The account whose person every call is made for; left out, the calls are the platform's.
    #[arg(long, value_name = "id", env = "BMO_JOB_ACCOUNT")]
    account: Option<i64>,
    /// The account an approval is given as; one it does not reach is kept as the caller's recommendation.
    #[arg(long, value_name = "id", env = "BMO_JOB_APPROVAL_ACCOUNT")]
    approval_account: Option<i64>,
    /// The holder the queues named here are subscribed for.
    #[arg(long, value_name = "name", requires = "queues")]
    holder: Option<String>,
    /// A queue to be told of from the start; may be given several times.
    #[arg(long = "queue", value_name = "name", requires = "holder")]
    queues: Vec<String>,
    /// The experimental capability each event is also pushed on as a message.
    #[arg(long, value_name = "capability")]
    channel: Option<String>,
    /// Tools the server leaves out, comma-separated.
    #[arg(long, value_name = "tools", env = "BMO_JOB_MCP_WITHOUT", value_delimiter = ',')]
    without: Vec<String>,
  },
  /// The item's verbs before they were the job's: each form is refused, naming the `job` verb that takes it.
  #[command(args_conflicts_with_subcommands = true, hide = true)]
  Todo {
    #[command(subcommand)]
    verb: Option<Box<TodoVerb>>,
    /// The item the run finished, by its number, with or without a leading `#`.
    #[arg(long, value_name = "item", conflicts_with_all = ["stop_here", "add"])]
    done: Option<String>,
    /// The item the run stops short on: its account left on it.
    #[arg(long = "stop-here", value_name = "item", conflicts_with_all = ["add"])]
    stop_here: Option<String>,
    /// Raises a new row out of the run's own work.
    #[arg(long)]
    add: bool,
    /// The account of the work: on a closing the final report, on a stop the held one.
    #[arg(long, value_name = "text", allow_hyphen_values = true)]
    report: Option<String>,
    /// What the job's hands could not reach, kept as a held report.
    #[arg(long, value_name = "text", allow_hyphen_values = true)]
    unfinished: Option<String>,
    /// The new row's title.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    title: Option<String>,
    /// What the new row is to reach: its own goal. `--judgement` is the same field.
    #[arg(long, alias = "judgement", value_name = "words", allow_hyphen_values = true)]
    goal: Option<String>,
    /// What stands around the new row's work: its background, where the goal alone does not carry it.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    background: Option<String>,
    /// The strands of notes the new row takes up, as `<id>:<strand>[,<id>:<strand>]`.
    #[arg(long = "from-todo", value_name = "strands")]
    from_todo: Option<String>,
    /// The item the new row was raised from.
    #[arg(long = "raised-by", value_name = "item")]
    raised_by: Option<String>,
    /// A repository the new row's work is in, given again or joined with commas for each; the first is its
    /// assignee, and two or more its label `repositories`. The raising item's where left out.
    #[arg(long = "repository", value_name = "name", value_delimiter = ',')]
    repositories: Vec<String>,
    /// Who writes it; the run's agent where left out.
    #[arg(long, value_name = "name")]
    by: Option<String>,
  },
  /// The queues and their holds read, a queue paused or opened, and one hold added or released.
  Queue {
    #[command(subcommand)]
    verb: bmo_job::operate_cli::QueueVerb,
  },
  /// The leases standing now read, and one broken.
  Lease {
    #[command(subcommand)]
    verb: bmo_job::operate_cli::LeaseVerb,
  },
  /// Prints the OpenAPI document.
  Openapi,
  /// Settles settings that stand from an earlier release: takes out the keys this release no longer reads and names
  /// the account service where they name none (docs/deploy.md, 「Settings from an earlier release」).
  SettleSettings {
    /// The settings file; `env/bmo-job.toml` under the data root where left out.
    #[arg(long, value_name = "file")]
    settings: Option<PathBuf>,
    /// The environment file naming the account service's address; `env/web.env` under the data root where left out.
    #[arg(long, value_name = "file")]
    service: Option<PathBuf>,
    /// The file holding the account service's token; `env/web.token` under the data root where left out.
    #[arg(long, value_name = "file")]
    token_file: Option<PathBuf>,
  },
  /// Moves the old archive's exported rows into this store (docs/schema.md, TODO #1923).
  Import {
    /// The export directory the item's export hand wrote.
    #[arg(long, value_name = "dir")]
    export: PathBuf,
    /// The SQLite database written.
    #[arg(long, value_name = "url")]
    database: String,
    /// Reads, checks and counts everything, and writes nothing.
    #[arg(long)]
    dry_run: bool,
  },
}

#[derive(Subcommand)]
enum TodoVerb {
  /// Sets and takes off labels on items, a merge: the items by their numbers, or every waiting one carrying a label.
  Set {
    /// The items, by their numbers, with or without a leading `#`.
    #[arg(value_name = "item", conflicts_with = "waiting")]
    items: Vec<String>,
    /// Every waiting item (draft, open or held) carrying this label, `key` or `key=value`.
    #[arg(long, value_name = "label")]
    waiting: Option<String>,
    /// A label set, `<key>=<value>`; may be given several times.
    #[arg(long = "label", value_name = "key=value", allow_hyphen_values = true)]
    labels: Vec<String>,
    /// A label key taken off; may be given several times.
    #[arg(long = "unset", value_name = "key")]
    unset: Vec<String>,
    /// One item's state, place, words or notices, the operator's change.
    #[command(flatten)]
    change: Box<bmo_job::operate_cli::ItemFlags>,
  },
  /// One note of an item.
  Note {
    #[command(subcommand)]
    verb: bmo_job::operate_cli::NoteVerb,
  },
}

#[derive(Subcommand)]
enum JobVerb {
  /// Moves an item's work to another agent, model or role on the owner's word: stops its job, changes its labels
  /// and leaves it open for its next launch.
  Reassign {
    /// The item, by its number, with or without a leading `#`.
    #[arg(value_name = "item")]
    item: String,
    /// The agent the work moves to.
    #[arg(long, value_name = "name")]
    agent: Option<String>,
    /// The model the work moves to; with no --agent, the item's agent label is taken off.
    #[arg(long, value_name = "model")]
    model: Option<String>,
    /// The role the work runs as.
    #[arg(long, value_name = "role")]
    role: Option<String>,
    /// Why, in one line: the stopped job's report and the note's words.
    #[arg(long, value_name = "why", allow_hyphen_values = true)]
    reason: Option<String>,
  },
  /// Checks what the job changed, merges its commits onto the remote's main and leaves the item waiting for its
  /// repository's batch deployment.
  Close {
    /// Why this goes live, in English.
    #[arg(long = "then", value_name = "why", allow_hyphen_values = true)]
    then_reason: String,
    /// A reason in English, read for its language alone: the close runs no suite.
    #[arg(long = "skip-suite", value_name = "why", allow_hyphen_values = true)]
    skip_suite: Option<String>,
    /// The item the job works on, which the close writes where it stands onto. `--todo` is its earlier name.
    #[arg(long, alias = "todo", value_name = "item")]
    item: Option<i64>,
    /// A checkout to close, given once for each; with none, the checkout the close runs in.
    #[arg(long = "checkout", value_name = "path")]
    checkouts: Vec<PathBuf>,
  },
  /// Leaves the account of an item's finished work on it from a shell outside a job: the account as a final report
  /// and what it left unfinished as a held one. It moves no state; a job says its work is done with `bmo job done`.
  Account {
    /// The item, by its number, with or without a leading `#`.
    #[arg(value_name = "item")]
    item: String,
    /// The account of the work, kept as the final report.
    #[arg(long, value_name = "text", allow_hyphen_values = true)]
    report: Option<String>,
    /// What the work could not reach, kept as a held report.
    #[arg(long, value_name = "text", allow_hyphen_values = true)]
    unfinished: Option<String>,
    /// Who writes it; the run's agent where left out.
    #[arg(long, value_name = "name")]
    by: Option<String>,
  },
  /// Raises a new row out of the run's own work, a draft in the queue and scope of the item it was raised from.
  Add {
    /// The new row's title.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    title: Option<String>,
    /// What the new row is to reach: its own goal. `--judgement` is the same field.
    #[arg(long, alias = "judgement", value_name = "words", allow_hyphen_values = true)]
    goal: Option<String>,
    /// What stands around the new row's work: its background, where the goal alone does not carry it.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    background: Option<String>,
    /// The strands of notes the new row takes up, as `<id>:<strand>[,<id>:<strand>]`. `--from-todo` is its earlier
    /// name.
    #[arg(long = "from-item", alias = "from-todo", value_name = "strands")]
    from_todo: Option<String>,
    /// The item the new row was raised from.
    #[arg(long = "raised-by", value_name = "item")]
    raised_by: Option<String>,
    /// A repository the new row's work is in, given again or joined with commas for each; the first is its
    /// assignee, and two or more its label `repositories`. The raising item's where left out.
    #[arg(long = "repository", value_name = "name", value_delimiter = ',')]
    repositories: Vec<String>,
    /// Who writes it; the run's agent where left out.
    #[arg(long, value_name = "name")]
    by: Option<String>,
  },
  /// Sets and takes off labels on items, a merge: the items by their numbers, or every waiting one carrying a label;
  /// with the operator's flags, one item's state, place, words or notices.
  Set {
    /// The items, by their numbers, with or without a leading `#`.
    #[arg(value_name = "item", conflicts_with = "waiting")]
    items: Vec<String>,
    /// Every waiting item (draft, open or held) carrying this label, `key` or `key=value`.
    #[arg(long, value_name = "label")]
    waiting: Option<String>,
    /// A label set, `<key>=<value>`; may be given several times.
    #[arg(long = "label", value_name = "key=value", allow_hyphen_values = true)]
    labels: Vec<String>,
    /// A label key taken off; may be given several times.
    #[arg(long = "unset", value_name = "key")]
    unset: Vec<String>,
    /// One item's state, place, words or notices, the operator's change.
    #[command(flatten)]
    change: Box<bmo_job::operate_cli::ItemFlags>,
  },
  /// One note of an item.
  Note {
    #[command(subcommand)]
    verb: bmo_job::operate_cli::NoteVerb,
  },
  /// Leaves the run's account on the item it stops short on as a held report: what is finished and where the next
  /// run picks up. It moves no state; holding the item is its orderer's.
  StopHere {
    /// The item, by its number, with or without a leading `#`.
    #[arg(value_name = "item")]
    item: String,
    /// What is finished and where the next run picks up.
    #[arg(long, value_name = "text", allow_hyphen_values = true)]
    report: Option<String>,
    /// Who writes it; the run's agent where left out.
    #[arg(long, value_name = "name")]
    by: Option<String>,
  },
  /// Puts a question to the job's supervisor in the middle of a job, which settles it or puts it to the owner, and
  /// waits for it to be settled; with --talk answers the talk over the question and waits on it again, or with
  /// --show reads a question or an item's questions.
  Ask {
    /// The item it is asked about. `--todo` is its earlier name.
    #[arg(long, alias = "todo", value_name = "item")]
    item: Option<String>,
    /// What is to be settled or done.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    question: Option<String>,
    /// One option apiece, in the order the room numbers them; none for an open question.
    #[arg(long = "option", value_name = "words", allow_hyphen_values = true)]
    options: Vec<String>,
    /// The option you would take, by its number, where there are options.
    #[arg(long, value_name = "n", allow_hyphen_values = true)]
    recommend: Option<String>,
    /// Why you cannot settle it yourself, in one line.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    why: Option<String>,
    /// The question whose talk this answers, by the number its talk came back with.
    #[arg(long, value_name = "question")]
    talk: Option<String>,
    /// Your answer in the talk.
    #[arg(long, value_name = "words", allow_hyphen_values = true)]
    say: Option<String>,
    /// With --talk: the words ask nothing, an acknowledgement such as that you wait, and are handed to nobody.
    #[arg(long)]
    ack: bool,
    /// Reads the question by its number, or with --item and no number every question asked about the item.
    #[arg(long, value_name = "question", num_args = 0..=1)]
    show: Option<Option<String>>,
  },
}

// What a todo form is answered with: the `job` verb that takes it, with the same words after it.
fn moved(form: &str, verb: &str) -> String {
  format!("todo takes no {form}: an item's verbs are bmo job's, so run {verb} with the same words")
}

// A number as a shell names it, with or without a leading `#`.
fn numbered(said: &str) -> Option<i64> {
  said.trim().trim_start_matches('#').parse().ok()
}

// Who the run writes as: the name given, else the run's agent, else the shell's user. Where none of them names
// anybody it is refused, naming all three.
fn writer(named: Option<String>) -> Result<String, String> {
  let set = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());

  named
    .filter(|name| !name.trim().is_empty())
    .or_else(|| set("BMO_TURN_AGENT"))
    .or_else(|| set("USER"))
    .ok_or_else(|| {
      "nobody is named as the writer: no --by, and neither BMO_TURN_AGENT nor USER is set".to_owned()
    })
}

// What the run was told to stop by: the signals a run and its pane are ended with, heard from this call on.
fn told_to_stop() -> impl std::future::Future<Output = ()> + Send + 'static {
  use tokio::signal::unix::SignalKind;

  bmo_job::told_to_stop(&[SignalKind::terminate(), SignalKind::interrupt(), SignalKind::hangup()])
}

// The run's stop as many waits hear it, heard from this call on: each future the returned call makes ends once
// the run is told to stop, at once where it already was.
fn stop_heard() -> impl Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Clone {
  let (tell, heard) = tokio::sync::watch::channel(false);
  let told = told_to_stop();

  tokio::spawn(async move {
    told.await;
    let _ = tell.send(true);
  });

  move || {
    let mut heard = heard.clone();

    Box::pin(async move {
      if heard.wait_for(|told| *told).await.is_err() {
        std::future::pending::<()>().await;
      }
    })
  }
}

// The close, with where it stands written on the item it was told as it moves, each write made again while the
// service gives no answer, for two minutes at most. It ends at the merge and waits for no deployment. Told to stop
// while its check runs, it ends the check with everything under it, takes its standing off the item and ends as a
// stopped run does. Whatever ends it, its last line says so (docs/cli.md, 「`bmo-job job close`」). With
// checkouts named, it closes them all in one close (「Several checkouts in one close」).
async fn job_close(args: JobCloseArgs, todo: Option<i64>, checkouts: Vec<PathBuf>) -> ExitCode {
  let code = if checkouts.is_empty() {
    closed(args, todo).await
  } else {
    closed_checkouts(args, todo, checkouts).await
  };

  close_ended(code)
}

// The close's last line, which a caller reading its log takes as its end.
fn close_ended(code: u8) -> ExitCode {
  println!("job-close: ended, exit {code}");
  ExitCode::from(code)
}

// The run told to stop: ended at once, its last line said.
fn stopped() -> ! {
  println!("job-close: ended, exit 130");
  std::process::exit(130);
}

// The run's stop as one wait hears it.
type Stop = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

// The item a close writes on, where it was told one and the job service can be named, and whether the hand that
// closes is one the settings mark as supervising, which no review binds.
fn close_item(todo: Option<i64>) -> Option<(JobClient, i64, bool)> {
  todo.and_then(|item| match todo_cli::closing_client() {
    Ok((client, hand)) => Some((client, item, hand)),
    Err(why) => {
      eprintln!("job-close: item {item} is not written on — {why}");
      None
    }
  })
}

// A hand close has no permission to go back to, so giving up takes its entry off the item as ending does; a
// close made by a job leaves the permission it was given standing where it was.
fn kept(hand: bool, standings: &[Stands]) -> Vec<Stands> {
  standings
    .iter()
    .map(|(repository, standing)| {
      (
        repository.clone(),
        match (hand, standing) {
          (true, Standing::GivenUp) => Standing::Off,
          (_, standing) => standing.clone(),
        },
      )
    })
    .collect()
}

// Where the close's repositories stand written on its item, from the close's own thread; a write that does not
// land is said in one line. Answers whether nothing is left unwritten: true where it landed or no item is named.
fn told(
  runtime: &tokio::runtime::Handle,
  item: Option<&(JobClient, i64, bool)>,
  standings: &[Stands],
  stop: &dyn Fn() -> Stop,
) -> bool {
  let Some((client, item, hand)) = item else { return true };

  match runtime.block_on(job_close::keep_standings(
    client,
    *item,
    &kept(*hand, standings),
    job_close::STANDING_WITHIN,
    stop(),
  )) {
    Ok(()) => true,
    Err(why) => {
      eprintln!("job-close: {why}");
      false
    }
  }
}

async fn closed(args: JobCloseArgs, todo: Option<i64>) -> u8 {
  let stop = stop_heard();
  let (root, data_root) = match working_directory().and_then(|root| Ok((root, data_root()?))) {
    Ok(found) => found,
    Err(why) => {
      eprintln!("job-close: refused — {why}");
      return 1;
    }
  };
  let repository = job_close::repository_of(&root);
  let item = close_item(todo);
  let runtime = tokio::runtime::Handle::current();
  let written = item.clone();
  let stop_writing = stop.clone();
  let closing = standing_of(item.as_ref(), &stop_writing).await;
  let running = Running::default();
  let running_now = running.clone();
  let written_for = repository.clone();
  let close = tokio::task::spawn_blocking(move || {
    let steps = job_close::Steps {
      testbed: Path::new("bmo-testbed"),
      clocks: job_close::Clocks::for_checkout(&root),
      running: running_now,
      say: &|line| println!("{line}"),
    };

    job_close::close(&root, &data_root, &args, &steps, &closing, &|standing| {
      told(&runtime, written.as_ref(), &[(written_for.clone(), standing)], &stop_writing);
    })
  });

  awaited(close, running, item, stop(), move || vec![(repository, Standing::GivenUp)]).await
}

// Where the item's closes stand, as the close reads them before it touches a checkout: the record and the hand,
// or nothing where no item is named, which a close made by a job is refused for. The read is kept through a
// service that gives no answer, as every standing the close writes is: without the record nothing is permitted.
async fn standing_of(item: Option<&(JobClient, i64, bool)>, stop: &dyn Fn() -> Stop) -> Closing {
  let Some((client, item, hand)) = item else { return Closing::default() };
  let (item, hand) = (*item, *hand);

  match job_close::keep_record(client, item, job_close::STANDING_WITHIN, stop()).await {
    Ok(record) => Closing {
      item: Some(item),
      record,
      hand,
    },
    Err(why) => {
      eprintln!("job-close: {why}, so nothing is permitted to merge");
      Closing {
        item: Some(item),
        record: vec![],
        hand,
      }
    }
  }
}

async fn closed_checkouts(args: JobCloseArgs, todo: Option<i64>, paths: Vec<PathBuf>) -> u8 {
  let stop = stop_heard();
  let found = working_directory().and_then(|from| {
    let roots = job_close::checkout_roots(&from, &paths)?;
    Ok((from, roots, data_root()?))
  });
  let (from, roots, data_root) = match found {
    Ok(found) => found,
    Err(why) => {
      eprintln!("job-close: refused — {why}");
      return 1;
    }
  };
  let item = close_item(todo);
  let runtime = tokio::runtime::Handle::current();
  let written = item.clone();
  let stop_writing = stop.clone();
  let closing = standing_of(item.as_ref(), &stop_writing).await;
  let waiting = job_close::waiting_commits(&closing.record);
  let running = Running::default();
  let running_now = running.clone();
  // Each repository's standing the item does not carry yet, or carries as `testing`: kept before its write and
  // let go once a write that leaves it off `testing` lands, so a stop that cuts the write still writes it.
  let owed: Arc<Mutex<BTreeMap<String, Standing>>> = Arc::default();
  let owed_now = Arc::clone(&owed);
  let close = tokio::task::spawn_blocking(move || {
    let steps = job_close::Steps {
      testbed: Path::new("bmo-testbed"),
      clocks: job_close::Clocks::for_checkouts(&roots),
      running: running_now,
      say: &|line| println!("{line}"),
    };
    let checkouts = job_close::Checkouts {
      from: &from,
      roots: &roots,
      waiting: &waiting,
    };

    let held = || owed_now.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    job_close::close_checkouts(&checkouts, &data_root, &args, &steps, &closing, &|standings| {
      held().extend(standings.iter().cloned());

      if told(&runtime, written.as_ref(), standings, &stop_writing) {
        let mut held = held();

        for (repository, standing) in standings {
          if *standing != Standing::Testing && held.get(repository) == Some(standing) {
            held.remove(repository);
          }
        }
      }
    })
  });

  awaited(close, running, item, stop(), move || {
    let owed = std::mem::take(&mut *owed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));

    owed
      .into_iter()
      .map(|(repository, standing)| match standing {
        Standing::Testing => (repository, Standing::GivenUp),
        standing => (repository, standing),
      })
      .collect()
  })
  .await
}

// A close run to its end, or to the run's stop: told to stop, the run has no wait left in it: the step it runs is
// ended with everything under it, what `left` names is written once, each repository still `testing` off, and
// the close's own thread ends with the process rather than going on to write after it.
async fn awaited(
  close: tokio::task::JoinHandle<Result<Vec<String>, String>>,
  running: Running,
  item: Option<(JobClient, i64, bool)>,
  stop: Stop,
  left: impl FnOnce() -> Vec<Stands>,
) -> u8 {
  tokio::select! {
    closed = close => match closed {
      Ok(Ok(lines)) => {
        for line in lines {
          println!("{line}");
        }

        0
      }
      Ok(Err(why)) => {
        eprintln!("job-close: refused — {why}");
        1
      }
      Err(why) => {
        eprintln!("job-close: the close did not end — {why}");
        1
      }
    },
    () = stop => {
      let ended = tokio::task::spawn_blocking(move || running.take_down(&job_close::Clocks::default()))
        .await
        .unwrap_or_default();

      if !ended.is_empty() {
        eprintln!("job-close: ended what the step was running: {}", ended.join("; "));
      }

      if let Some((client, item, hand)) = &item {
        let left = kept(*hand, &left());
        let written =
          tokio::time::timeout(job_close::ANSWER_WITHIN, job_close::write_standings(client, *item, &left)).await;

        match written {
          Ok(Ok(())) => {}
          Ok(Err(why)) => eprintln!("job-close: item {item} was not written on: {why}"),
          Err(_) => eprintln!("job-close: item {item} was not written on: the job service gave no answer"),
        }
      }

      eprintln!("job-close: told to stop");
      stopped();
    }
  }
}

// `job account`: the account of an item's finished work left on it from a shell outside a job, each report kept
// printed as JSON and then what the item waits on.
async fn job_account(
  item: String,
  report: Option<String>,
  unfinished: Option<String>,
  by: String,
) -> Result<(), String> {
  if todo_cli::in_job() {
    return Err(format!(
      "a job does not leave item {item}'s account with job account: run bmo job done in this job's shell once \
       nothing of its work is left but the close, the deployment and checks on the live system"
    ));
  }

  let done = numbered(&item).ok_or_else(|| format!("account {item:?} is not an item number"))?;
  let client = todo_cli::client()?;
  let args = TodoArgs {
    done,
    report,
    unfinished,
    by,
  };

  for line in todo_cli::close(&client, &args).await? {
    println!("{line}");
  }

  Ok(())
}

// `job add`: a row raised out of the run's own work, printed as it was filed.
async fn job_add(mut args: AddArgs, raised_by: Option<String>) -> Result<(), String> {
  args.raised_by = match raised_by.as_deref() {
    Some(said) => {
      Some(numbered(said).ok_or_else(|| format!("--raised-by {said:?} is not an item number"))?)
    }
    None => None,
  };

  let client = todo_cli::client()?;

  println!("{}", todo_cli::add(&client, &args).await?);

  Ok(())
}

// `job set`: the labels merged onto the items named, each changed or refused printed on a line of its own; it ends
// 1 where any item was refused.
async fn job_set(
  items: Vec<String>,
  waiting: Option<String>,
  set: Vec<String>,
  unset: Vec<String>,
  flags: bmo_job::operate_cli::ItemFlags,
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

    if bmo_job::operate_cli::ended("job set", bmo_job::operate_cli::item_set(item, &change).await)
      != ExitCode::SUCCESS
    {
      return ExitCode::FAILURE;
    }

    if set.is_empty() && unset.is_empty() {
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

  let args = todo_cli::SetArgs {
    items: numbers,
    waiting,
    set,
    unset,
  };
  let answered = match todo_cli::service() {
    Ok(service) => todo_cli::set(&service, &args).await,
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

// `job reassign`: the move made for the run's agent, a line a step, or the refusal saying why, who may act and the
// next step.
async fn job_reassign(item: String, moved: tool_call::reassign::Move) -> ExitCode {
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
       moves work with its hosted bmo/job_reassign, in the turn that carries the owner's word; nothing was stopped or \
       changed"
    ));
  }

  let Some(number) = numbered(&item) else {
    return refused(&format!("{item:?} is not an item number"));
  };

  if let Err(why) = moved.labels() {
    return refused(&why);
  }

  let agent = std::env::var("BMO_TURN_AGENT").unwrap_or_default();

  if agent.trim().is_empty() {
    return refused(
      "this shell names no BMO_TURN_AGENT, and a job is stopped only in the turn of the agent that carries the \
       owner's word; run it from that turn",
    );
  }
  let reached = todo_cli::service().and_then(|job| {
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

// A talk as the verb was given it: the question's number, the job's words, and whether they ask nothing.
struct Talking {
  question: Option<String>,
  say: Option<String>,
  ack: bool,
}

// The verb asked: a new question or a talk, and how its wait ended as the job reads it.
async fn job_ask(
  todo: Option<String>,
  question: Option<String>,
  options: Vec<String>,
  recommend: Option<String>,
  why: Option<String>,
  talking: Talking,
) -> ExitCode {
  let stop = told_to_stop();
  let Talking {
    question: talk,
    say,
    ack,
  } = talking;

  if ack && talk.is_none() {
    eprintln!(
      "ask: --ack acknowledges a talk: name its question with --talk <question>\n{}",
      job_ask::USAGE
    );

    return ExitCode::FAILURE;
  }

  let reached = todo_cli::client().and_then(|client| Ok((client, Receiver::of_process(&data_root()?)?)));
  let (client, receiver) = match reached {
    Ok(reached) => reached,
    Err(why) => {
      eprintln!("ask: {why}");

      return ExitCode::FAILURE;
    }
  };
  let recommend = recommend.as_deref().and_then(numbered);
  let waited = match talk {
    Some(talk) => {
      let Some(question_id) = numbered(&talk) else {
        eprintln!("ask: --talk {talk:?} is not a question's number\n{}", job_ask::USAGE);

        return ExitCode::FAILURE;
      };
      let asked = TalkAsk {
        question: question_id,
        say: say.unwrap_or_default(),
        options,
        recommend,
        text: question,
        why,
        ack,
      };

      job_ask::talk(&client, &receiver, &asked, stop).await
    }
    None => {
      let asked = NewAsk {
        item: todo.as_deref().and_then(numbered),
        question: question.unwrap_or_default(),
        options,
        recommend,
        why: why.unwrap_or_default(),
        by: match std::env::var("BMO_RUN_NAME").or_else(|_| writer(None)) {
          Ok(by) => by,
          Err(why) => {
            eprintln!("ask: {why}");
            return ExitCode::FAILURE;
          }
        },
      };

      job_ask::ask(&client, &receiver, &asked, stop).await
    }
  };

  match waited {
    Ok(Ending::Settled(line)) => {
      println!("{line}");

      ExitCode::SUCCESS
    }
    Ok(Ending::SettledOnRecommendation { question, line }) => {
      println!("{line}");
      eprintln!(
        "ask: question #{question} was settled on its recommendation, the owner's time having run out"
      );

      ExitCode::SUCCESS
    }
    Ok(Ending::SettledBefore { question, line }) => {
      println!("{line}");
      eprintln!("ask: question #{question} was settled before; its answer stands");

      ExitCode::SUCCESS
    }
    Ok(Ending::Talk(message)) => {
      println!("{message}");

      ExitCode::from(TALK_EXIT)
    }
    Err(why) => {
      eprintln!("{why}");

      ExitCode::FAILURE
    }
  }
}

// `--show`: a question by its number or an item's questions, each printed as JSON on a line of its own.
async fn job_ask_show(todo: Option<String>, question: Option<String>, asked: bool) -> ExitCode {
  let refused = |why: &str| {
    eprintln!("ask: {why}\n{}", job_ask::USAGE);

    ExitCode::FAILURE
  };

  if asked {
    return refused("--show reads, and takes no words of a question or a talk.");
  }

  let shown = match (question, todo) {
    (Some(question), None) => match numbered(&question) {
      Some(id) => Shown::Question(id),
      None => return refused(&format!("--show {question:?} is not a question's number.")),
    },
    (None, Some(todo)) => match numbered(&todo) {
      Some(item) => Shown::Item(item),
      None => return refused(&format!("--item {todo:?} is not an item's number.")),
    },
    (Some(_), Some(_)) => {
      return refused("--show reads a question by its number or an item's questions, not both.");
    }
    (None, None) => return refused("--show names a question's number, or --item names the item."),
  };
  let client = match todo_cli::client() {
    Ok(client) => client,
    Err(why) => {
      eprintln!("ask: {why}");

      return ExitCode::FAILURE;
    }
  };

  match job_ask::show(&client, shown).await {
    Ok(readings) => {
      for reading in readings {
        match serde_json::to_string(&reading) {
          Ok(line) => println!("{line}"),
          Err(why) => {
            eprintln!("ask: {why}");

            return ExitCode::FAILURE;
          }
        }
      }

      ExitCode::SUCCESS
    }
    Err(why) => {
      eprintln!("{why}");

      ExitCode::FAILURE
    }
  }
}

/// The import's report, one table a line.
fn imported(report: &bmo_job::import::Report) -> Result<(), String> {
  for moved in &report.tables {
    println!(
      "{}: {} exported, {} written ({})",
      moved.source, moved.exported, moved.written, moved.note
    );
  }
  println!(
    "{} at snapshot {} read {}: {} rows sampled, {} failures",
    if report.dry_run { "dry run" } else { "import" },
    report.snapshot,
    report.read_at,
    report.sample.checked,
    report.sample.failures.len()
  );
  if report.sample.failures.is_empty() {
    Ok(())
  } else {
    for failure in &report.sample.failures {
      eprintln!("  {failure}");
    }

    Err("the count-and-sample compare failed".to_owned())
  }
}

fn ended(result: Result<(), String>) -> ExitCode {
  match result {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("bmo-job: {why}");
      ExitCode::FAILURE
    }
  }
}

#[tokio::main]
async fn main() -> ExitCode {
  let Command { verb } = Command::parse();
  match verb {
    Verb::Nouns => {
      println!("job");
      println!("job ask\thome");
      println!("todo");
      println!("queue");
      println!("lease");

      ExitCode::SUCCESS
    }
    Verb::Job { verb } => match verb {
      JobVerb::Reassign {
        item,
        agent,
        model,
        role,
        reason,
      } => {
        let moved = tool_call::reassign::Move {
          agent,
          model,
          role,
          reason,
        };

        job_reassign(item, moved).await
      }
      JobVerb::Close {
        then_reason,
        skip_suite,
        item,
        checkouts,
      } => {
        let args = JobCloseArgs {
          then_reason,
          skip_suite,
        };

        job_close(args, item, checkouts).await
      }
      JobVerb::Account {
        item,
        report,
        unfinished,
        by,
      } => ended(match writer(by) {
        Ok(by) => job_account(item, report, unfinished, by).await,
        Err(why) => Err(why),
      }),
      JobVerb::Add {
        title,
        goal,
        background,
        from_todo,
        raised_by,
        repositories,
        by,
      } => ended(match writer(by) {
        Ok(by) => {
          let args = AddArgs {
            title: title.unwrap_or_default(),
            goal: goal.unwrap_or_default(),
            background,
            raised_by: None,
            repositories,
            from_todo,
            by,
          };

          job_add(args, raised_by).await
        }
        Err(why) => Err(why),
      }),
      JobVerb::Set {
        items,
        waiting,
        labels,
        unset,
        change,
      } => job_set(items, waiting, labels, unset, *change).await,
      JobVerb::Note { verb } => bmo_job::operate_cli::note(verb).await,
      JobVerb::StopHere { item, report, by } => ended(
        async {
          let item = numbered(&item).ok_or_else(|| format!("stop-here {item:?} is not an item number"))?;
          let client = todo_cli::client()?;
          let args = StopHereArgs {
            item,
            report,
            by: writer(by)?,
          };

          for line in todo_cli::stop_here(&client, &args).await? {
            println!("{line}");
          }

          Ok::<(), String>(())
        }
        .await,
      ),
      JobVerb::Ask {
        item,
        question,
        options,
        recommend,
        why,
        talk,
        say,
        ack,
        show: Some(show),
      } => {
        let asked = question.is_some()
          || !options.is_empty()
          || recommend.is_some()
          || why.is_some()
          || talk.is_some()
          || say.is_some()
          || ack;

        job_ask_show(item, show, asked).await
      }
      JobVerb::Ask {
        item,
        question,
        options,
        recommend,
        why,
        talk,
        say,
        ack,
        show: None,
      } => {
        let talking = Talking {
          question: talk,
          say,
          ack,
        };

        job_ask(item, question, options, recommend, why, talking).await
      }
    },
    Verb::Todo {
      verb: Some(verb), ..
    } => ended(Err(match *verb {
      TodoVerb::Set { .. } => moved("set", "bmo job set"),
      TodoVerb::Note { .. } => moved("note", "bmo job note"),
    })),
    Verb::Queue { verb } => bmo_job::operate_cli::queue(verb, writer).await,
    Verb::Lease { verb } => bmo_job::operate_cli::lease(verb).await,
    Verb::Todo {
      verb: None,
      done,
      stop_here,
      add,
      ..
    } => ended(Err(if add {
      moved("--add", "bmo job add")
    } else if let Some(said) = stop_here {
      moved("--stop-here", &format!("bmo job stop-here {said}"))
    } else if let Some(said) = done {
      if todo_cli::in_job() {
        format!(
          "a job does not close item {said} with todo --done: run bmo job done in this job's shell once nothing of \
           its work is left but the close, the deployment and checks on the live system, and say what is \
           unfinished in your report, which your supervisor reads"
        )
      } else {
        moved("--done", &format!("bmo job account {said}"))
      }
    } else {
      "todo takes nothing: an item's verbs are bmo job's — job add, job set, job note, job account, job \
       stop-here, and in a job's shell job done"
        .to_owned()
    })),
    Verb::Serve => ended(match Settings::load(&Settings::place()) {
      Ok(settings) => match data_root() {
        Ok(data_root) => bmo_job::serve(settings, PlatformMode::read(&data_root), &data_root).await,
        Err(why) => Err(why),
      },
      Err(why) => Err(why),
    }),
    Verb::Mcp {
      service,
      token,
      key_file,
      account,
      approval_account,
      holder,
      queues,
      channel,
      without,
    } => ended(
      bmo_job_plugin::serve_stdio(Start {
        service,
        token,
        key_file,
        account,
        approval_account,
        holder,
        queues,
        channel,
        without: without
          .into_iter()
          .map(|name| name.trim().to_owned())
          .filter(|name| !name.is_empty())
          .collect(),
      })
      .await,
    ),
    Verb::Openapi => ended(
      std::io::stdout()
        .write_all(bmo_job_plugin::openapi_json().as_bytes())
        .map_err(|error| format!("the document could not be written: {error}")),
    ),
    Verb::SettleSettings {
      settings,
      service,
      token_file,
    } => {
      let settled = data_root().and_then(|root| {
        let env = root.join("env");

        bmo_job::settle_settings::settle(
          &settings.unwrap_or_else(|| env.join("bmo-job.toml")),
          &service.unwrap_or_else(|| env.join("web.env")),
          &token_file.unwrap_or_else(|| env.join("web.token")),
        )
      });

      ended(settled.map(|settled| {
        for key in &settled.dropped {
          println!("settings: took out {key}, which this release no longer reads");
        }
        match settled.accounts {
          Accounts::Stood => println!("accounts: the settings name the account service already"),
          Accounts::Added => println!("accounts: added"),
          Accounts::NoService(why) => println!("accounts: no account service to name, {why}"),
        }
        match settled.kept {
          Some(kept) => println!("settings: settled; as they stood they are kept as {}", kept.display()),
          None => println!("settings: they read as they stand"),
        }
      }))
    }
    Verb::Import {
      export,
      database,
      dry_run,
    } => ended(
      bmo_job::import::run(&database, &export, dry_run)
        .await
        .and_then(|report| imported(&report)),
    ),
  }
}

/// The platform's data root: the one the environment names, else the platform's default under the home directory.
/// Where neither variable is set it is refused, naming both.
fn data_root() -> Result<PathBuf, String> {
  std::env::var_os("BMO_DATA_DIR")
    .map(PathBuf::from)
    .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/bmo/data")))
    .ok_or_else(|| "the data root is set nowhere: neither BMO_DATA_DIR nor HOME is set".to_owned())
}

/// The directory the command runs in, refused where it cannot be read.
fn working_directory() -> Result<PathBuf, String> {
  std::env::current_dir().map_err(|why| format!("the working directory cannot be read: {why}"))
}
