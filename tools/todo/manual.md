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
- `chat`: one room's items, by chat id; default: this turn's room, or the whole queue outside a turn.

`worker/todo_show` and `bmo/todo_show` read one item: `#<id> <title> [<state>]`, a line of `queueName`,
`requesterName`, `assigneeName` and `scope`, the brief, then `Notes`, `Questions` and `Reports`. A question line
is `#<id> [<state>] <text>`, with `→ <answer>` once answered. It shows the newest 30 notes and the newest 5
reports, with a line saying how many older ones it left out, and cuts a note or report past 4,000 characters,
saying how many it left out.

- `item` (required): the item's number or title.

The worker's two readings show a title in English: a title with letters outside the Latin script is shown as the
gate's kept translation, or as written with `[not translated]` after it. The chat agent's show titles as written.

```
bmo use worker/todo_list --json '{}'
bmo use bmo/todo_list --json '{"pending": true}'
bmo use bmo/todo_show --json '{"item": "<id>"}'
```

## bmo/todo_add

Files a row through the job service. It is a draft until an approver approves it, unless the deployment opens
its labels unattended.

- `title` (required): the row's title.
- `what`, `do`, `conclusion`: what the work is, what has to be done, what was concluded. They are joined, in that
  order, into the brief.
- `chat`: the room it came from, by chat id; default: this turn's room.
- `requester`: who asked; default: this session's agent.
- `model`: the job model, kept as the `model` label.

```
bmo use bmo/todo_add --json '{"title": "Fix the held filter", "what": "The list skips held items.", "do": "Read held items under held: true."}'
```

The answer is `id` and `state`.

## bmo/todo_append

Adds words to an item as a note; a running job reads them before it reports.

- `item` (required), `text` (required).
- `by`: whose words; default: this session's agent.

The answer is `Added the words to item #<id>.`

## bmo/todo_wait

Keeps why you let an item wait as its `waiting-why` label and adds a note `Let wait: <why>`. The queue's
standing shows that line for the item.

- `item` (required).
- `why`: one line. Leave it out or empty to take the label off.

```
bmo use bmo/todo_wait --json '{"item": "<id>", "why": "Waits for the database move."}'
```

The answer is `Item #<id> waits: <why>`, or `Item #<id> waits for its orderer no more.`

## bmo/todo_set

Sets and takes off labels on one item, several, or every waiting one at once. `labels` is a merge: a key given a
value is set to it, a key given `null` is taken off, and every label it does not name stays. Name exactly one of:

- `item`: one item, by its number or title.
- `items`: several items, by their numbers, at most 200.
- `waiting`: every waiting item (`draft`, `open` or `held`) carrying this label, `key` or `key=value`. Where more
  than 200 carry it, the call is refused with their count and nothing changes.

`labels` (required): the keys to change, e.g. `agent`, `model`, `role`, or `repositories`, every repository a change
reaches joined with commas.

```
bmo use bmo/todo_set --json '{"item": "<id>", "labels": {"repositories": "bmo-job,bmo-agency"}}'
bmo use bmo/todo_set --json '{"waiting": "model=<old model>", "labels": {"model": "<new model>"}}'
bmo use bmo/todo_set --json '{"items": [<id>, <id>], "labels": {"follows": null}}'
```

The answer is a line for each item: `#<id> [<state>] <title> · <key>=<value>, …` once changed, or `#<id> refused:
<why> Next: <what to do>`. One refused does not hold back the rest; the call is a refusal only where nothing changed.
To move the work of an item a job is running, use `bmo/job_reassign`.

## bmo/todo_approve

Approves an item under the chat caller's token.

- `item` (required).
- `note`: a note added with the approval.
- `unapprove`: always refused; an approval cannot be taken back.

The answer is `id` and `state`. `state` still `draft` means the approval was recorded as a recommendation: this
caller is no approver, and the item waits for one.

## Refusals

An answer with `isError: true` is a refusal; its text says why.

| Refusal | What to do |
|---|---|
| `there is no item "..." in the queue` / `not-found` | Read `bmo/todo_list` with `all: true` and pass the item's number. |
| `<entry>: missing field ...` or another argument error | Pass the argument the text names, in the schema's type. |
| `the job service's address is set nowhere` / `... token is set nowhere` / `... could not be reached` | The job service is down or not set up here. Say the queue could not be reached. |
| `label_value_unknown` | The text lists the allowed values. Pass one of them as `model`. |
| `item-frozen` | A lease holds that field fixed; the text names the holder and the reason. Nobody changes it while the lease stands. Where a job runs it and the owner asked for the move, use `bmo/job_reassign`; otherwise leave the item until the lease ends. |
| `name one of item, items or waiting` | Pass exactly one of them. |
| `labels names no key` | Pass `labels` with at least one key, set to a value or to `null`. |
| `<n> waiting items carry ..., more than the 200 one change takes` | Nothing changed. Narrow the label, e.g. `key=value` in place of `key`, or name the items by their numbers, 200 at most a call. |
| `no waiting item carries ...` | Nothing matched. Read `bmo/todo_list` with `all: true` and name the items. |
| `conflict` | The item's state does not allow it. Read it with `bmo/todo_show` and act on its state. |
| `the job service records an approval and moves nothing back` | Pass no `unapprove`. To stop the work, say so on the item with `bmo/todo_append`. |
