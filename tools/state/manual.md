# bmo/running, bmo/jobs, bmo/work_order and bmo/archive_scan

Each reading answers as text, one line each, and as `{"lines": [...]}`. An empty reading answers one line saying
nothing is there.

## bmo/running

The agency's jobs starting or running on this machine, newest first, every room's.

- `limit`: how many, 1 to 500; default: 50.
- `full`: each job's report whole, under its line; default: false.
- `chat`: accepted and not used; a room's own runs are `bmo/jobs`.

```
bmo use bmo/running --json '{}'
```

A line is `#<job> [<state>] item #<item> · <worker> · <role> · room <room> · <outcome>`, each part only where
the job has it.

## bmo/jobs

One room's jobs, newest first, every state, in the same line shape.

- `chat`: the room, by chat id; default: this turn's room.
- `limit`: how many, 1 to 500; default: 50.
- `full`: each job's report whole; default: false.

```
bmo use bmo/jobs --json '{"limit": 10, "full": true}'
```

## bmo/work_order

One item's work order from the job service.

- `item` (required): the item's number.

```
bmo use bmo/work_order --json '{"item": <id>}'
```

The first line is `item #<id> — <state>`, then `purpose:` and `directive:`, then under `tasks` one line per task:
`<stage>. [<state>] <title> (<assignee>)`, with `· waits on item #<item> in <repository>` where its step waits on
another item's work, and `· task <id>` last, the number `bmo/work_order_task_set` names the task by.

## bmo/archive_scan

A room's archived messages from the receiver, newest first, each as `#<id> <sender> <sentAt>: <text>`.

- `chat`: the room, by chat id; default: this turn's room.
- `id`: one message, whole; the other filters are then not used.
- `limit`: how many, 1 to 500; default: 100.
- `before_id`: carry on before this message; pass the last line's id to read the next page.
- `contains`: only messages holding this text.
- `sender`: only this sender's messages, by sender id, picked from the page read.

```
bmo use bmo/archive_scan --json '{"contains": "invoice", "limit": 20}'
bmo use bmo/archive_scan --json '{"id": <message id>}'
```

## Refusals

An answer with `isError: true` is a refusal; its text says why.

| Refusal | What to do |
|---|---|
| `this call names no room` | Pass `chat`, the room's id. |
| `<entry>: missing field ...` or another argument error | Fix the argument the text names, e.g. pass `item` as a number. |
| `... is set nowhere` / `... could not be reached` | The agency, the job service or the receiver is down or not set up here. Say the reading could not be made. |
| `not-found` on `bmo/work_order` | The item has no work order. Read the item with `bmo/todo_show`. |
| `not-found` on `bmo/archive_scan` with `id` | No such message in that room. Read the room's page without `id`. |
| any other code with its sentence | The service refused; fix what the sentence names, or say the reading failed. |
