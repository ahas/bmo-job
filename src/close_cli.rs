//! `bmo-job job close` as the command runs it: the close on a thread of its own, where it stands written on its item
//! as it moves, and the run's stop (docs/cli.md, 「`bmo-job job close`」).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use bmo_job_client::JobClient;

use crate::close_watch::Running;
use crate::item_cli;
use crate::job_close::{self, Closing, JobCloseArgs, Standing, Stands};
use crate::shell::{data_root, stop_heard, working_directory};

// The close, with where it stands written on the item it was told as it moves, each write made again while the
// service gives no answer, for two minutes at most. It ends at the merge and waits for no deployment. Told to stop
// while its check runs, it ends the check with everything under it, takes its standing off the item and ends as a
// stopped run does. Whatever ends it, its last line says so (docs/cli.md, 「`bmo-job job close`」). With
// checkouts named, it closes them all in one close (「Several checkouts in one close」).
pub async fn job_close(args: JobCloseArgs, item_number: Option<i64>, checkouts: Vec<PathBuf>) -> ExitCode {
  let code = if checkouts.is_empty() {
    closed(args, item_number).await
  } else {
    closed_checkouts(args, item_number, checkouts).await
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
fn close_item(item_number: Option<i64>) -> Option<(JobClient, i64, bool)> {
  item_number.and_then(|item| match item_cli::closing_client() {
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

async fn closed(args: JobCloseArgs, item_number: Option<i64>) -> u8 {
  let stop = stop_heard();
  let (root, data_root) = match working_directory().and_then(|root| Ok((root, data_root()?))) {
    Ok(found) => found,
    Err(why) => {
      eprintln!("job-close: refused — {why}");
      return 1;
    }
  };
  let repository = job_close::repository_of(&root);
  let item = close_item(item_number);
  let runtime = tokio::runtime::Handle::current();
  let written = item.clone();
  let stop_writing = stop.clone();
  let closing = standing_of(item.as_ref(), &stop_writing).await;
  let running = Running::default();
  let running_now = running.clone();
  let owed = Owed::default();
  let owed_now = owed.clone();
  let roots = vec![root.clone()];
  let close = tokio::task::spawn_blocking(move || {
    let steps = job_close::Steps {
      testbed: Path::new("bmo-testbed"),
      clocks: job_close::Clocks::for_checkout(&root),
      running: running_now,
      say: &|line| println!("{line}"),
    };

    job_close::close(&root, &data_root, &args, &steps, &closing, &|standing| {
      owed_now.tell(&runtime, written.as_ref(), &[(repository.clone(), standing)], &stop_writing);
    })
  });

  awaited(close, (running, roots), item, stop(), move || owed.left()).await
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

async fn closed_checkouts(args: JobCloseArgs, item_number: Option<i64>, paths: Vec<PathBuf>) -> u8 {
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
  let item = close_item(item_number);
  let runtime = tokio::runtime::Handle::current();
  let written = item.clone();
  let stop_writing = stop.clone();
  let closing = standing_of(item.as_ref(), &stop_writing).await;
  let waiting = job_close::waiting_commits(&closing.record);
  let running = Running::default();
  let running_now = running.clone();
  let owed = Owed::default();
  let owed_now = owed.clone();
  let stopped_roots = roots.clone();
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

    job_close::close_checkouts(&checkouts, &data_root, &args, &steps, &closing, &|standings| {
      owed_now.tell(&runtime, written.as_ref(), standings, &stop_writing);
    })
  });

  awaited(close, (running, stopped_roots), item, stop(), move || owed.left()).await
}

// Each repository's standing the item does not carry yet, or carries as `testing`: kept before its write and let
// go once a write that leaves it off `testing` lands, so a stop writes what it cut short and takes back nothing
// already landed.
#[derive(Clone, Default)]
struct Owed(Arc<Mutex<BTreeMap<String, Standing>>>);

impl Owed {
  fn held(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Standing>> {
    self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
  }

  fn tell(
    &self,
    runtime: &tokio::runtime::Handle,
    item: Option<&(JobClient, i64, bool)>,
    standings: &[Stands],
    stop: &dyn Fn() -> Stop,
  ) {
    self.held().extend(standings.iter().cloned());

    if told(runtime, item, standings, stop) {
      let mut held = self.held();

      for (repository, standing) in standings {
        if *standing != Standing::Testing && held.get(repository) == Some(standing) {
          held.remove(repository);
        }
      }
    }
  }

  // What a stopped close still writes: a repository `testing` given up, any other as it stands.
  fn left(&self) -> Vec<Stands> {
    std::mem::take(&mut *self.held())
      .into_iter()
      .map(|(repository, standing)| match standing {
        Standing::Testing => (repository, Standing::GivenUp),
        standing => (repository, standing),
      })
      .collect()
  }
}

// A close run to its end, or to the run's stop: told to stop, the run has no wait left in it: the step it runs is
// ended with everything under it, the checkouts are taken off the commits of the closes ahead, what `left` names
// is written once, each repository still `testing` off, and the close's own thread ends with the process rather
// than going on to write after it.
async fn awaited(
  close: tokio::task::JoinHandle<Result<Vec<String>, String>>,
  (running, roots): (Running, Vec<PathBuf>),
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
      let ended = tokio::task::spawn_blocking(move || {
        let ended = running.take_down(&job_close::Clocks::default());
        let _moving = running.moving();

        for root in &roots {
          if let Err(why) = job_close::restore(root) {
            eprintln!("job-close: {why}");
          }
        }

        ended
      })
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
