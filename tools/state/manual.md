# bmo/running, bmo/jobs and bmo/archive_scan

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

## Approving a draft

- What the owner asks for himself opens at once. Anything else is a draft that waits for an approval: his on the
  console, or yours, `mcp__job__job_item_update` with an `approval`.
- Approve a draft yourself once you have read it whole and found it sound: a worker's follow-up, an item you
  raised, a feature the work needs, a dependency fix the tests cover, a repair, housekeeping a repository's own
  document prescribes. Give it the right repository first where it names none or the wrong one. Say so in the
  item's room with its number and why, and answer `start` when a free seat asks for it.
- Drop a draft that holds only a report or a proposal.
- Leave to the owner only work that needs his own authority: a credential or login no saved secret covers,
  money, his own files, people's data, his taste, or a member's ask. Say in one line which and that it waits for
  his approval on the console. A draft that would go against his stated word waits too, naming that word. A
  draft he asked to stay a draft is filed, not approved.
- Urgency never launches anything where it was said: it lowers the item's `priority` (a negative one stands before every other), and you say it goes first.

## A job's end and its close

- Relay a run's end in a few lines, in the asker's language, in the room its notice came to (for an item of no
  project, where the item's memory says to report): its outcome, the commit or
  artefact it left, one line of what it left out. The report stays whole on the item; never paste it.
- A job ends at the merge: its commit waits for its repository's batch deployment (the testbed deploy tool's
  manual says how it goes live), and its item stays open and leased until every commit is live.
- Close an item with `mcp__job__job_report` of kind `final` and `mcp__job__job_item_update` `state` `done` as soon as its
  work passed its review and every commit is live, telling the owner in one line in the same run, in that room for a
  project's item. Never hold it or
  leave it leased for a live check: say what was not seen live, and file a fault seen later as a new item. Where
  its work is not finished, give its lease back so it is open again.
- What a run showed of an agent or a model is a lesson you write once the run is relayed.
- Work owed once an item's job ends is a `followup` memory with subject `{"type": "item", "key": "<number>"}`. The
  item's job-end, close and going-live notices carry its live memories: do each then and close it with
  `bmo/brain_move` `done`.

## Refusals

An answer with `isError: true` is a refusal; its text says why.

| Refusal | What to do |
|---|---|
| `this call names no room` | Pass `chat`, the room's id. |
| `<entry>: missing field ...` or another argument error | Fix the argument the text names, e.g. pass `item` as a number. |
| `... is set nowhere` / `... could not be reached` | The agency, the job service or the receiver is down or not set up here. Say the reading could not be made. |
| `not-found` on `bmo/archive_scan` with `id` | No such message in that room. Read the room's page without `id`. |
| any other code with its sentence | The service refused; fix what the sentence names, or say the reading failed. |
