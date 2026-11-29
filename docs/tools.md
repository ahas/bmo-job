# The tools

## What they are

- **The service provides three tools to the tool host,** each a folder under `tools/` with its `tool.toml`,
  the executable it runs and the schemas its entries name: `todo`, the queue's readings, its filing, the words
  added to a row, its labels and its approval; `state`, the chat agent's readings of what runs, a room's job runs,
  one item's work order and a room's archived messages; and `launch`, a research sent out and an item's work moved
  to another agent or model.
- **Each is declared in the tool host's manifest format,** protocol 1, and placed and registered by this
  repository's deployment (docs/deploy.md). The host reads every manifest alike and knows no entry by name.
- **Every entry names its folder's `manual.md` as its manual:** how to call each entry of the tool, its
  arguments, its answer and each refusal with what to do next. The host hands it to a session with the entry's
  first call. The `description` is one line of what the entry does.
- **The owner of an entry is the capability a session must hold:** the worker's two queue readings ask for
  `queue.read`, and every entry of the chat agent's `bmo` namespace asks for `room.tools`. No entry declares a
  grant: the job service's own caller tokens decide what a filing and an approval are, and the agency's route
  decides whether the turn may file an item.
- **Every refusal says who may act and what to do next:** the entry's manual lists each with its next step, and a
  refusal an entry makes itself carries both in its own words.

## The todo tool

- **`worker/todo_list`** and **`bmo/todo_list`** read the queue in its own order. By default what is open: not
  finished, not set aside, not merged away. `all` reads every state, `pending` the drafts that await a
  person's approval, `held` what is set aside, `merged` what was merged away, and `chat` one room, by the
  item's scope.
- **`worker/todo_show`** and **`bmo/todo_show`** read one item whole: its number, or the title of one that is
  not finished. The answer carries the item, its notes, its questions, each with its number, its state, its
  words and the answer it was settled with, and its reports. It shows the newest thirty notes and the newest five
  reports, saying how many older ones it left out, and cuts a note or a report past four thousand characters,
  saying how much it left out, so an item a long job wrote on does not fill the reader's context.
- **The worker's two readings show every title in the worker's language, English.** A title with no letter
  outside the Latin script stands as written. Any other is shown as the translation the gate keeps for it,
  read through the gate's kept translations by the title's digest, so the reading never asks the gate's
  translator and never waits on a model; the translation is asked of the gate by whoever hands the item to a
  worker, ahead of the reading. The gate is the one the session's record names, by its address in
  `BMO_GATE_URL` and its token file in `BMO_GATE_TOKEN_FILE`.
- **A title with no translation kept is shown as written with `[not translated]` after it,** and so is every
  title of a reading whose gate is named nowhere, cannot be reached, refuses, or has not answered within five
  seconds: the reading is never held for a translation. The brief, the notes, the questions and the reports
  stand as written, since what is written for a worker is English at its source.
- **The chat agent's readings show every title as written,** in the language a person filed it in.
- **`bmo/todo_add`** files a row through `POST /items`: its title, its brief from what is to be done and what
  was concluded, the room it came from as its scope, its requester and, where named, its model. A row filed
  this way is a draft until an approver approves it.
- **`bmo/todo_append`** adds words to an item as a note, so a running job reads them before it reports.
- **`bmo/todo_wait`** keeps why its orderer lets an item wait rather than launch it: one line set as the item's
  `waiting-why` label and said in a note, which agency's queue standing shows for the item in place of its own
  reason; a call naming no reason takes the label off.
- **`bmo/todo_set`** changes labels through `PATCH /items`, a merge: a key given a value is set to it, a key given
  null taken off, every other key standing, so `agent`, `model`, `role` and `repositories`, the comma-joined list
  of every repository a change reaches, are set the same way. It changes one item, named by its number or title;
  several, by their numbers; or every waiting one, `draft`, `open` or `held`, carrying a label `key` or
  `key=value`. A label more than 200 waiting items carry, more than one change takes, is refused whole with their
  count and the next step, nothing changed, so no item is left unchanged unsaid. Each item changes or is refused on its own, and the answer is a line for each: the item
  and its labels as they now stand, or why it was refused with the next step. An item a running job's lease holds
  fixed is refused, since what a job was launched with changes only once it has stopped: moving its work is
  `bmo/job_reassign`.
- **`bmo/todo_approve`** gives the chat caller's approval through `PATCH /items/{itemId}`. The job service
  records an approval and has no route that takes one away, so a call asking to unapprove is refused with that
  sentence.

## The state tool

- **`running`** is the agency's jobs that are starting or running on this machine, newest first; a room's own
  runs are the `jobs` reading.
- **`jobs`** is the agency's jobs for the room the call names or the turn's own, newest first, each with its
  state, its item, its worker, its role and its room, and its report where `full` asks for it.
- **`work_order`** is the job service's work order of one item: its state, its purpose, its directive and its
  tasks in stage order, each task with the item whose work its step waits on and the repository that work must
  stand on, where it waits on any.
- **`archive_scan`** is the receiver's messages of one room, newest first: one message by its id, or a page
  narrowed by the text it holds, the message it carries on before and its sender.

## The launch tool

- **`bmo/job_reassign`** moves an item's work to another agent, model or role in one call, on the owner's word.
  A job is stopped only on the owner's word: nothing in the job service or its tools stops one by itself, and this
  entry is the supervisor's explicit call, made in the turn that carries that word. It names the item by its number
  alone, since a stop cannot be undone: a title is refused with the next step, finding the number with
  `bmo/todo_list`. The agent it acts for is the session record's holder, never a name an argument or a variable
  carries. It reads the item; a finished
  one, `done`, `dropped` or `merged`, is refused, its work staying where it ran. It then stops the item's job that
  is starting, running or under review, read from the agency's jobs by the item, through the agency's job stop for
  that agent, with the call's reason as the job's report; the agency stops it only where every message of
  the turn is the owner's, and its refusal, `no-turn` or `not-owner`, ends the call with nothing changed. Once no
  job holds the item, its labels are merged as `bmo/todo_set` merges them: `agent`, `model` and `role` where named,
  and, where a model is named and no agent, the `agent` label taken off, since an agent label stands over a model
  label. A lease still holding them fixed, one an ended job keeps for its item's close, refuses the change with
  its holder and reason. A held item is opened again, a note on the item says what moved, by whom and why, and the
  answer says where the item stands. It launches nothing: an open item waits for its next launch, the
  supervisor's, and a draft for its approval first.
- **`search`** asks the `research/run` entry the session holds, on the call's own socket back into the host,
  with the depth the call names (`search:basic`, `search:thorough` or `search:exhaustive`) and the room the
  result is told to. A page named by `import` is asked for whole. The research's result comes back to the room
  when it ends; the call answers at once with the run's id and state.

## What is not here

- **The word-chain game and the waits are other units' tools.** The word-chain service places
  `bmo/word_chain_start` and `bmo/word_chain_stop`, and the receiver places `bmo/wait`, so this repository
  declares none of them.
- **A web search at a depth is the research unit's,** reached through the entry above; a page fetched directly
  is the explorer's `web/web_fetch`. This tool launches the research and does not fetch a page itself.
