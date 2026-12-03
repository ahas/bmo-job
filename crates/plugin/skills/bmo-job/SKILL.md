---
name: bmo-job
description: How the bmo-job MCP tools of a job service's queue are called, with their required arguments and the next step after each refusal: reading the queue and an item, changing an item (approve, hold, drop, merge, reorder, switch its notices off), notes, reports, leases, questions and their replies, reviews and subscriptions.
---

# bmo-job

A job service keeps work as items in queues. It does no work itself: a holder takes an item with a lease, does the
work, reports on it and closes it. The `bmo-job` MCP server calls one service, one tool a route, as the caller its
token names; the deployment starts it, so never start or address it yourself.

## How a call answers

Every example below is one call of the tool it names, with its arguments as one JSON object. `<itemId>`,
`<questionId>` and the like are placeholders: read the real number from a reading first.

A call answers the route's JSON. An answer with `isError` true is a refusal; its text is the service's status,
`code` and sentence, and the sentence names what is wrong and, where there are any, the values to choose from.
Where the refusal names them, `whoMay` says who may do what was refused and `next` the step to take instead.
Never make the same call unchanged.

| `code` | What to do |
|---|---|
| `bad-request` | An argument is missing or of the wrong shape; the sentence names it. Fix it and call again. |
| `unauthorized` | The server's token is not accepted. Say the queue could not be reached. |
| `not-found` | Nothing has that key. Read the list again (`job_items`, `job_queues`) and use a number it shows. |
| `unknown-item` | A field names an item that does not exist. Read it with `job_item` and pass a real number. |
| `conflict` | The item's state does not allow the move, or another holder took it first. Read it with `job_item` and choose a move its state allows, or leave it. |
| `gone` | The lease or the subscription ended. Take a new one. |
| `queue-not-open` | The queue is paused or held. Leave the item; `job_queues` shows the queue's state. |
| `item-frozen` | A lease holds that field fixed; the sentence names the holder and the reason. Change the other fields only, or wait until the lease ends. |
| `steps-supervisor` | Only the caller that supervises the work rewrites a leased item's plan, and only ahead of the work. Add one step behind the plan, which any caller may, or leave the plan as it stands. |
| `label_value_unknown` | A label value is off its key's list. Pass one of the values the sentence lists. |
| `reason_required` | A hold or a notices switch-off needs a `reason`. Add one. |
| `reason_without_hold` | `reason` was given without a move to `held`. Drop it, or add `"state": "held"`. |
| `not-the-addressee` | This token may not settle or move that question. Leave it to its addressee. |
| `no-choices` | Every question needs two to four `choices`, each an option open to doubt; it is never a talk, an order or a request. Add them. |
| `no-recommendation` | A question moved to a person needs a `recommendation`. Add one. |
| `not-a-choice` | A reply's `choice` must be one of the question's choices word for word. Pass one. |

## Reading the queue

- `job_items`: items in queue order, filtered by `state` (one, or several comma-separated), `queueName`,
  `assigneeName`, `scope`, `label` (`key` or `key=value`), `ids`, `raisedBy` or words (`q`); `limit` default 50.
  Example: `job_items` with `{"state": "draft,open", "label": "series=release"}`.
- The order is `priority` from highest, then `position` from lowest, then `id`. An item filed with no priority
  takes 0.
- `job_item` with `{"itemId": <itemId>}`: one item whole: title, its `conversation`, `background` and `goal` (or
  the `brief` of an item raised before those were fields), `requesterName`, `labels`, state, lease, approvals.
- `job_work_order` with `{"itemId": <itemId>}`: its purpose, directive and steps; `not-found` means it has none.
  `job_tasks` with `{"itemId": <itemId>, "current": true}`: the tasks of the stage under way.
- `job_queues`: every queue, whether it is paused or held, and how many items are open and leased in it.

## States and moves

- `draft` waits for an approval; `open` waits for a lease; `leased` is a holder's; `held` is set aside; `done`,
  `dropped` and `merged` are final.
- An approval moves a draft to open, and `draft` withdraws it from an open or held item. A lease moves an open item to leased; giving it back or letting it run out
  moves it to open. `held` sets an open or leased item aside, and `open` takes it back. `done` closes a leased
  item. Any unfinished item can be dropped, or merged into another. A move the state does not allow answers
  `conflict` with the item's state.

## Changing an item

`job_item_update` is a merge patch: `itemId` and only the fields you change. A field left out stays; a nullable
field set to null is cleared. `labels` is the exception: it replaces the item's labels whole, so send every label
the item keeps.

- Approve a draft: `job_item_update` with `{"itemId": <itemId>, "approval": {}}`. The service records the approval under
  your token's caller; it opens the draft only where the deployment marks that caller as an approver.
- Withdraw an approval: `job_item_update` with `{"itemId": <itemId>, "state": "draft"}`. An open or held item goes back
  to draft and its approvals are taken off. A leased item is refused `conflict` naming the lease and its holder, with
  `next`: withdraw once the lease ends, or hold the item first and then withdraw.
- Hold, with the reason in the same change (a hold without one is refused `reason_required`):
  `job_item_update` with `{"itemId": <itemId>, "state": "held", "reason": "waits for the database move"}`. A standing lease
  ends. Open it again with `"state": "open"`.
- Drop: `"state": "dropped"`.
- Merge into another item: `job_item_update` with `{"itemId": <itemId>, "state": "merged", "mergedInto": <otherItemId>}`.
- Reorder: `priority` (higher first) or `position`. The service never renumbers the others.
- Switch the item's standing notices off with a reason: `job_item_update` with `{"itemId": <itemId>, "noticesOff":
  {"reason": "waits for the card upgrade"}}`; on again with `"noticesOff": null`. A switch-off without a reason is refused
  `reason_required`.
- Change title, brief (an item raised before the three texts), `assigneeName`, `requesterName`, `queueName` or
  `scope` the same way. A change naming `background`, `goal` or `conversation` is refused: those are a rewrite's,
  which keeps the words it takes out of the item. There is no tool for a rewrite: a harness reads an item, it does
  not rewrite one.
- Set or take off a few labels on one or many items without sending the rest: `job_items_relabel` with `{"ids":
  [<itemId>, <otherItemId>], "labels": {"model": "<model>", "follows": null}}`. A key given null is taken off; every other key
  stays. An item a lease holds fixed comes back under `refused` with why.

## Notes and reports

- `job_note_add` with `{"itemId": <itemId>, "text": "...", "actorName": "<your name>"}`: one more condition or a
  record on an item; `text` and `actorName` are required. A note is words beside the item: it widens no step of the
  plan the job runs in and writes no text of the item. `job_notes` with `{"itemId": <itemId>}` reads
  them; pass the last note's `id` as `after` and a `waitMs`
  to wait for the next.
- `job_report` with `{"itemId": <itemId>, "kind": "progress", "body": "...", "actorName": "<your name>"}`: how far
  the work has got. `kind`, `body` and `actorName` are required. `kind` is `progress`, `final` (the account of
