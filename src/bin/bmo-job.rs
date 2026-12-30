//! The `bmo-job` command (docs/cli.md): the service, its MCP server, and its OpenAPI document.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use bmo_job::ask_cli::{Talking, job_ask, job_ask_show};
use bmo_job::close_cli::job_close;
use bmo_job::item_cli::{
  self, AddArgs, StopHereArgs, job_account, job_add, job_deploy_order, job_reassign, job_set,
};
use bmo_job::job_close::JobCloseArgs;
use bmo_job::settle_settings::Accounts;
use bmo_job::shell::{data_root, numbered, writer};
use bmo_job::{PlatformMode, Settings};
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
  /// Adds to the item's deploy order that one repository is deployed before another, and prints the whole order.
  DeployOrder {
    /// The item, by its number, with or without a leading `#`.
    #[arg(value_name = "item")]
    item: String,
    /// The repository deployed first.
    #[arg(long, value_name = "repository")]
    first: String,
    /// The repository deployed after it.
    #[arg(long, value_name = "repository")]
    then: String,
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
      JobVerb::DeployOrder { item, first, then } => ended(job_deploy_order(item, first, then).await),
      JobVerb::Note { verb } => bmo_job::operate_cli::note(verb).await,
      JobVerb::StopHere { item, report, by } => ended(
        async {
          let item = numbered(&item).ok_or_else(|| format!("stop-here {item:?} is not an item number"))?;
          let client = item_cli::client()?;
          let args = StopHereArgs {
            item,
            report,
            by: writer(by)?,
          };

          for line in item_cli::stop_here(&client, &args).await? {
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
    Verb::Queue { verb } => bmo_job::operate_cli::queue(verb, writer).await,
    Verb::Lease { verb } => bmo_job::operate_cli::lease(verb).await,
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
  }
}
