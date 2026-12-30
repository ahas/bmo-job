//! The close lines a close stands in while it checks (docs/cli.md, 「`bmo-job job close`」): bmo-testbed's
//! `close-queue` verb, started for every checkout with commits to push and spoken with a JSON object to a line
//! (bmo-testbed's `docs/boundary.md`, 「`close-queue`」). The verb leaves the lines once its standard input ends.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;

/// The variable a close's check is handed, so its seats stand next after the front
/// (bmo-testbed's `docs/testbed.md`, 「Next after the front」).
pub const NEXT_VARIABLE: &str = "BMO_TESTBED_NEXT";

/// The variable `close-queue` reads whose work a close in its lines is.
const SCOPE_VARIABLE: &str = "BMO_TESTBED_SCOPE";

/// How long the verb is given to end once its standard input is closed, before it is killed.
const LET_GO_WITHIN: Duration = Duration::from_secs(10);

/// The code bmo-testbed ends with where the harness it waited for went away.
const HARNESS_GONE: i32 = 75;

/// What a close stands on in one checkout: the commit of a close ahead, or the remote's main where `commit` is
/// none.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Onto {
  pub checkout: PathBuf,
  pub commit: Option<String>,
  /// The checkout of the close that commit is in.
  pub from: Option<PathBuf>,
  /// The repositories the closes ahead hold.
  pub also_holds: Vec<String>,
  /// How many of the closes that passed this one have left, so main is read again when one more has.
  #[serde(default)]
  pub passed: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Told {
  Onto(Onto),
  Clear(bool),
  Held(bool),
}

// A line of the verb's standard output, or of its standard error.
enum Heard {
  Wrote(String),
  Said(String),
}

/// A close's place in its lines: what the verb has told so far, and the words the close answers with.
pub struct CloseQueue {
  child: Child,
  input: Option<ChildStdin>,
  hearing: Receiver<Heard>,
  ontos: BTreeMap<PathBuf, Onto>,
  held: bool,
  clear: bool,
  last: String,
}

impl CloseQueue {
  /// Stands the checkouts at `roots` in their lines, the verb run in `from`, as the work of `item` where one is
  /// named.
  pub fn start(testbed: &Path, from: &Path, roots: &[PathBuf], item: Option<i64>) -> Result<Self, String> {
    let mut command = Command::new(testbed);

    command.arg("close-queue").current_dir(from);
    for root in roots {
      command.arg("--checkout").arg(root);
    }
    if let Some(item) = item {
      command.env(SCOPE_VARIABLE, format!("item {item}"));
    }

    let mut child = command
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .map_err(|why| format!("the close line could not be asked for: {why}"))?;
    let (heard, hearing) = mpsc::channel();

    if let Some(stdout) = child.stdout.take() {
      let heard = heard.clone();

      std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
          let _ = heard.send(Heard::Wrote(line));
        }
      });
    }
    if let Some(stderr) = child.stderr.take() {
      std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
          let _ = heard.send(Heard::Said(line));
        }
      });
    }

    Ok(Self {
      input: child.stdin.take(),
      child,
      hearing,
      ontos: BTreeMap::new(),
      held: false,
      clear: false,
      last: String::new(),
    })
  }

  /// Waits, on no clock, for the next thing the verb says and takes it in, handing `say` each line it says of
  /// where it stands. Refused with what it said once it has ended.
  pub fn hear(&mut self, say: &dyn Fn(&str)) -> Result<(), String> {
    match self.hearing.recv() {
      Ok(heard) => self.take(heard, say),
      Err(_) => Err(self.gone()),
    }
  }

  /// Takes in everything the verb has said by now.
  pub fn catch_up(&mut self, say: &dyn Fn(&str)) -> Result<(), String> {
    loop {
      match self.hearing.try_recv() {
        Ok(heard) => self.take(heard, say)?,
        Err(TryRecvError::Empty) => return Ok(()),
        Err(TryRecvError::Disconnected) => return Err(self.gone()),
      }
    }
  }

  /// What the close was last told to stand on in the checkout at `root`.
  pub fn onto(&self, root: &Path) -> Option<&Onto> {
    self.ontos.get(root)
  }

  /// Whether every line is held for the check last said to have passed.
  pub fn held(&self) -> bool {
    self.held
  }

  /// Whether the verb has answered the last `aside`.
  pub fn clear(&self) -> bool {
    self.clear
  }

  /// The checkout at `root` stands on `commit`, its check still to pass.
  pub fn stands(&mut self, root: &Path, commit: &str) {
    self.held = false;
    self.tell(&json!({ "stands": { "checkout": root, "commit": commit } }));
  }

  /// The check passed. A `held` said before these words answers an earlier check and is dropped.
  pub fn checked(&mut self, say: &dyn Fn(&str)) -> Result<(), String> {
    self.catch_up(say)?;
    self.held = false;
    self.tell(&json!({ "checked": true }));
    Ok(())
  }

  /// The close steps aside in its lines, to be told what it stands on anew once the verb answers.
  pub fn aside(&mut self) {
    self.held = false;
    self.clear = false;
    self.tell(&json!({ "aside": true }));
  }

  /// The close has ended as `ended` says, which the verb records before it ends.
  pub fn ended(&mut self, ended: &impl serde::Serialize) {
    self.tell(&json!({ "ended": ended }));
  }

  // A verb already gone reads nothing, which its ended outputs tell.
  fn tell(&mut self, words: &serde_json::Value) {
    if let Some(input) = self.input.as_mut() {
      let _ = writeln!(input, "{words}").and_then(|()| input.flush());
    }
  }

  fn take(&mut self, heard: Heard, say: &dyn Fn(&str)) -> Result<(), String> {
    match heard {
      Heard::Said(line) => {
        say(&line);
        self.last = line;
      }
      Heard::Wrote(line) => match serde_json::from_str(&line) {
        Ok(Told::Onto(onto)) => {
          self.ontos.insert(onto.checkout.clone(), onto);
        }
        // What was told before the verb read `aside` is of what the close has stepped aside from.
        Ok(Told::Clear(clear)) => {
          self.ontos.clear();
          self.clear = clear;
        }
        Ok(Told::Held(held)) => self.held = held,
        Err(why) => return Err(format!("the close line's words do not read ({why}): {line}")),
      },
    }

    Ok(())
  }

  fn gone(&mut self) -> String {
    drop(self.input.take());

    let last = &self.last;

    match self.child.wait().ok().and_then(|status| status.code()) {
      Some(HARNESS_GONE) => {
        format!("the harness this close runs in is gone before its close line came: {last}")
      }
      Some(code) => format!("the close line could not be held, the testbed ending with {code}: {last}"),
      None => format!("the close line could not be held, the testbed ended by a signal: {last}"),
    }
  }
}

impl Drop for CloseQueue {
  fn drop(&mut self) {
    drop(self.input.take());

    let until = Instant::now() + LET_GO_WITHIN;

    // Both outputs ending is the verb ending.
    loop {
      match self.hearing.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(_) => {}
        Err(RecvTimeoutError::Disconnected) => break,
        Err(RecvTimeoutError::Timeout) => {
          let _ = self.child.kill();
          break;
        }
      }
    }

    let _ = self.child.wait();
  }
}
