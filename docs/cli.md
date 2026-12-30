# The command line

The binary `bmo-job` carries these commands.

| Command | Does |
|---|---|
| `bmo-job nouns` | Every noun this unit carries (`job`, `job ask`, `queue` and `lease`), one a line, `job ask` marked `home` after a tab, which `bmo` reads to find the commands it hands this unit |
| `bmo-job serve` | Serves the API by the settings file (docs/settings.md), judging as the platform mode the data root's `env/platform-mode` names (docs/api.md, "Access"), until it is told to stop by an interrupt or a termination signal; every open event stream ends then, so the stop is not held. Once it listens it prints one line, `bmo-job: listening on <address>:<port>`, naming the port it took |
| `bmo-job mcp --service <url>` | Serves the harness plugin's MCP server on standard input and output, reaching the service at the address (docs/api.md, "The harness plugin") |
| `bmo-job job close` | Checks what the job changed, merges its commits onto the remote's main and leaves the item waiting for its repository's batch deployment (「`bmo-job job close`」) |
| `bmo-job job ask` | Puts a question to the job's supervisor in the middle of a job, which settles it or puts it to the owner, and waits for it to be settled (「`bmo-job job ask`」) |
| `bmo-job job reassign` | Moves an item's work to another agent, model or role on the owner's word: stops its job, changes its labels and leaves it open for its next launch (「`bmo-job job reassign`」) |
| `bmo-job job stop-here` | Leaves a run's account on the item it stops short on, for the run that picks the work up (「`bmo-job job stop-here`」) |
| `bmo-job job account` | Leaves the account of an item's finished work on it from a shell outside a job (「The item's verbs」) |
| `bmo-job job deploy-order` | Adds to an item that one repository is deployed before another (「The item's verbs」) |
| `bmo-job job add` | Raises a new row out of a run's own work (「The item's verbs」) |
| `bmo-job job set` | Sets labels on one item or many; and, from a person's shell, changes one item's state, place, words or notices (「The item's verbs」, 「Operating the queue」) |
| `bmo-job job note` | From a person's shell: takes a note of an item back (「Operating the queue」) |
| `bmo-job queue` | Reads the queues and their holds; from a person's shell, pauses or opens a queue and adds or releases one hold (「Operating the queue」) |
| `bmo-job lease` | Reads the leases standing; from a person's shell, breaks one (「Operating the queue」) |
| `bmo-job openapi` | Prints the OpenAPI document, the one committed as `docs/openapi.json` |
| `bmo-job settle-settings` | Settles settings an earlier release left, `--settings` (`env/bmo-job.toml` under the data root): takes the caller keys this release no longer reads out, and adds `[accounts]` where they name no account service, the address `WEB_ADDRESS` holds in `--service` (`env/web.env`) and the token file `--token-file` (`env/web.token`). The result is read as settings, the account service's token read, before it replaces the file, and the file as it stood is kept as `<file>.before-settle`; settings that read as they stand are left so. Each change is said in one line; settings that would not read refuse, exit 1, and stand as they were (docs/deploy.md, 「Settings from an earlier release」) |

A command a stop ends, `serve`, `job close` and `job ask`, hears the stop from the moment it starts: a signal that
comes while it is still starting is taken as its stop, never left to end the process by the signal's own default.

## `bmo-job job close`

`bmo job close --then '<why this goes live, in English>' [--item <item>] [--skip-suite '<why, in English>'] [--checkout <path>]…`
runs this, through the unit command the deployment links into `~/.local/bin` (docs/deploy.md, "The unit command").

| Option | What it does |
|---|---|
| `--then <why>` | Why this goes live, in English; required. A reason holding Hangul is refused |
| `--skip-suite <why>` | Read as a reason, English like `--then`, and nothing more: the close runs no suite, so it changes nothing, and the close says so in one line |
| `--item <item>` | The item the job works on; the close writes where it stands onto that item (below). `--todo` is its earlier name and is taken for it |
| `--checkout <path>` | A checkout the close closes, read from the directory it runs in, given once for each; with none, the close closes the checkout it runs in (「Several checkouts in one close」) |

A close ends at the merge. It checks what the job changed, puts the job's commits on the remote's main, marks
the item waiting for its repository's batch deployment and ends; it runs no suite, waits for no deployment and
confirms nothing live. The suite, the deployment and the live check are the batch deployment's, which puts every
commit waiting on main live at once, its gate running the suite once for all of them (docs/deploy.md, "What gates
a deployment").

```mermaid
flowchart TD
  A[Reasons read] --> B[Remote fetched]
  B --> C{Commits not on main?}
  C -- yes --> D[Commit messages read]
  C -- no --> E[Range from the record]
  E --> F[Commit messages read]
  F --> G[Check since the base]
  D --> L[Stood in the close line]
  L --> R[HEAD rebased onto the close ahead, else onto main]
  R --> K1[Check since what it stands on]
  K1 -- what it stands on changed --> R
  K1 -- failed over a close ahead --> S[Steps aside, keeping its place]
  S -- it may be theirs --> R
  S -- its own --> Q
  K1 -- failed --> Q[Refused, nothing pushed]
  K1 -- passed --> H[Line held]
  H -- main pushed from outside --> R
  H -- main where it was checked --> P[HEAD pushed]
  G -- failed --> Q
  G -- passed --> I
  P --> I[Close line let go, item waits for the batch]
  I --> K[Consumers' locks brought up]
```

- **The main it lands on.** The remote is the one the checkout's branch follows, else `origin`; its main is the
  remote's `main`, else its `master` where the remote holds no `main`. The close fetches that remote first, and
  a remote that cannot be read refuses the close with what git said.
- **The job's own commits.** Where `HEAD` holds commits the remote's main does not, those are the job's own: the
  close has commits to push, and the base is what the close last stood them on, the remote's main or the commit of
  a close ahead.
- **The close line.** A close with commits to push stands in its repository's close line, bmo-testbed's
  (bmo-testbed's `docs/testbed.md`, 「The close line」), from before its first rebase until its push, through
  bmo-testbed's `close-queue` verb (bmo-testbed's `docs/boundary.md`, 「`close-queue`」), whose words it passes on as
  its standard output. The verb is told the item the close writes on, so the closes that wait for it can name it.
  The verb tells it what to stand on: the commit of a close ahead, or the remote's main where it stands on none. The
  close rebases its own commits onto that, says what it stands on and checks there, so closes of
  one repository check at once, and a close ahead that lands leaves the check behind it as it was. The line is
  held by that verb's process alone, so a close that ends in any way lets it go. A close with nothing to push takes
  no line.
- **A check is good only over what the close lands on.** Once what it is told to stand on is neither the commit it
  checks over nor a main at that commit, the running check is ended and the close rebases and checks again. Main is
  read again too once one more close that passed this one has left. Only
  the job's own commits move with it: a commit of a close ahead that gave up is left behind. A commit ahead this
  checkout lacks is fetched from that close's checkout.
- **The push.** A passed check is said to the verb, which answers once the close holds every line it stands in:
  it may pass closes ahead that are not ready, and one passed as often as the line allows, twice, is passed no more
  (bmo-testbed's `docs/testbed.md`, 「The close line」). The close reads each main again, and pushes where it stands as checked; where a push that
  stood in no line moved it, the close keeps its place, rebases and checks again.
- **A failure over a close ahead.** A check that fails, or a rebase that conflicts, over a commit not yet on main
  may be that commit's doing. The close steps aside in its line and waits for the verb's answer. Where what it
  stood on has landed and those closes held no repository but the close's own, the failure is its own and refuses
  it. Otherwise it keeps its place, checks on main alone, and what that check says decides. A failure over main
  refuses at once.
- **A checkout holds no other close's commit once its close ends.** Before it stands its commits on a commit ahead,
  the close writes where they stood into the worktree's git directory. A close refused or told to stop puts the
  checkout back on its own `HEAD`, a commit made since carried onto it, and a close that was killed is put back by
  the next one before it reads anything.
- **The rebase.** A checkout holding uncommitted changes to tracked files is not rebased: the close is refused
  naming them, to be committed or put aside before closing again. A rebase that stops on a conflict is aborted,
  which leaves the checkout as it stood before that rebase, and, where it was over main, the close is refused
  naming the paths in conflict and the command that rebases by hand. A checkout whose `HEAD` is no longer the
  commit the close left is refused too. Each rebase is said in one line, with the commit `HEAD` moved from and the
  one it stands on now.
- **Where the time went.** A close that lands a checked change says one `times:` line: how many checks ran and how
  long they took together, voided and failed ones among them, how long it waited for the close lines, how long it
  held them and how long its pushes took.
- **The close is recorded.** A close that stood in a close line tells the verb as it ends, landed or refused, what
  `bmo-testbed closes` lists (bmo-testbed's `docs/boundary.md`, 「`close-queue`」): each repository with the commit
  it stood on and the one that landed, each run of its check with what it stood over, how it ended and the time and
  wait the check answered, and how long it waited in line. A close told to stop says nothing, which the verb records
  as stopped.
- **The consumers' locks follow the push.** A close that pushed commits, its close line let go and its standing
  written, runs `bmo-testbed dependents --locks` with `--checkout <checkout>@<commit>`, the commit its main stood
  at before the push (bmo-testbed's `docs/boundary.md`, 「The verbs」). It is watched as the check is, and the
  `locks:` lines it says join the close's account. The change is on main by then, so a call that does not pass
  never fails the close: one line says why, and the close ends as it would have.
- **The wait for the line has no clock.** It ends once the verb tells what the close waits for, once the harness
  the close runs in is gone, which the testbed answers with exit 75 and the close is refused with what it said, or
  once the close is told to stop.
- **A commit already on main.** Where the remote's main already holds `HEAD`, nothing is pushed, and the range is
  read from the deployment record (docs/deploy.md, "A job closes"): the job's commits are those past the commit
  the record names as live. Where the record's commit is not in the repository or is no ancestor of `HEAD`, the
  range is taken from the job's own base commit instead, and the close says in one line which range it used. A
  commit the record already names as live runs nothing and ends clean.
- **What is refused before the check.** A commit of the range whose message holds Hangul, and a commit of the
  range whose message carries a `Co-Authored-By:` line, whoever it names, or a line opening with `Generated with`,
  each such commit named with the command that rewords it; nothing is checked, pushed or written on the item. No
  commit a close pushes names a co-author or the tool that wrote it.
- **A failure names its logs where a reader can open them.** Where a check ends with lines naming a log of its
  own, the close's refusal names each of them as an absolute path on this machine: a `~` stands for the home, a
  path given from the data root's `testbed/` folder is read there, and any other relative path from the directory
  the run was started in. Where the file stands, the path named is its own.
- **The check.** `bmo-testbed check --json --checkout <checkout>@<base>` runs in the checkout: the check a change owes
  over what changed since the base, narrowed over the checkout's last passed check (bmo-testbed's
  `docs/checks.md`, 「The change check over several checkouts」). It is handed `BMO_TESTBED_NEXT`, so its seats
  stand next after the front (bmo-testbed's `docs/testbed.md`, 「Next after the front」). A check that does not
  pass refuses the close with exit 1, naming the repository and steps the testbed named as failed, else its last
  line, the `--json` answer not counted, and nothing is pushed.
- **The merge.** The checked commit is pushed onto the remote's main, and the close line is let go once the push
  has ended. A push the remote refuses, its main moved by a push that stood in no close line on this machine,
  refuses the close with what git said and the way to close again; nothing is written as waiting.
- **What the close may merge is what its item's review permitted.** Where the item's record of its closes stands
  `open` at a commit for the repository, that commit is what the examination passed, and the close is refused
  before it fetches, rebases, checks or pushes anything where the checkout needs a push and stands at
  another commit: the refusal names the permitted commit and the head, and says that what was written after the
  examination is not examined yet. A repository the record holds nothing for is refused the same way. A clean
  rebase onto a main that moved on while the close waited changes nothing of this: the comparison is of what needs
  pushing, made once the remote's main is read, and the record's entry moves to the commit that actually landed. A close
  that names no `--item` leaves no record of what it merged and is refused; only a hand close (below) may be made
  that way.
- **Whose hand closes decides whether a review binds the close.** A job's own run reaches the service as the
  deployment's shared caller, which its settings leave unmarked, and such a close merges only a permitted commit.
  Outside a job the CLI goes as the caller the settings mark as supervising where the deployment names one — a
  supervisor that leased an item to close it itself, or a person's own hand — and such a close permits itself,
  stands at `waiting-batch` at once and is bound to no review, exactly as a hand close always was. Where a
  supervising caller writes the permission for a job it examines, that is the review's own move, not the close's.
- **Where the close stands is written on the item `--item` names,** as its record of closes: the repository's
  entry stands `testing` from the moment the close starts its check, and `waiting-batch` at its commit once that commit stands on main. Nothing is written where the close ends
  before it begins, and a close that gives up before it merged anything moves the entry back (below). What a reader
  of the queue tells from the record is one fact per repository and no more parsing: a close checking, a commit
  waiting on main for its repository's batch deployment, or nothing standing.
- **Only a repository with a deploy tree waits.** A repository has one where its `testbed.toml` names a
  `[deploy] root`, the tree the testbed's deployment puts its commits live in; the declaration is the whole
  test, and no list of repositories stands beside it. A repository whose declaration names no `[deploy]`, names
  one with no `root`, or that has no `testbed.toml` at all (a base library released and never put live, an
  index of other repositories) is live at the merge: its close leaves no `waiting-batch` entry, so an item whose
  every merged repository is such waits on nothing once its review passes. A `testbed.toml` that stands but does
  not read refuses the close before anything is checked, naming the file, since whether its repository deploys
  cannot be told until it is mended.
- **The repository is the name its testbed declaration gives,** the name its deployment goes by; a checkout
  whose declaration names none goes by the last part of the address of the remote its main is fetched from,
  without `.git`, and else by its directory's name. The item's record is read against that name with or without a
  leading `bmo-`: the two are one repository, so a permission, a waiting commit and a close line written under
  either are this checkout's own.
- **An item whose work spans repositories holds an entry for each.** A close in one repository moves that
  repository's entry alone, so the commit another repository's close left waiting stays on the item. The item's
  work is live once every commit its entries wait at is live. Telling that, taking an entry back once its commit
  is live, and the batch deployment itself are the deployer's.
- **Where the close merges nothing, its entry goes back.** Where the close is refused, its check does not pass,
  its push is refused or it is told to stop, a job's close moves the entry back to `open`, the permission it came
  from, and a hand close takes it back. Where the commit is already what is deployed, or the repository has no
  deploy tree, the entry is taken back.
- **The item is reached as the item's verbs reach it** (「The item's verbs」), and a restart is no answer. While
  the service does not answer, nothing at its address, a connection cut, a 5xx or a request left unanswered for
  ten seconds, the record is written again, after a quarter of a second at first and every five seconds at
  most. The close goes on once they are written, once two minutes have passed with no answer, or once the run
  is told to stop; the last two are said in one line. An item the service refuses, one it does not hold or a
  change it will not take, stops no close: the close says so in one line and goes on.
- **A close with no `--item` writes on no item.**
- **The check is watched.** It is started in the checkout, in a process group of its own, its standard output
  and error read through pipes and written on as they come. It is handed `BMO_TESTBED_HEARD`, naming a file of
  the close's own, which the testbed touches while a command it watches writes but holds its output back; a
  touch counts as output.
- **A check that falls silent ends the close.** A check that writes nothing and touches nothing for the close's
  silence limit is hung. The limit always stands five minutes above bmo-testbed's own bound on a silent unit,
  so the testbed ends a hung unit first and names it, and the close's limit catches what the testbed does not
  watch. Where the checkout's `testbed.toml` declares `[test] silence_seconds`, the close's limit is that many
  seconds and five minutes more; where it declares none, or its declaration does not read, the testbed keeps
  its ten-minute default and the close's limit is fifteen minutes. The close names every process still running under the check, in its process
  group or below it, sends each a TERM, and a KILL to whatever stands ten seconds later. It then reads the
  checkout's `git status` against what it read before the check, and refuses the close with the check's last
  line, what was still running, and whether the checkout stands as it found it or which paths differ:
  `job-close: refused — the static check wrote nothing for 900s and was ended`, the seconds being the limit
  the close kept to. Besides its rebase and the note of it, the close writes nothing in the checkout.
- **A running close says where it stands.** Every minute while the check runs, one line on standard output
  names it, how long it has run, how long ago its output last moved and its last line, so a reader tells a slow
  check, whose output moves, from a wedged one, whose does not. Whatever ends the close, its last line on
  standard output is `job-close: ended, exit <code>`, so a caller reading its log needs no process listing to
  know it has ended.
- **Every wait inside a close has a clock the code names.** Each request writing the item's close record waits
  ten seconds and the writing as a whole two minutes; each local `git` call one minute, the rebase among them, and
  the fetch and the push five minutes each, after which it is ended and read as failed; the check's silence
  fifteen minutes, or five more than the checkout's declared testbed silence, and the pause before the KILL ten
  seconds; the running check is looked at every tenth of a second. The wait for the close line has none
  (above), and neither has the call bringing up the consumers' locks, which waits its turn on consumers' close
  lines: only its silence is bounded, as the check's is.
- **Told to stop, a close ends the check it runs first,** every process under it as for a hung check, takes its
  checkouts off the commits of the closes ahead and lets its close line go, so nothing it started goes on after
  it. A check still being started as the stop comes is ended once it stands, and no check starts after the stop. A
  stop while the consumers' locks are brought up ends that call, and what the close pushed and wrote on the item
  stays.
- **What the close says is the account of its close.** A close that ends at the merge prints, before its last
  line, the commits it put on main, each as its short commit and subject, and the check that passed with the
  base it ran from, then what the update of consumers' locks said. That is what a job's report says of its close: what changed and what was checked, and that
  the commit waits for its repository's batch deployment.
- **How it ends:**

  | What happened | Standard output | Standard error | Exit |
  |---|---|---|---|
  | The check passed and the commit stands on main, its repository having a deploy tree | `merged:` with the commits, `checked:` with the check, `waiting for the batch deployment: <commit> stands on <remote>/<main>`, `times:`, and the `locks:` lines; where the locks' update did not pass, one `job-close:` line saying why | | 0 |
  | The same in a repository with no deploy tree: its `testbed.toml` names no `[deploy] root` or stands absent | `merged:`, `checked:`, `on main: <commit> stands on <remote>/<main>, and this repository deploys nothing`, `times:`, and the locks' lines as above | | 0 |
  | The record already names the commit as live | `this commit is already what is deployed` | | 0 |
  | A reason, a `testbed.toml` that does not read, a commit message, the remote, the rebase, the check, the close line or the push refused it | | `job-close: refused —` and why | 1 |
  | The run was told to stop | | one line saying so | 130 |

### Several checkouts in one close

A job whose work spans repositories closes every checkout it changed in one close, each named by a `--checkout`.
Each checkout is closed by the rules above, its main, its range, its record, its repository's name and its entry
its own, except where this section says otherwise: one check runs for them all, their close lines are held
together, and their pushes follow an order.

```mermaid
flowchart TD
  A[Reasons read] --> B[Every checkout read: remote fetched, messages, push order]
  B -- any refused --> X[Refused, nothing checked]
  B --> W0[Part of the item's change left unclosed, warned]
  W0 --> L[Every close line stood in at once]
  L --> R[Each rebased onto the close ahead, else onto its main]
  R -- a rebase refused --> W[Refused, nothing pushed]
  R --> C[One check over the checkouts that owe one]
  C -- what one stands on changed --> R
  C -- failed --> Y[Refused, nothing pushed]
  C -- passed --> H[Every line held]
  H -- a main pushed from outside --> R
  H --> D[Pushed one by one, base libraries and shared versions first]
  D -- a push refused --> Z[Stops there, the pushed ones stay]
  D --> E[Each repository's entry written after its push]
  Z --> G[Every close line let go]
  E --> G
  G --> K[Consumers' locks brought up for what was pushed]
```

- **Every checkout is read before anything is checked.** Each path names a checkout by its top level as git names
  it; a path that names none, and two paths naming one checkout or two checkouts of one repository, are refused.
  Then each checkout, in the order given, is read as the close of one checkout reads it: a commit its record
  already names as live is left out and said so; its remote is fetched; and no message of its range holds Hangul,
  a `Co-Authored-By:` line or a `Generated with` line.
  The push order is read then too (below). Every refusal of every checkout is said at once, each line opening
  with its repository and naming the command that mends it, and nothing is checked, pushed or written on the item.
- **A checkout already closed is not checked again.** Where a checkout's `HEAD` already stands on its main and the
  item `--item` names holds that repository's entry at `waiting-batch` with that very commit, an earlier close
  checked it and pushed it: it is neither checked nor pushed again, and its entry stays. Any other checkout whose
  `HEAD` stands on main, one the job pushed itself or one closed with no item, is checked over the range its
  record gives, as the close of one checkout checks it. Neither takes a close line, having nothing to push.
- **Each checkout is rebased** in push order, as the close of one checkout rebases it, each rebase said in one
  line opening with its repository. A rebase refused refuses the close naming that repository, and nothing is
  pushed.
- **The close lines are stood in together.** Each checkout with commits to push stands in its repository's close
  line through one `close-queue` of bmo-testbed's, its checkouts each named, from before the first rebase to the
  last push, and the rules of one checkout's line hold for each: the one check covers every checkout over what it
  stands on, a change in any of them ends it, and the lines are held all together or not at all. Where the close
  steps aside, it does so in every line.
- **A close given part of the item's change says what it leaves.** Where the item names a repository whose commit
  waits on its main and none of the `--checkout` paths is of that repository, the close says in one line, before it
  takes any close line, what is left unclosed: each such repository with the commit that waits on it. The warning
  refuses nothing, and the close goes on with the checkouts it was given.
- **One check runs for every checkout that owes one:** bmo-testbed's change check over several checkouts,
  `bmo-testbed check --json --checkout <path>@<base>` once for each, every checkout's own base given as its commit, its
  main as it was last rebased onto where it has commits to push, run in the directory the close runs in
  (bmo-testbed's `docs/checks.md`, 「The change check over several checkouts」). It is watched as the check of one
  checkout is, its minute line naming it `the combined check`, and is handed `BMO_TESTBED_NEXT`. Its silence
  limit is the largest any named checkout's declaration gives, `[test] silence_seconds` or the testbed's ten
  minutes where one declares none, and five minutes more. Where no checkout owes a check, none runs.
- **A check that does not pass pushes nothing.** The close is refused with the lines the check named its failed
  repositories and steps with (`check FAILED: <repository>: <steps>`), else its last line. A check ended for
  falling silent says, for each checkout, whether it stands as the close found it. A refusal of any kind once the
  first check has started moves every entry the close wrote `testing` back to the permission it came from, the
  whole set named in the order of the pushes.
- **The pushes follow the base libraries and the shared versions.** A checkout whose repository another checkout's
  `testbed.toml` lists in `[check] base_libraries` or names as `[check.shared_versions] repository` is pushed
  before that checkout; the rest go in the order given. Declarations naming one another in a ring are refused
  before anything is checked.
- **Each repository's entry is written once its push lands:** `waiting-batch` with its commit, or taken off where
  its repository has no deploy tree, so in a close of a repository that deploys and one that does not only the
  first waits. Every such writing names the whole set, each repository at where it then stands and all in the
  order of the pushes: the record takes its order from the last call that named the repositories it wrote,
  so a landing naming only itself would leave the repositories already pushed behind it out of their place (the
  service's `docs/api.md`, 「Where its closes stand」). While the check runs, each checked repository's entry is
  `testing`, written at once in that same order.
- **A push the remote refuses stops the close there.** Every repository pushed before it stays on its main with
  its entry at `waiting-batch`; the refused one's entry, and those of the repositories after it, go back to the
  permission they came from, the whole set named again in the order of the pushes; the close is refused
  naming the repository, what git said and that the close is run again with the same checkouts. The consumers'
  locks of those pushed before it are brought up first, and the refusal ends with what that call said. Run again,
  every checkout the first run pushed is already closed (above), so only the rest are rebased, checked and pushed.
- **Every close line is let go once the close ends,** however it ends: after its last push, at a refusal, or told
  to stop.
- **One call brings up the consumers' locks** for every checkout the close pushed, each with the commit its main
  stood at, after every close line is let go. A checkout the close pushed nothing of is not named.
- **Told to stop,** the close ends its check as above, lets go of its close lines, moves every entry it wrote
  `testing` back as the close of one checkout does, and writes once every other entry whose writing the stop cut
  short.
- **What it says** is the account of each checkout, every line opening with its repository and `: `: `merged:`
  with its commits, `checked:` with the check and its base, and what it waits on, the lines the close of one
  checkout ends with, or, for a checkout already closed, `already waits on <remote>/<main>` with its commit. The
  `locks:` lines follow, each naming the consumer it is of. Its
  last line is `job-close: ended, exit <code>`, and the codes are those above.

## `bmo-job job ask`

`bmo job ask` runs this. It is what a job's own run waits on: nothing ends the wait but what is listed here. The
only clocks are the service's: the supervisor's question wait, after which the supervisor is told once and has one
more, and past that the job's recommendation settles it; and the owner's, after which its recommendation settles it
(docs/api.md, 「The due time」). The owner is the person the work is for: the account the item and its question
belong to.

A job asks its supervisor, never the owner directly. The question is opened in the item's room as the
supervisor's (docs/api.md, 「The addressee」) and handed to that room's supervisor at once, which judges what it
is: it does or finds what is asked and settles the question with the result, talks it over with the job, or puts
it to the owner in its own words, with two choices or more and its recommendation, and from then on it is the
owner's question as any other. Only the supervisor's move puts a job's question before the owner, in its own words
and their language; neither the service nor the verb ever puts it there as the job wrote it.

| Form | What it does |
|---|---|
| `--item <item> --question <words> --why <words> --option <words> --option <words> --recommend <n>` | Opens the question for the supervisor of the item's room (below), hands it to that supervisor and waits |
| `--talk <question> --say <words>` | Puts the job's answer to the supervisor's or the owner's talk in the same room, then waits on the same question |
| `--talk <question> --say <words> --option <words> --option <words> --recommend <n> [--question <words>] [--why <words>]` | The same, with the question put again in other words |
| `--talk <question> --say <words> --ack` | Writes words that ask nothing on the question, an acknowledgement such as that the job waits, hands them to nobody and waits on the same question |
| `--show <question>` | Reads one question by its number and waits on nothing |
| `--item <item> --show` | Reads every question asked about the item and waits on nothing |

`--todo` is the earlier name of `--item` and is taken for it.

- **How it ends:**

  | What happened | Standard output | Standard error | Exit |
  |---|---|---|---|
  | The supervisor settled it | Its answer, as it wrote it | | 0 |
  | A person settled it, once it was put to them | One line: the option's words, or their own | | 0 |
  | The owner's due time passed and the question was settled on its recommendation | One line: the recommendation's answer | `ask: question #<n> was settled on its recommendation, the owner's time having run out` | 0 |
  | Somebody settled the same question before this run | The same answer | `ask: question #<n> was settled before; its answer stands` | 0 |
  | The supervisor or the owner talked instead of settling; the question stays open | Their words, each under the voice that said it, and the call that answers them | | 3 |
  | The question could not be put, the receiver refusing it; it is closed `unsent` | Nothing | Why | 1 |
  | The question was withdrawn, or the run was told to stop, which withdraws a question already opened | Nothing | Why | 1 |
  | The words were refused; no question opened | Nothing | Why, and the usage | 1 |

- **A question asks for a decision the job cannot make itself,** said in words read at a glance: two options or
  more, each genuinely open to doubt, with the one the job would take and why the job cannot settle it itself. It
  is never a talk, an order or a request with one answer, and never whether to do a thing at all — what the item's
  goal settles, the job does rather than asks. What only the supervisor's reach grants, such as a command on a
  node the job's account does not reach, is handed over as a request naming the command to run and what to report,
  asked as the choice between having it done and the work's way without it. An ask offering fewer than two
  options is refused and no question opened; so is one whose options are yes and no or their kin (`Run it` and
  `Do not run it`, `Do it` and `Don't`, `Proceed` and `Stop`), and one opened as a question of whether the job may
  do the thing (`Should I…?`, `May I…?`, `Is it ok…?`, `…whether to…`) with no other way named in it.
- **The recommendation carries the work forward.** The option `--recommend` names is the one that gets the work
  done: never one that does nothing — since a question the owner leaves past its due time settles on its
  recommendation, recommending a skip, a wait or a drop silently ends approved work. Such an option may stand
  unrecommended among the choices; put as the recommendation it is refused, and the ask is to be worded again
  with the way forward recommended.
- **It is written for someone who knows nothing of the work,** since the supervisor may put it before the owner:
  what the work is, what each option does and how the options differ, and what follows under each, with no step
  number, internal name or term left unexplained. An option says what it does in words of its own, so the owner
  can take it without reading anything else.
- **What is refused.** Its words are refused, and no question opened, where any of them carries a fenced block of
  code or a token of more than 80 characters with no space — a script, an encoded payload, a hash or a long
  address — or where the question runs past 500 characters or 5 lines, an option past 160 characters, or the
  reason past 240. An option is refused where it is a bare label or a step number, said in fewer than two words
  of two letters or more: `1`, `B`, `Option 2` and `Step 12` say nothing to someone who has not read the rest. A
  long reading goes into the archive and its address into the question. The job's answer to a talk is refused
  on code the same way, its length its own.
- **An answer comes back as it was given,** read by the voice the service heard it in (docs/api.md, "Questions
  and replies"). The supervisor's is printed as it wrote it, a result of several lines among it; a person's is one
  line, the option they took or their own words. A recommendation settles the question where the owner's due time
  passes with no answer from them, and comes back as theirs would, one line, with a line on the standard error saying
  it was the recommendation.
- **Putting the question.** The verb finds the room the question goes to, opens the question there for the
  supervisor with `toldByAsker` (docs/api.md, "Questions and replies"), and hands it to the room's supervisor
  through the receiver's `POST /instructions`, an order under the sort `job` of the kind
  `question-for-supervisor`. An answer other than a queued instruction is a failed send. A question that is
  settled, put to the owner or stopped has its instruction withdrawn where it has not reached the supervisor yet.
- **The question's room is the item's.** It is the room the item's `told-in` label names, agency's own, set by
  whoever filed an item to be told somewhere other than its scope's room; else the item's `roomId`, the room
  bound to its scope (docs/api.md, "Scopes"); else its `scope` where that reads as a room's number, an integer
  other than zero. An item naming none takes that of the item it was raised from, read the same way, following
  `raisedBy` up from item to item, at most 16 items, never past an item met twice nor one the service refuses
  to read; else the private room of the person who asked for the item. The room is the question's `scope`, so
  every notice of it, a wake, a talk and a withdrawal, goes to that same room.
- **Who asked for an item** is the account its work is for: its `account` (docs/api.md, "Access"), else the
  account its `account` label names, agency's own, the account whose supervisor filed it; on the item asked about
  and else on the nearest item up the same chain naming one. That account's room is the receiver's
  `GET /accounts/{account}/private-room`. `requesterName` is a caller's free string and names no account. Where the
  asker keeps no private room (`private-room-missing`), or the chain names no asker, the ask fails saying so and
  opens nothing; it never falls back to another room.
- **Its voice is the orderer of that room.** Every order the verb hands — the question, a wake and a talk — names
  the `ordered-by` label of the item whose room the question stands in (agency's own label, the supervisor that
  filed it; bmo-agency's `docs/api.md`, 「assignments and jobs」) as the instruction's `agentName`, the item's own
  label where no item up the chain names a room. The receiver takes the order to the supervisor named, in the
  question's room or another one it reaches, and reads a name no supervisor is registered under as the default
  supervisor's. An order naming none — for an item raised on the console, raised before its filer was labelled, or
  raised out of an item whose orderer is no longer on the list — is told by the room's own voice.
- **What a turn carries.** An order is one line: the question's number, the item's number, the job that asks and, for
  the supervisor, what is left of its question wait, or that it is past due; for a question the supervisor put to the
  owner, that it awaits the owner. A wake adds the count of the wake, and a job's answer in a talk adds that it
  replied, and that it put the question again with other choices where it did. What the question says, its choices,
  the recommendation and why, is read with the tools (docs/api.md, 「The tools」), and the job's words in a talk are
  read as the replies; how the supervisor handles the question stands in its own instructions, never in the line.
- **While the supervisor holds it,** the question's due time is the service's question wait from the moment the
  supervisor was given it, and no word the supervisor says stops it; the supervisor's notice is read through the
  receiver's `GET /instructions/{id}` as the verb waits. The receiver keeps a notice with no expiry and holds it
  while the supervisor's session cannot be reached. Where the wait passes with the question still the
  supervisor's, the supervisor is told it fell due and keeps it for one more wait; where that passes too, the job's
  recommendation settles it and the verb prints the answer as below.
- **A supervisor that did not take the question up is woken again,** never passed over. It did not take it up in
  two cases, both events the receiver states:
  - the notice was let go untaken — its round stopped, its session reset, no turn able to take it — which the
    receiver answers as gone;
  - the notice reads `delivered`, which the receiver writes only once the round that carried it ended after its
    turn ended, and since the notice the supervisor said no word on the question: it did not settle it, talk on
    it or put it to the owner.

  The verb then rests, and where the supervisor still has not taken it up it hands the question to the room's
  supervisor anew as `question-for-supervisor`, with the count of the wake at the line's end, and watches that notice as the first.
  The first rest is a minute, or the milliseconds the run's `BMO_JOB_ASK_WAKE_MS` names, and each rest after it is
  twice the one before. While the notice is watched, one read of the question is held open for no longer than
  fifteen seconds or that first rest, whichever is shorter. Past the sixth wake it wakes nobody: it says so on the
  standard error once and waits on the question as it stands. A question the supervisor has put to the owner wakes
  the supervisor no more.
- **A supervisor's word is taking it up.** A word that settles nothing — a talk, or a word that it settles later,
  as while a deployment it called runs — keeps the question with the supervisor until its question wait passes twice,
  and nothing wakes it again until the job talks again. The job's acknowledgement (`--ack`) is written on the question and handed to nobody: it
  asks nothing, so it wakes nobody and leaves the watch where it stood. It changes no words of the question, so it
  takes no `--option`, `--question` or `--why`.
- **The notice is kept on the question,** as its `toldAs`: the notice's number, the last reply before it and how
  many times the supervisor was woken again. An ask that stands on a question asked before reads the notice kept
  there, so a rerun job watches it, and counts its wakes, as the first run did. The job's answer to a talk on a
  question the supervisor holds is a notice of its own, `question-talk`, kept the same way, and the rules above
  hold for the turn it wakes.
- **Once it is the owner's,** put to them by the supervisor, the verb says so on the standard error once and
  waits on their answer: the due time the service counts from that moment, the
  question wait or a shorter one the supervisor's move named, settles the question on its recommendation where
  nobody has answered by then
  (docs/api.md, 「The due time」 and 「When the due time passes」). The job's talk on it goes to the room's
  supervisor as `question-talk`, which puts it before them; an acknowledgement goes nowhere.
- **Taken back by the supervisor** while the owner has not settled it (docs/api.md, 「The addressee」), it is the
  supervisor's again, for a new question wait: the verb says so on the standard error once and waits on it with
  no notice to watch, since the supervisor took it itself.
- **A restart is no answer.** Every call the verb makes, reading the item's questions and the answer one was
  settled with, reading the item and the items it was raised from, reading the asker's private room, opening the
  question, handing the order or the talk over, reading the order, keeping the job's
  words and where it heard through, closing the question, and every read while it waits, is made again while the
  service or the receiver does not answer: nothing at its address, a connection cut, or a 5xx. It is made again
  after a quarter of a second at first and every five seconds at most. The run told to stop ends it as above.
  Only an answer ends a call: while the question is put, a refusal closes it `unsent`; while it is waited on, only
  a question the service no longer holds ends the wait, with 1.
- **One question, one row, told once.** Before anything is opened, the item's questions are read, and the last
  one of the same asker, words and options that is not `withdrawn` or `unsent` is the question this ask
  stands as. One `open` or `paused` is waited on as it stands, told to nobody again, and the standard error
  says so with its number. One `answered` comes back with the answer it was settled with, its number on the
  standard error, and nothing is opened or told. Only where every such question stands `withdrawn` or
  `unsent`, or none was asked, is a new question opened and handed to the supervisor.
- **At least once.** A call cut after its peer took it is made again, so an order or the job's words in a talk
  can reach the room twice. A question is opened once: where opening it was cut, the item's open questions
  are read before it is opened again, and one of the same asker, words and options is taken as the one opened.
- **Reading a question.** `--show` prints each question as JSON, one a line: the question as the service keeps
  it (docs/api.md, "Questions and replies") with `answer`, the answer it was settled with, or null. It reads
  the service once, opens nothing and tells nobody; a question or an item the service does not hold ends it 1
  with why on the standard error.
- **Pages hosted elsewhere are refused:** an address of a claude.ai artifact, a published Claude page, a gist or a
  paste in the question, an option, the reason or the words of a talk.
- **Where it reaches the receiver:** `BMO_RECEIVER_URL` with `BMO_RECEIVER_TOKEN` or `BMO_RECEIVER_TOKEN_FILE` in
  the run's environment, else `RECEIVER_ADDRESS` and `RECEIVER_TOKEN` in `env/receiver.env` under the data root. It
  is asked under the job service's key, `env/identity/job.token`, and once more under that token where it refuses the
  key 401 or 403. The hosted tools call the other units the same way, under agency's key.

## `bmo-job job reassign`

`bmo job reassign <item> [--agent <name>] [--model <model>] [--role <role>] [--reason <why>]` runs this. It is the
supervisor's explicit move, made on the owner's word, as the tool `bmo/job_reassign` is (docs/tools.md, 「The launch
tool」), and does what that entry does, in the same order and with the same refusals: a job is stopped only on the
owner's word, and nothing else in this unit stops one.

- **What it names.** The item by its number, with or without a leading `#`, and at least one of `--agent`,
  `--model` and `--role`, the labels the work moves to; a `--model` with no `--agent` takes the item's `agent`
  label off. `--reason` is the stopped job's report and the note's words, `Moved on the owner's word` where it is
  left out.
- **Whose shell it runs in.** A person's alone. A harness's shell, one whose environment names `CLAUDE_PID`, and
  a job's run, one naming `BMO_RUN_NAME`, are refused before anything is asked, since such a shell sets any
  variable it likes, an agent's name among them: a supervisor moves work with its hosted `bmo/job_reassign`, where
  the agent is the session record's holder.
- **Who it acts for.** The agent is the run's `BMO_RUN_AGENT` (「The item's verbs」); a shell with none is refused before anything is
  asked. The agency stops the job for that agent.
- **Where it reaches.** The job service as the item's verbs reach it (below); the agency at `BMO_AGENCY_URL`, or the
  control port and token in `env/agency.env` under the data root, `BMO_DATA_DIR`. The agency is asked under the job
  service's key, `env/identity/job.token`, and once more under that token where it refuses the key 401 or 403.
- **How it ends:**

  | What happened | Standard output | Standard error | Exit |
  |---|---|---|---|
  | The work moved | One line a step: the job stopped, the labels as they now stand, and where the item waits | | 0 |
  | It was refused: a harness's shell or a job's run, no target, a finished item, a job the agency would not stop, a lease holding the labels fixed, or a service not reached | | `reassign: refused —`, why, who may act and the next step | 1 |

## `bmo-job job stop-here`

`bmo job stop-here <item> --report <text> [--by <name>]` runs this. A run that stops short on its item leaves its
account there as a `held` report through `POST /items/{itemId}/reports`, for the run that picks the work up: what is
finished and where the next run goes on.

- **It moves no state.** Holding the item is its orderer's.
- **Where it reaches, and who writes it,** as the item's verbs (below): the run's `BMO_RUN_AGENT` where `--by` is left
  out, then `USER`; where none of them names anybody it is refused.
- **It refuses** a report it holds no words of, a page hosted elsewhere in it as a question does, and a service not
  reached, ending 1; the report kept is printed as JSON on one line.

## The item's verbs

`bmo-job job account`, `job add`, `job set` and `job deploy-order` leave a run's words on items and set their labels,
each through the service's own routes. The worker's run already names the job service in `BMO_JOB_URL` and its token in `BMO_JOB_TOKEN` or `BMO_JOB_TOKEN_FILE`; a shell with neither reads the deployment's `settings.toml` beside the binary, or the file `BMO_JOB_SETTINGS` names.

| Form | What it does |
|---|---|
| `job account <item> [--report <text>] [--unfinished <text>]` | Leaves the account of the finished work on the item: `--report` kept as a `final` report and `--unfinished` as a `held` one through `POST /items/{itemId}/reports`, the `held` one with the label `account` at `unfinished`, which tells the unfinished note from a hold's reason and a `job stop-here` account, both `held` reports with no labels. It moves no state: the item is done once whoever ordered the work takes it — its review, or, for an item whose commit waits on main for its repository's batch deployment (an entry of its `closeRecord` at `waiting-batch`, 「`bmo-job job close`」), whoever puts every such commit live. The verb prints one line saying what the item waits on: `deployment` with `commit`, the first waiting entry's in the record's order, and `commits`, each waiting repository with its commit, `review`, or `orderer`. From a job's run, one carrying the job runner's mark `BMO_TASK_LOCKED`, it is refused before anything is written, naming `bmo job done`, the agency's word that a turn's work is done, which the job's review reads |
| `job set <item>… [--label <key>=<value>]… [--unset <key>]…` or `job set --waiting <key>[=<value>] …` | Sets and takes off labels through `PATCH /items`, a merge: each `--label` set, each `--unset` taken off, every other label standing, `repositories` among them. It changes the items named by their numbers, or with `--waiting` every `draft`, `open` or `held` item carrying that label; a label more than 200 such items carry is refused whole with their count, nothing changed. It prints each item changed as JSON, then each refused as `itemId`, `code`, `error` and `next`, the step that mends it, and ends 1 where any was refused. An item a running job's lease holds fixed is refused: moving its work is `bmo-job job reassign`. One item's state, place, words and notices are the same verb's flags from a person's shell (「Operating the queue」) |
| `job deploy-order <item> --first <repository> --then <repository>` | Adds the pair to the item's label `deploy-order`, `<first>><then>` pairs joined with commas, saying that the first repository is deployed before the second, and prints the whole order. A repository is named with or without a leading `bmo-`. A pair the label already holds writes nothing; an empty name, one repository twice and a pair that would close a ring with the standing order are refused with nothing written. What the label already holds stays as written. The close record's order says nothing of deployment: only this label does |
| `job add --title <words> --goal <words> [--background <words>] --raised-by <item> [--repository <name>[,<name>]]… [--from-item <id>:<strand>[,<id>:<strand>]]` | Raises a draft in the queue and scope of the item it was raised from, the `--goal` as its own goal (what the row is to reach) and the `--background`, where given, as its background, the first `--repository` as its assignee (the repository its work is in), else the assignee of the item it was raised from, `--from-item` as its label `from-todo`, and that item's `ordered-by` as its own where it names one that the label's published list holds or no list is published for it (a list that cannot be read refuses the raise), and prints it. `--judgement` is the older spelling of `--goal`, and `--from-todo` of `--from-item`, and each is taken for it. The verb files no brief and joins no parts into one text, and a row with an empty `--goal` is refused before anything is filed. Where its work spans two repositories or more, named by `--repository` given again or by names joined with commas, the whole list, in the order given and each name once, is its label `repositories`, joined with commas |

- **`--by <name>`** names who writes it: the run's `BMO_RUN_AGENT` where left out, then `USER`; where none of them
  names anybody the verb is refused before anything is written.
- **Pages hosted elsewhere are refused** in a `--report` and an `--unfinished`, as in a question.
- **A run's variable,** `BMO_RUN_AGENT` among them: where `BMO_AGENT_PLACE` names a place, the `env` of the
  `run.json` in that folder alone, which names none for a person's line; else the shell's own.
- **Each answer is printed as JSON,** one a line. The verb reads no database of its own.
- **A run never moves its own item's state.** Whether the item is done, held or open again is decided by whoever
  ordered the work, through the service's routes; the verb leaves the run's words on the item and nothing else.

## Operating the queue

These verbs read the queues, their holds and the leases, and operate the queue, through the same operations the
queue tool's entries make (docs/tools.md, 「Who may operate the queue」, 「Items」 and 「The
queue, its holds and its leases」). They reach the job service as the item's verbs do (「The item's verbs」).

| Form | What it does |
|---|---|
| `queue list` | Every queue, a line each: `<name> [<state>] · <n> open · <n> leased · <n> holds` |
| `queue show <queue>` | That line, then `- hold <id>: <reason> · <holder> · until <ms>` for each hold |
| `queue set <queue> --state paused\|open` | Pauses the queue or opens it again |
| `queue hold add <queue> --reason <words> [--until <ms>] [--by <name>]` | Adds one hold, held by `--by`, else the run's `BMO_RUN_AGENT`, else `USER`, and is refused where none names anybody |
| `queue hold remove <queue> <hold>` | Releases the one hold that number names, the others standing |
| `lease list [--holder <name>] [--queue <name>]` | The leases standing now, a line each |
| `lease show <lease>` | One lease and what of its item it holds fixed |
| `lease remove <lease>` | Breaks the lease: its item is open again, and the holder's run is not stopped |
| `job set <item> [--state open\|draft\|held\|dropped\|merged] [--reason <words>] [--waits-for <item>:done\|live]… [--held-by-owner] [--merged-into <item>] [--title <words>] [--brief <words>] [--top\|--bottom\|--position <n>] [--priority <n>] [--notices-off <words>\|--notices-on]` | Changes one item as `bmo/todo_set` does beyond its labels, `--state draft` withdrawing its approval (docs/api.md, "Approvals"); `--label` and `--unset` named too are merged after |
| `job note remove <item> <note>` | Takes one note of the item back |

- **A reading is anyone's.** `queue list`, `queue show`, `lease list` and `lease show` read from any shell.
- **A change is a person's shell's alone.** Every other form refuses a harness's shell, one naming `CLAUDE_PID`,
  and a job's run, one naming `BMO_RUN_NAME`, before anything is asked, since such a shell sets any variable it
  likes and names nobody the verb could judge: the refusal says who may, a person who holds `editor` on the item or
  queue in the account service, and the next step, the hosted entry for a supervisor and the console or their own
  shell for a person.
- **It stops nothing.** A change that meets a leased item or a queue with leased items says the holder's run goes
  on to its end.
- **How it ends:**

  | What happened | Standard output | Standard error | Exit |
  |---|---|---|---|
  | It was read or changed | The lines above, or the item or queue as it now stands | | 0 |
  | It was refused: a harness's shell or a job's run, an argument out of shape, or the service's refusal | | `<verb>: refused —`, why, `Who may:` and `Next:` where they are known | 1 |

## `bmo-job mcp`

| Option | What it gives |
|---|---|
| `--service <url>` | The base address the service's routes stand at; required |
| `--token <token>` | The bearer token the calls are made with: the shared token, or a caller's own, under whose name the service records an approval the server gives (docs/settings.md, `[callers]`); read from `BMO_JOB_TOKEN` where it is left out. With a key named, it stands behind the key |
| `--key-file <path>` | The file of the launcher's unit key, `env/identity/<namespace>.token` of the data root; read from `BMO_JOB_KEY_FILE` where it is left out. Each call is made under the key, the service recording it as that unit's (docs/api.md, "Access"), and once more under the token where the key is refused 401 or 403; with none named, or a file holding no key, the token alone is sent |
| `--account <id>` | The account of the person every call is made for, sent as `Acting-Account` (docs/api.md, "Access"); read from `BMO_JOB_ACCOUNT` where it is left out, and the calls are the platform's where neither names one |
| `--approval-account <id>` | The account an approval the server gives is made for, the account the run it serves acts as: a change carrying `approval` is sent with that `Acting-Account`, and where the service refuses it `forbidden` or `access-unchecked` it is sent again as the server's other calls are, kept as the caller's recommendation (docs/api.md, "Approvals"); read from `BMO_JOB_APPROVAL_ACCOUNT` where it is left out |
| `--holder <name>` and `--queue <name>` | A holder name and the queues it is told of from the start, `--queue` given once for each; each needs the other |
| `--channel <capability>` | The experimental capability each event is also pushed on as a message |
| `--without <tools>` | Tools the server leaves out, their names comma-separated, the option given once or more; read from `BMO_JOB_MCP_WITHOUT` where it is left out. A tool left out is neither listed nor called; a name that is no tool of the plugin refuses the start |

The server ends when the harness closes its input, and then gives back the leases and deletes the
subscriptions it kept, waiting for the service to answer each.
