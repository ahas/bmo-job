# The queue's entries

`worker/todo_list` and `worker/todo_show` are the worker's readings; the `bmo/todo_*` entries are the chat
agent's. All answer out of the job service.

## Naming an item

`item` takes the item's number, or words of its title. Words find the first unfinished item whose title holds
them, else the first item that does. Pass the number wherever you have it.

## Reading: todo_list and todo_show

`worker/todo_list` and `bmo/todo_list` read the queue in its own order (priority, then position, then number), at
most 200 rows, one line each: `#<id> [<state>] <title> · <assignee> · merged into #<id>`.

- No filter: what is open (`draft`, `open`, `leased`).
- `all`: every state. `pending`: only drafts waiting for approval. `held`: only what is set aside. `merged`: only
  rows merged away. Name one; `all` wins over `pending`, `pending` over `held`, `held` over `merged`.
- `chat`: one room's items, by chat id; default: the whole queue.

An agent held to one room reads and changes the items of that room alone: another room's item, and a `chat` naming
another room, are refused.

`worker/todo_show` and `bmo/todo_show` read one item. By default they answer it as a person reads it, a few lines of
text; with `json` they answer the same reading as the JSON object of lines `{"lines": [...]}`. Both carry the item's
own words, its notes, its questions and its reports — the same entries, within the same budget and folded the same
way; only the shape differs.

The reading names the item `#<id> <title> [<state>]`, then its facts, the holds standing on it, its own three texts,
and then `Notes`, `Questions` and `Reports`. The three texts are the whole of what the item is told in its own words:

- `Conversation`: the words it was asked in, in the order they were said, each with who said it and when. Where the
  item carries none, the section is not there.
- `Background`: what stands around the work, where it has one.
- `Goal`: what the work is to reach. An item raised before these were fields answers `Brief` in its place.

The facts are the queue, the requester, the assignee and the room. In the text they read under those names and a
conversation entry shows its instant as a date with its offset from UTC named; in the JSON they stand under their
field names (`queueName`, `requesterName`, `assigneeName`, `scope`) and the instant is epoch milliseconds. In the
text each gathered entry stands under a head line with its words whole below it; in the JSON a note is
`- <writer> (note <id>): <text>` and a question `- #<id> [<state>] <text>`, with `→ <answer>` once answered.

What each rewrite of the item took out of it answers nowhere in this reading: an item says what it says now. Those
words stand in its rewrites, which the job service answers at its own route.

The three texts are answered whole. Of the three lists the entries are answered from the newest back until the
characters run out: 4,000 of notes, 2,000 of questions and 2,000 of reports. What is not reached is folded away, each
section naming how many it folded and which entries, and a last line counts everything folded. The newest entry of a
section is answered whatever its length. Where a list folded nothing, with `full` or without, a note or a report past
4,000 characters is cut there and ends in how much is left and the arguments that read on; each call with them answers
the next 4,000 at most, until one ends without that line. The job's final report and every question still waiting on
its answer are never folded and never cut, and take nothing of the budget. The fold lines are the same in both shapes,
and in the text the last one names both ways back: `full` and `json`.

- `item` (required): the item's number or title.
- `full` (optional, default false): every note, question and report; a note or a report past 4,000 characters is cut
  as above.
- `json` (optional, default false): the reading as the JSON object of lines rather than as text.
- `note` or `report` (optional, not both): the number of one entry, answered alone under the item's first line.
- `from` (optional, default 0, only with `note` or `report`): how many characters of that entry are read already.

The worker's two readings show a title in English: a title with letters outside the Latin script is shown as the
gate's kept translation, or as written with `[not translated]` after it. The chat agent's show titles as written.

```
bmo use worker/todo_list --json '{}'
bmo use bmo/todo_list --json '{"pending": true}'
bmo use bmo/todo_show --json '{"item": "<id>"}'
bmo use bmo/todo_show --json '{"item": "<id>", "json": true}'
bmo use bmo/todo_show --json '{"item": "<id>", "note": <note>, "from": 4000}'
```

`bmo use`'s own `--json` flag only loads the argument object onto the call; the reading answers as JSON when its
`json` argument is true, and as text otherwise.

