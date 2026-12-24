# The tools

## What they are

- **The service provides three tools to the tool host,** each a folder under `tools/` with its `tool.toml`,
  the executable it runs and the schemas its entries name: `todo`, the queue's readings, its filing, the words
  added to a row, its labels and its approval, and the changes of items, queues, holds and leases; `state`, the chat agent's readings of what runs, a room's job runs
  and a room's archived messages; and `launch`, a research sent out and an item's work moved
  to another agent or model.
- **Each is declared in the tool host's manifest format,** protocol 1, and placed and registered by this
  repository's deployment (docs/deploy.md). The host reads every manifest alike and knows no entry by name.
- **Every entry names its folder's `manual.md` as its manual:** how to call each entry of the tool, its
  arguments, its answer and each refusal with what to do next. The host hands it to a session with the entry's
  first call. The `description` is one line of what the entry does.
- **The owner of an entry is the capability a session must hold:** the worker's two queue readings ask for
  `queue.read`, and every entry of the chat agent's `bmo` namespace asks for `room.tools`. What a session's call
  reaches is judged by the job service by the relations of the person it acts for (「Who may operate the queue」).
  No entry declares a grant.
- **Every refusal says who may act and what to do next:** the entry's manual lists each with its next step, and a
  refusal an entry makes itself carries both in its own words.

## The todo tool

- **`worker/todo_list`** and **`bmo/todo_list`** read the queue in its own order. By default what is open: not
  finished, not set aside, not merged away. `all` reads every state, `pending` the drafts that await a
  person's approval, `held` what is set aside, `merged` what was merged away, and `chat` one room, by the
  item's scope.
- **An agent held to one room works that room's items alone.** A `bmo` entry reads the room from the receiver's
  `GET /acting-account` of the call's agent (`room`, a number, absent or null for an agent held to none): a list
  answers the room's items only, and an entry naming an item of another room or of none, a merge into one among
  them, is refused. An item's room is its `roomId`, else the room its `scope` names. The entry is refused where
  the receiver does not say, a name it holds no supervisor account for being held to none.
- **`worker/todo_show`** and **`bmo/todo_show`** read one item: its number, or the title of one that is
  not finished. By default it answers as a person reads it, a few lines of text; with `json` it answers the same
  reading as the JSON object of lines `{"lines": [...]}` — the same entries, within the same budget and folded the
  same way, only in another shape. In the text the facts read under the names a person reads them by and a
  conversation instant is a date with its offset named; in the JSON they stand under their field names and epoch
  milliseconds. The answer carries the item, then its own three texts whole and in their order, the conversation
  piece by piece with who said each and when, the background and the goal, the brief standing where the item has
  no goal; then its notes, each with its number, its questions, each with its number, its state, its words and the
  answer it was settled with, and its reports. What the item's rewrites took out of it answers nowhere in this
  reading, nor in any other the queue tools give: they are a row of their own, read at `GET
  /items/{itemId}/rewrites` by whoever examines how an item came to say what it says. An
  item a long job wrote on gathers hundreds of those three, so the reading answers them from the newest back
  until four thousand characters of notes, two thousand of questions and two thousand of reports are spent.
  **What the characters do not reach is folded away:** each section says how many it folded and names which, by the
  number it shows each entry by, and a last line counts everything folded. The newest entry of a section is answered
  whatever its length, so a section the item has is never left unanswered. **What the job ended on is never
  folded:** its final report stands whatever its age, whole whatever its length and outside the budget, and so does
  every question still waiting on its answer. **`full`** answers every note, question and report. Where a list folded
  nothing, with `full` or without, a note or a report past four thousand characters is cut there, with how much it
  left out and the arguments that read on: `note` or `report` with `from`, which answer that entry alone, four
  thousand characters at most a call. A list the job service refuses or does not
  answer refuses the reading, naming the list.
- **The worker's two readings show every title in the worker's language, English.** A title with no letter
  outside the Latin script stands as written. Any other is shown as the translation the gate keeps for it,
  read through the gate's kept translations by the title's digest, so the reading never asks the gate's
  translator and never waits on a model; the translation is asked of the gate by whoever hands the item to a
  worker, ahead of the reading. The gate is the one the session's record names, by its address in
  `BMO_GATE_URL` and its token file in `BMO_GATE_TOKEN_FILE`.
- **A title with no translation kept is shown as written with `[not translated]` after it,** and so is every
  title of a reading whose gate is named nowhere, cannot be reached, refuses, or has not answered within five
  seconds: the reading is never held for a translation. The item's three texts, its brief where it has one, the
  notes, the questions and the reports stand as written, in the language each was written in: the readings of the
  queue keep every text as its writer wrote it, and whoever hands an item's words to a worker renders them in the
  worker's language.