## bmo/todo_add

Files a row through the job service, for the account your run acts as. It is a draft until an approval of an account
that holds editor on it opens it, unless the deployment opens its labels unattended. Where the receiver did not say
which account your run acts as, `accountNotRead` says why.

- `title` (required): the row's title.
- `goal` (required): what the row is to reach, in the words the work is to answer to. Say the outcome, not the
  procedure: the steps its work runs in are written by whoever orders the row, never in a goal.
- `background`: what stands around the work, what is going on and what was concluded, where the goal alone would
  leave whoever reads the row guessing. Left out, the row carries no background.
- `chat`: the room it came from, by chat id; default: this turn's room.
- `requester`: who asked; default: this session's agent.
- `model`: the job model, kept as the `model` label.

A row files no brief and joins no parts into one text: `goal` and `background` go to the service as the two fields
they are. A `goal` with nothing in it is refused before anything is filed.

```
bmo use bmo/todo_add --json '{"title": "Fix the held filter", "goal": "The list shows held items under held: true.", "background": "The owner found the filter skipping them."}'
```

The answer is `id` and `state`.

## bmo/todo_append

Adds words to an item as a note; a running job reads them before it reports.

- `item` (required), `text` (required).
- `by`: whose words; default: this session's agent.

A note is words beside the item: it widens no step of the plan the job runs in, writes no text of the item and
stops no work, so the stage under way runs on to its end. Where the words make that stage wrong, taking it down is
the stop's own road (`bmo/job_reassign`); where they change what the work is, rewrite the item so the words stand
in its conversation and the new outcome in its goal, and write the steps behind the work again.

The answer says the same, so the words you added are read for what they do:
`Added the words to item #<id> as a note: ...`.

## bmo/todo_wait

Keeps why you let an item wait as its `waiting-why` label and adds a note `Let wait: <why>`. The queue's
standing shows that line for the item. A wait carries its reason.

- `item` (required).
- `why` (required): one line saying why it waits. A call with none or a blank one is refused.

```
bmo use bmo/todo_wait --json '{"item": "<id>", "why": "Waits for the database move."}'
```

The answer is `Item #<id> waits: <why>`.

## bmo/todo_set

Changes what the call names and nothing else: labels on one item, several or every waiting one, and, on one item
named by `item`, its state, place, title, brief or notices (below, "One item beyond its labels").

Labels: sets and takes off labels on one item, several, or every waiting one at once. `labels` is a merge: a key given a
value is set to it, a key given `null` is taken off, and every label it does not name stays. Name exactly one of:

- `item`: one item, by its number or title.
- `items`: several items, by their numbers, at most 200.
- `waiting`: every waiting item (`draft`, `open` or `held`) carrying this label, `key` or `key=value`. Where more
  than 200 carry it, the call is refused with their count and nothing changes.

`labels`: the keys to change, e.g. `agent`, `model`, `role`, `repositories`, every repository a change
reaches joined with commas, or `deploy-order`, the repositories deployed before others as `<first>><then>` pairs
joined with commas, set whole: a pair left out is taken off.

```
bmo use bmo/todo_set --json '{"item": "<id>", "labels": {"repositories": "bmo-job,bmo-agency"}}'
bmo use bmo/todo_set --json '{"waiting": "model=<old model>", "labels": {"model": "<new model>"}}'
bmo use bmo/todo_set --json '{"items": [<id>, <id>], "labels": {"follows": null}}'
```

The answer is a line for each item: `#<id> [<state>] <title> · <key>=<value>, …` once changed, or `#<id> refused:
<why> Next: <what to do>`. One refused does not hold back the rest; the call is a refusal only where nothing changed.
To move the work of an item a job is running, use `bmo/job_reassign`.

### One item beyond its labels

These change one item, named by `item`, where the person the session acts for may ("Who may operate the queue"):

- `state`: `held` with `reason` (a sentence), `open` to release it, `draft` to withdraw its approval, `dropped`
  to close it, `merged` with `mergedInto`. `done` is refused: an item closes by its final report and its orderer's review.
- `waitsFor`: what the hold waits for, a list of `{"item": <number>, "until": "done" | "live"}`, with `held` or on an
  item standing held, replacing what it waited for. `done` is the item moving to done; `live` is it done with
  nothing of its work left to go live. Name it whenever the hold waits on another item: the job service ends each
  wait in the change that brings it, and the item's orderer is told the moment every wait has ended. A moment that
  has come already is refused: go on with the work instead.
- `heldByOwner`: `true`, with `held` or on an item standing held, marks the hold as given on the owner's direct
  instruction; `false` takes the mark off an item standing held.
- `mergedInto`: the item's number it is folded into; alone it moves the item to `merged`.
- `title`, `brief`: replaced as given.
- `place`: `top` or `bottom`, first or last among the unfinished items of its queue and priority; or `position`, a
  number, lowest first. `priority`: lowest first, a negative number allowed.
- `noticesOff`: the reason notices of it are switched off; `noticesOn: true` switches them on.

Labels named in the same call are merged after the change. Approving is `bmo/todo_approve`.

```
bmo use bmo/todo_set --json '{"item": "<id>", "state": "held", "reason": "<why it waits>"}'
bmo use bmo/todo_set --json '{"item": "<id>", "state": "held", "reason": "<why it waits>", "waitsFor": [{"item": <other id>, "until": "live"}]}'
bmo use bmo/todo_set --json '{"item": "<id>", "state": "open"}'
bmo use bmo/todo_set --json '{"item": "<id>", "mergedInto": <other id>}'
bmo use bmo/todo_set --json '{"item": "<id>", "place": "top"}'
bmo use bmo/todo_set --json '{"item": "<id>", "title": "<title>", "brief": "<brief>"}'
bmo use bmo/todo_set --json '{"item": "<id>", "noticesOff": "<why>"}'
```

The answer is the item as it now stands: `#<id> [<state>] <title> · queue <q> · priority <n> · position <n>`, a
`held:`, a `waits for:` (each `#<id> <until> (<waiting, met or unreachable>)`) and a `notices off:` line where they
stand, and, where a job had leased it, a line saying the job is not
stopped and its run goes on to its end.

## bmo/todo_note_remove

Takes one note of an item back: `item` and `note`, the number `todo_show` shows as `(note <id>)`. Where the person the session acts for may.

## bmo/queue_list and bmo/queue_show

`queue_list`: every queue, `<name> [<state>] · <n> open · <n> leased · <n> holds`. `queue_show` with `queue`: that
line, then `- hold <id>: <reason> · <holder> · until <ms>` or `· until released` for each hold.

## bmo/queue_set

`queue` and `state`, `paused` or `open`. A paused queue gives no next lease; items already leased keep their leases
and their work runs on, which the answer says. Where the person the session acts for may.

## bmo/queue_hold_add and bmo/queue_hold_remove

`queue_hold_add`: `queue`, `reason`, and `until` (epoch milliseconds) where the hold ends by itself; the turn's agent
holds it. `queue_hold_remove`: `queue` and `hold`, the number `queue_show` shows; the other holds stand. A hold is
added and released one at a time, never the list whole. Where the person the session acts for may.

```
bmo use bmo/queue_hold_add --json '{"queue": "todo", "reason": "<why>"}'
bmo use bmo/queue_hold_remove --json '{"queue": "todo", "hold": <id>}'
```

## bmo/lease_list, bmo/lease_show and bmo/lease_remove

`lease_list`, narrowed by `holder` or `queue`: `lease <id> · #<item> <title> · held by <holder> · queue <q> · runs
out at <ms>`. `lease_show` with `lease`: that line and what it holds fixed and why. `lease_remove` with `lease` breaks
it: its item is open again for the next lease, and the holder's run is not stopped. Where the person the session acts for may.

## Who may operate the queue

A state, place, title, brief or notices change, a note taken back, a queue paused or held, and a lease broken are
made for the person the session acts for, and the job service lets each through only where that person holds editor
on the item or the queue it touches. Otherwise it is refused `forbidden`, nothing changed, with who may and the next
step. Do not retry; ask the person who asked for it, or whoever governs them, to make it.

## bmo/todo_approve

Approves an item as the account your run acts as, your agent's owner account, or withdraws its approval.