- **The chat agent's readings show every title as written,** in the language a person filed it in.
- **`bmo/todo_add`** files a row through `POST /items`: its title, its `goal` (what the row is to reach) and,
  where there is more to know than the goal carries, its `background`, the room it came from as its scope, its
  requester and, where named, its model. It files no brief and glues no parts into one text: the two fields go to
  the service as the two fields they are. A row with nothing in its `goal` is refused before anything is filed,
  its next step naming the one thing the row asks for. The row is filed for the account the run acts as, as the
  item's `account` and its `account` label, so the row is that account's to read and work in the console. A row is
  filed as the platform's, so it is a draft until an approval of an account that holds `editor` on it opens it.
- **The account a run acts as is its agent's owner account,** as the receiver answers it for the turn's agent
  (`GET /acting-account`), read from the agency's registration and never from what the turn says; where the
  receiver names none, it is the account the session's record names, and else none. Where the receiver was asked
  and did not name it, a filing or an approval says why under `accountNotRead`.
- **`bmo/todo_append`** adds words to an item as a note, so a running job reads them before it reports. Its answer
  says what the note does and what it does not: the words reach the job as what their writer added, they widen no
  step of the plan the job runs in and move no text of the item, and where they make the stage under way wrong the
  orderer takes it down the stop's own road (`bmo/job_reassign`) or leaves the stage to its end and writes the
  plan behind it. Words that change what the work is are a rewrite of the item, which files the words in its
  conversation and the new goal in its goal.
- **`bmo/todo_wait`** keeps why its orderer lets an item wait rather than launch it: one line set as the item's
  `waiting-why` label and said in a note, which agency's queue standing shows for the item in place of its own
  reason. A wait carries its reason: a call naming no reason or a blank one is refused.
- **`bmo/todo_set`** changes what a call names and nothing else. Labels it changes through `PATCH /items`, a merge: a key given a value is set to it, a key given
  null taken off, every other key standing, so `agent`, `model`, `role` and `repositories`, the comma-joined list
  of every repository a change reaches, are set the same way. It changes one item, named by its number or title;
  several, by their numbers; or every waiting one, `draft`, `open` or `held`, carrying a label `key` or
  `key=value`. A label more than 200 waiting items carry, more than one change takes, is refused whole with their
  count and the next step, nothing changed, so no item is left unchanged unsaid. Each item changes or is refused on its own, and the answer is a line for each: the item
  and its labels as they now stand, or why it was refused with the next step. An item a running job's lease holds
  fixed is refused, since what a job was launched with changes only once it has stopped: moving its work is
  `bmo/job_reassign`. Beyond its labels it changes one item, named by `item`, through `PATCH /items/{itemId}`, as
  「Items」 says.
- **`bmo/todo_approve`** gives an approval through `PATCH /items/{itemId}` as the account the run acts as: it
  opens a draft that account holds `editor` on. Where the run acts as no account, or the service refuses that
  account as `forbidden` or cannot check it (`access-unchecked`), the approval is given again as the platform's and
  kept as a recommendation, the item stays a draft, and the answer says why under `recommendation`. With `unapprove` it
  withdraws it through the same route with `state: "draft"` (docs/api.md, "Approvals"): an item `open` or `held`
  goes back to awaiting approval, its approvals taken off. An item a lease stands on is refused with the lease, its
  holder and the next step the service names; a draft, and an item finished, are refused as well. A note the service
  refuses leaves the approval standing, and the answer says why under `noteNotAdded`.

## Who may operate the queue

- **Operating the queue is moving an item's state, its place, its title, brief or notices, taking a note back,
  pausing or opening a queue, adding or releasing a hold, and breaking a lease.**
- **A hosted entry acts for the person of its session's account,** and the job service judges each change by that
  person's relations in the account service (docs/api.md, "Access"): `editor` on the item, or on the queue, the
  change touches. The tool judges nothing of its own and declares no grant; a change the person may not make comes
  back `forbidden`, naming who holds the relation and the next step. A session that acts for no account makes the
  platform's calls.
- **A hosted filing and approval are the platform's,** whatever account the session acts for: a supervisor's word
  is a recommendation, and only the person's own approval, given where the call is made for them, opens a draft.
- **A shell judges it by whose shell it is.** The verbs of the command line (docs/cli.md, 「Operating the queue」)
  make a change from a person's shell alone. A harness's shell, one naming `CLAUDE_PID`, and a job's run, one naming
  `BMO_RUN_NAME`, set any variable they like and so name nobody a verb could judge: the change is refused with who
  may and the next step, the hosted entry for a supervisor, the console or their own shell for a person.
- **The readings are anyone's** who holds the entry: the queues, their holds and the leases standing.
- **Every change stops nothing.** A hold, a drop or a merge of a leased item, a pause or a hold of its queue, and a
  lease broken leave the holder's run going on to its end; each answer says so where the service says the item or
  the queue stood leased.

## Items