- `item` (required).
- `note`: a note added with the approval or its withdrawal.
- `unapprove`: `true` withdraws the approval: an item `open` or `held` goes back to `draft`, awaiting approval
  again, its approvals taken off.

The answer is `id` and `state`, with `noteNotAdded` saying why where the note was refused, and `accountNotRead`
where the receiver did not say which account your run acts as. An approval opens a draft your run's account holds `editor` on. Where that account
does not reach the item, the approval is recorded as the platform's recommendation, `state` stays `draft`, and
`recommendation` says why: the item waits for the approval of an account that holds `editor` on it. After a
withdrawal, `state` is `draft`.

A withdrawal is refused on an item a lease stands on: a job is working it. The refusal names the lease and its
holder, and its `Next:` says the way on: withdraw once the lease has ended, or hold the item first, which ends the
lease while the job's run goes on to its end, and then withdraw. A draft has no approval to withdraw, and a finished
item none that moves anything; both are refused `conflict`.

## Refusals

An answer with `isError: true` is a refusal; its text says why, and where it says them, `Who may:` and `Next:`.

| Refusal | What to do |
|---|---|
| `there is no item "..." in the queue` / `not-found` | Read `bmo/todo_list` with `all: true` and pass the item's number. |
| `todo_append: nobody is named as the words' writer` | This session names no agent. Pass `by`, whose words they are. |
| `the data root is set nowhere` | The session's record and the tool's environment name no `BMO_DATA_DIR`. Say the queue could not be reached. Say the queue could not be reached. |
| `todo_show: the ... could not be read` | The job service did not answer one of the item's lists (notes, reports, questions or a question's replies); the text names it. Nothing of the reading is answered in its place. Say the item could not be read and try again. |
| ``todo_show: pass `note` or `report`, not both`` | Name one entry a call. |
| ``todo_show: `from` reads one entry on; ...`` | Pass `note` or `report` with `from`. |
| `todo_show: item #... has no note ...` (or `report`) | Read the item with `full` and pass a number it shows. |
| `todo_show: note ... is ... characters long; ...` (or `report`) | Pass a `from` below the length named. |
| `<entry>: missing field ...` or another argument error | Pass the argument the text names, in the schema's type. |
| `the job service's address is set nowhere` / `... token is set nowhere` / `... could not be reached` | The job service is down or not set up here. Say the queue could not be reached. |
| `label_value_unknown` | The text lists the allowed values. Pass one of them as `model`. |
| `record-kept` | The labels `asked-in`, `asked-messages` and `asked-by` stay as the item was raised. Leave them and change the other labels. |
| `item-frozen` | A lease holds that field fixed; the text names the holder and the reason. Nobody changes it while the lease stands. Where a job runs it and the owner asked for the move, use `bmo/job_reassign`; otherwise leave the item until the lease ends. |
| `name one of item, items or waiting` | Pass exactly one of them. |
| `labels names no key` | Pass `labels` with at least one key, set to a value or to `null`. |
| `<n> waiting items carry ..., more than the 200 one change takes` | Nothing changed. Narrow the label, e.g. `key=value` in place of `key`, or name the items by their numbers, 200 at most a call. |
| `no waiting item carries ...` | Nothing matched. Read `bmo/todo_list` with `all: true` and name the items. |
| `conflict` | The item's state does not allow it. Read it with `bmo/todo_show` and act on its state. |
| `forbidden` | The person the session acts for holds no relation that lets them make it. Not this session's to do: ask the person who asked for it, or whoever governs them, to make it. |
| `access-unchecked` | The account service could not be asked. Nothing changed; say the account service could not be reached. |
| `an item moves to done only by its close` | The job's close and its orderer's review close it. |
| `reason_required` / `reason_without_hold` | A move to `held` carries `reason`; give `reason` with `held` alone. |
| `unknown-item` | `mergedInto` names no item. Read `bmo/todo_list` with `all: true`. |
| `not-found` on a hold, a lease or a note | Read `bmo/queue_show`, `bmo/lease_list` or `bmo/todo_show` again and pass a number it shows. |
| `gone` | The lease has ended already; its item is no longer held by it. |