- **`bmo/todo_set` changes one item beyond its labels:** `state` to `open` (its release), `draft` (its approval
  withdrawn, as `bmo/todo_approve` with `unapprove` does), `held` with `reason` and, where the hold waits on other items, `waitsFor` (docs/api.md, Items, "What a hold waits for"), which an item standing held also takes, `heldByOwner`, true for a hold given on the owner's direct instruction (docs/api.md, Items, "A hold given on a direct instruction"), with `held` or on an item standing held, `dropped`, or `merged` with `mergedInto`, a `mergedInto` alone moving it to `merged`; `title`, and `brief` where
  an item raised before the three texts carries one (its `background`, `goal` and `conversation` are a rewrite's,
  never a change's, and the entry says so when asked for them);
  `place`, `top` or `bottom`, first or last among the unfinished items of its queue and priority, read from the
  queue as it stands, or `position`; `priority`; and `noticesOff`, the reason notices of it are switched off, or
  `noticesOn` to switch them on. A move to `done` is refused: an item closes by its final report and whoever ordered
  the work takes it. Approving stays `bmo/todo_approve`. Labels named in the same call are merged after the change,
  as above.
- **`bmo/todo_note_remove`** takes one note of an item back, by the item and the note's number.

## The queue, its holds and its leases

- **`bmo/queue_list`** reads every queue, a line each: its name, its state, its open and leased counts and how many
  holds stand on it. **`bmo/queue_show`** reads one, with a line for each hold: its number, its reason, who holds
  it and until when.
- **`bmo/queue_set`** pauses a queue or opens it again, by its `state`: a paused queue gives no next lease.
- **`bmo/queue_hold_add`** adds one hold through `POST /queues/{queueName}/holds`: its reason, and `until`, the time
  after which it no longer stands, where it ends by itself. Its holder is the turn's agent. **`bmo/queue_hold_remove`**
  releases one hold by its number through `DELETE /queues/{queueName}/holds/{holdId}`, every other hold standing. A
  queue's holds are never replaced whole from here.
- **`bmo/lease_list`** reads the leases standing now, a line each, narrowed to a `holder` or a `queue` where named;
  **`bmo/lease_show`** reads one, with what of its item it holds fixed and why.
- **`bmo/lease_remove`** breaks a lease: it reads it, gives it back through `DELETE /leases/{leaseId}`, and answers
  that its item is open again for the next lease and that the run its holder holds was not stopped.

## The state tool

- **`running`** is the agency's jobs that are starting or running on this machine, newest first; a room's own
  runs are the `jobs` reading.
- **`jobs`** is the agency's jobs for the room the call names or the turn's own, newest first, each with its
  state, its item, its worker, its role and its room, and its report where `full` asks for it.
- **`archive_scan`** is the receiver's messages of one room, newest first: one message by its id, or a page
  narrowed by the text it holds, the message it carries on before and its sender.

## The launch tool

- **`bmo/job_reassign`** moves an item's work to another agent, model or role in one call, on the owner's word.
  A job is stopped only on the owner's word: nothing in the job service or its tools stops one by itself, and this
  entry is the supervisor's explicit call. It names the item by its number
  alone, since a stop cannot be undone: a title is refused with the next step, finding the number with
  `bmo/todo_list`. The agent it acts for is the session record's holder, never a name an argument or a variable
  carries. It reads the item; a finished
  one, `done`, `dropped` or `merged`, is refused, its work staying where it ran. It then stops the item's job that
  is starting, running or under review, read from the agency's jobs by the item, through the agency's job stop for
  that agent, with the call's reason as the job's report; its refusal ends the call with nothing changed. Once no
  job holds the item, its labels are merged as `bmo/todo_set` merges them: `agent`, `model` and `role` where named,
  and, where a model is named and no agent, the `agent` label taken off, since an agent label stands over a model
  label. A lease still holding them fixed, one an ended job keeps for its item's close, refuses the change with
  its holder and reason. A held item is opened again, a note on the item says what moved, by whom and why, and the
  answer says where the item stands. It launches nothing: an open item waits for its next launch, the
  supervisor's, and a draft for its approval first.
- **`search`** asks the `research/run` entry the session holds, on the call's own socket back into the host,
  with the question it asks, the language its document and narration come in, and the room the result is told
  to. The language is `ko` or `en` where the caller names one, else the question's script: Korean where it holds
  Hangul, English otherwise. A page named by `import` is asked for whole. The research's result comes back to
  the room when it ends; the call answers at once with the run's id and state.

## What is not here

- **The word-chain game and the waits are other units' tools.** The word-chain service places
  `bmo/word_chain_start` and `bmo/word_chain_stop`, and the receiver places `bmo/wait`, so this repository
  declares none of them.
- **A web research is the research unit's,** reached through the entry above; a page fetched directly
  is the explorer's `web/web_fetch`. This tool launches the research and does not fetch a page itself.
