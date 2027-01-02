# The API

**Fixed at the release the commit is tagged with.** This document and the OpenAPI document generated beside it, `docs/openapi.json`, are
the service's contract; the version they carry is the repository's (README.md, "Version"). The common wire format, the path and method rules
and the error table are the bmo conventions bmo-chat keeps; this document states what the service holds and
serves on them, and repeats none of it.

The service is a todo kept as middleware, in the way Redis is one: it stores items, their notes, reports,
reviews, the queues the items wait in, leases on items, questions and their replies, goals the items are grouped under,
tags a person sorts their items by, subscriptions, and the values a label key may take, and serves them through this API and nothing else. It never
executes: it launches no process or run and registers nothing anywhere. It makes two kinds of call: a delivery to
the address a subscriber registered, and a question to the account service of whether a person holds a relation,
or a relation written there when a person's item is raised (Access). Who a member belongs to is opaque to it: `scope`,
`assigneeName`, `requesterName`, `holderName`, `askerName` and `actorName` are the caller's strings, and `labels`
the caller's metadata, none of which it reads but for four things: an item raised with a label the settings name
unattended opens at once (Items, "Unattended labels"), a label key a caller published a list of values for
takes only a value on that list (Label values), `goal`, with `goal-by` beside it, places an item under a
goal (Goals), and `tags` names the tags of an item (Tags).
The names it does not take from a body are the caller's the request's bearer names: who gave an approval
(Items, "Approvals"), who changed an item as its events tell it (Events), who held an item and who switched its
notices off (Items, "Held, and why" and "Notices switched off"), and who holds a lease (Leases).

## Access

- **Every route takes a bearer,** `/health` included: the shared token or the token of one of the callers the
  settings list (docs/settings.md), or a unit's key (below). A request with none is answered 401
  `unauthorized`, its `next` saying what to send as the bearer, and so is one whose bearer is no token of the
  settings where no key is taken; an empty token matches none.
- **The bearer names the caller.** A request with a caller's own token is that caller's, known to the service
  by the caller's name in the settings; one with a unit's key is that unit's, known by its namespace; a request
  with the shared token is no named caller's. A caller below called supervising, or marked so, is one the
  settings mark `supervises` or a unit that is a member of `job/role:supervisor`. Every route
  answers either alike but for seven readings of who the caller is: the kind of an approval it gives (Items,
  "Approvals"), the `changedBy` the events of an item it writes carry (Events), the `callerName` an item's
  `hold` and `noticesOff` keep and the `actorName` of the held report its hold writes (Items, "Held, and why"
  and "Notices switched off"), the `raisedBy` an item it raises takes from the lease it holds (Items, "Raised
  from an item"), whether it may settle a question put to the supervisor, ask a person, put a question to a
  person or take it back (Questions and replies, "The addressee"), and which moves of an item's close record it
  may make (Items, "Where its closes stand"), and the `setBy` of a new goal that names none (Goals).
- **A call is made for the unit that makes it or for a person.** A request carrying the header `Acting-Account`, a
  positive account id, is made for the person of that account; one without it is the caller's own, and a token of
  the settings lets it pass as it is. A header that is not a positive integer is answered 400 `bad-request`.
- **A bearer that is no token of the settings is a unit's key.** The service asks the account service whose key it
  is and whether that unit holds what the call needs (`POST /callers/check`); a key the account service does not
  know, or a unit that holds less, is answered 403 `forbidden`, and with no bearer at all 401 `unauthorized`. A
  unit holds `viewer` to read and `editor` to change, on the item, goal, tag or queue a call names, or the service
  as `job/service:root`; binding a scope's room (`PUT /scopes/{scope}/room`) needs `editor` on every item,
  `job/item:*`, and every other call on a scope is judged on the service; for a list or a raise that names no one
  item it holds them on every item, `job/item:*`, every goal, `job/goal:*`, every tag, `job/tag:*`, or every queue, `job/queue:*`; the health route needs `viewer` on
  `job/health:root`. A unit that names the person it acts for in `Acting-Account` needs `act_for` on that person,
  `job/user:*` for every person, and the person holds the
  relation, never the unit's own. A call whose key is not judged, the account service not answering, is
  answered 503 `access-unchecked`. The service's log says each request answered `access-unchecked`, a unit's or a
  person's, with its method, path and cause, and says a cause that continues once, until five minutes pass without it. A unit that is a member of `job/role:supervisor` speaks as the supervisor of the
  work in the changes it makes, as a caller marked `supervises` does. The caller's name is the unit's namespace.
  Standalone mode and a console mode that names no account service take no key.
- **A key taken is said.** The answer to a call let in under a key carries `Key-Taken: 1`, which tells the caller
  that a refusal in it is not of its key; so does the refusal of a person whose unit does act for them. A refusal of
  what the unit itself holds, a move or a question only a supervising caller may make among them, carries none.
- **The service's own design is declared as relations.** `relations.toml` at the root, compiled into the binary,
  lists the units that call the service, what each holds on which object and why; the service declares it whole to
  the account service under its own key, `env/identity/job.token` of the data root, as it starts, and again until
  the account service answers. A refusal is said once on the standard error and the service goes on. Every call the
  service makes to the account service carries that key.
- **The platform mode decides whether anything is judged.** The service reads it once as it starts from the data
  root's `env/platform-mode`, the bare word `standalone` or `console`; a file that is missing, unreadable, empty or
  names another word is console mode, said in one line as it starts. Each deployment writes the input's default,
  `console`, there before the flip where the file holds no word (the `platform-mode` deploy step), and leaves a word
  standing there as it is. In standalone mode no console stands: every
  relation a call for a person needs is held without asking the account service, the lists are not narrowed, and no
  relation is written, so an item raised then waits to have its owner written until the service starts in console
  mode. In console mode a call for a person reaches only what the account service answers as held, and with no
  account service named, a blank address or token, or no readable answer, it reaches nothing. Nothing else, the
  account service's settings among them, decides the mode.
- **What a person reaches is the account service's relations, and nothing the service keeps of its own.** Each
  item is the object `job/item:{itemId}`, each goal `job/goal:{goalId}`, each tag `job/tag:{tagId}`, each queue `job/queue:{queueName}`, and everything else the service
  holds the one object `job/service:root`. A call for a person needs `viewer` on what it touches to read and
  `editor` to change it: a call naming an item, or a question or lease of one, is judged on that item; a question
  of no item on the service; a call naming a goal, a tag or a queue on that one; and every other route on the service. Whoever
  governs the person holds those relations through the account service's own rules, and the service adds none. A call lacking the relation is answered 403 `forbidden`, `whoMay` naming who holds it and
  `next` the step; a call the account service cannot be asked about is answered 503 `access-unchecked`, and
  changes nothing.
- **A goal of an account belongs to that person.** The service writes them as the goal's `owner` before the goal is
  kept, and one whose owner the account service does not write is not kept. A scope's goal is written no relation:
  whoever may reach it is the unit's that holds the scope to judge. A person sets a goal in their own list, and in
  another account's or a scope's only with `editor` on the service.
- **A tag belongs to its account's person,** written as its `owner` before the tag is kept, as an account's goal
  is. A person makes a tag in their own list, and in another account's only with `editor` on the service.
  `GET /tags` for a person answers only the tags they hold `viewer` on.
- **The lists hold what the person views.** `GET /goals` for a person answers only the goals the person holds
  `viewer` on, each listing only the items they view. `GET /items`, `GET /ended-items` and `GET /questions` for a person answer only the items,
  and the questions of the items, the person holds `viewer` on, and `GET /queues` only the queues they hold
  `viewer` on; `GET /items?open=1` needs `viewer` on the service; `PATCH /items` changes each item the person holds `editor` on and refuses the rest as `forbidden`.
  `POST /goal-moves` moves in the same way, and `GET /unsorted-items` answers only the items the person views.
- **An item belongs to the account its work is for.** `account` is fixed when it is raised: the raise's own
  `account`, else the person the call is made for, else the account of the item it is raised from, else none,
  the platform's own work. The service writes that person as the item's `owner` in the account service before the
  raise is kept, so a raise the account service refuses keeps nothing; an item with no account is owned by
  `system:root`, written as the account service answers, and the raise is kept meanwhile. A person raising for an account not
  their own needs `editor` on the service, and a raise from an item needs `viewer` on that item. An item kept
  before items carried an account took the account its own record names (docs/schema.md, version 17), and the
  service writes those owners to the account service in the background, again until each is written; one with no
  such trace is the platform's own, owned by `system:root`. Where the account service answers that an item's
  account does not exist, the item keeps that account number and no owner relation is written for it: the service
  says so once and does not try again.
- **A refusal or failure is one body:** `code`, the code a machine reads, and `error`, one English sentence;
  where the refusal has them to say, `whoMay`, who may do what was refused, and `next`, the step the caller
  takes instead, each left out where there is none. This is the application SDK's refusal shape, and what a
  caller may not do is refused in it, never answered as not found.
- **A method and path no route answers** is answered 404 `no-route`.
- **A body or query not of the route's shape** is answered 400 `bad-request`, the sentence naming what is
  wrong.

## Lists

- **A list is a page,** `{"items": [...], "more": boolean}`, read with `after` and `limit`.
- **`limit`** is 50 where it is left out and at most 500; a larger one is taken as 500.
- **`after`** is the key of the last member the caller read, and the page continues past it in the list's own
  order. Items are in queue order, queues by name (their `after` is a name), label
  values by key (their `after` is a key), and every other list in key order, oldest first. An item key
  that names nothing in its list is answered 400 `bad-request`.
- **A filter taking several values** takes them comma-separated (`state=open,leased`).

## Waiting for an answer

`GET /items/{itemId}/notes`, `GET /questions/{questionId}/replies` and `POST /leases` take `waitMs`. Where
nothing past the cursor stands yet, or nothing waits to be leased, the answer is held open until something
does or `waitMs` runs out, and then given as it stands then. `waitMs` is at most 60 000; a larger one is
taken as 60 000.

## Items

An item is one piece of work: a title, the three texts of its own, the queue it waits in and its place there, who
asked for it and who is to take it, the caller's scope and labels, its approvals and its state.

| Field | Holds |
|---|---|
| `id` | The item's key |
| `title` | What the work is, in one line, as the caller wrote it |
| `conversation`, `background`, `goal` | The item's three texts (below): the words it was asked in, what stands around the work, and what the work is to reach |
| `brief` | The one text of an item raised before the three were fields, kept and answered as it was written; empty on an item raised after |
| `state` | One of `draft`, `open`, `leased`, `held`, `done`, `dropped`, `merged` |
| `queueName` | The queue it waits in |
| `priority`, `position` | Its place in the queue (below) |
| `assigneeName` | Who alone may lease it, or null for anyone |
| `requesterName` | Who asked for it, or null |
| `scope`, `labels` | The caller's opaque scope, or null, and its metadata |
| `roomId` | The room its scope is bound to, or null (Scopes); read with the item and never written with it |
| `approvals` | Each approval given, `kind`, `callerName`, `account` where it was a person's, and `at`, oldest first (below) |
| `rejections` | How many times its work was sent back: the `rejection` entries of its review (Reviews), read and never written |
| `closeRecord` | Where its closes stand, one entry per repository its work was closed in, in the order the change was merged (below); `[]` while nothing of it is merged or permitted |
| `mergedInto` | The item a merged item was folded into, or null |
| `raisedBy` | The item it was raised from, or null (below) |
| `account` | The account whose person the work is for, fixed when it is raised, or null for the platform's own work (Access) |
| `leaseId` | The lease standing on it, or null |
| `hold` | Why it is held, while it is: `reason`, `callerName`, `at` and `waitsFor`, or null (below) |
| `noticesOff` | Why notices of it are switched off, while they are: `reason`, `callerName` and `at`, or null (below) |
| `createdAt`, `changedAt`, `endedAt` | When it was raised, last changed, and reached `done`, `dropped` or `merged` |

### Its place in a queue

- **A queue's order is `priority` from lowest, then `position` from lowest, then `id`.** A `priority` is any
  whole number, a negative one included: -5 comes before 0, and 0 before 3. An item raised with no `priority`
  takes 0; its `position` is one past the highest in its queue, so it goes last among its priority.
- **A caller moves an item** by changing either number. The service never renumbers other items.
- **`GET /items` answers in this order,** across queues where no queue is named, and `after` continues past
  the named item's place in it.

### Approvals

- **An approval is given by a change carrying `approval`,** which holds at most `at`, the time it was given,
  the time of the change where left out. An `actorName` in it is read and has no effect.
- **Who gave it is the caller the request's bearer names** (Access), recorded as `callerName`; an approval
  given with the shared token, or recorded with no caller, has `callerName` null. The person the call was made
  for is recorded as `account`, left out where it was the platform's.
- **Its `kind` is fixed when it is given,** by whom the call is made for: `approval` where it is made for a
  person, who holds `editor` on the item since the call reached it (Access), and `recommendation` where it is the
  platform's.
- **Only an approval of the kind `approval` opens a draft.** A recommendation is recorded beside the others
  and moves nothing: the item stays a draft until a person's approval reaches it.
- **An approval the store holds with no kind** reads as `approval` with `callerName` null.
- **An approval is withdrawn by a change carrying `state: "draft"`** on an item `open` or `held`: the item goes
  back to `draft`, every approval of the kind `approval` is taken off `approvals`, the recommendations stay, and a
  hold it stood under is cleared. It waits for a person's approval again, as any draft does, whatever labels
  it carries. The change is told as `item.changed` with `previousState` and `changedBy` (Events), which say whose
  withdrawal it was. Any caller may withdraw, as
  any may hold or drop.
- **A withdrawal is refused where nothing approved stands to withdraw or the work has started:** on a `draft`, 409
  `conflict`; on a `leased` item, 409 `conflict` naming the lease and its holder, with `next` saying how (While
  leased); on an item `done`, `dropped` or `merged`, 409 `conflict`; and in a change that also carries `approval`,
  400 `bad-request`.

### Unattended labels

- **An item raised with an unattended label opens at once.** The settings name the labels whose items need no
  approval (docs/settings.md, `[unattended]`). An item `POST /items` raises with one of them in its `labels` is
  raised `open` rather than `draft`, with no approval recorded; a label named there is `key=value`, held where the
  item's labels hold that key at that value, as the `label` filter reads that shape.
- **It carries a note saying so,** written as it is raised under the actor name `bmo-job`, with the label
  `opened` at `unattended`: that the item opened by itself, the label it matched and the setting that names it.
  The note is told as `note.created` after the item's `item.created`.
- **Only the raise reads them.** Labels a later change gives a draft open nothing; that draft waits for a
  person's approval as any other does.

### Opened on its owner's word

- **An item a person raises for their own account opens at once.** The raise is that person's approval: the item
  is raised `open` with one approval of the kind `approval`, recorded with the caller's name and the person's
  `account`.
- **It carries a note saying so,** written under the actor name `bmo-job` with the label `opened` at `owner`, told
  as `note.created` after the item's `item.created`. A raise for the platform, or for an account other than the
  caller's person, opens only by an unattended label or a later approval.

### Raised from an item

- **`raisedBy` is the item an item was raised from.** `POST /items` takes it as the key of a standing item; one
  naming no item is answered 422 `unknown-item`. It is fixed when the item is raised: a change carrying it is
  answered 400 `bad-request`. Every read answers it, null where there is none.
- **A raise with none takes it from the caller's lease.** Where `POST /items` carries no `raisedBy` and the
  caller the request's bearer names holds exactly one standing lease (Leases), the item is raised with that
  lease's item as its `raisedBy`: a holder filing a follow-up out of the item it holds names that item without
  saying so. A caller holding no lease or several, and a request with the shared token, raise it with none.
- **A label is not it.** A label naming an item, such as `raised-by`, is the caller's metadata like any other;
  `raisedBy` is what a reader of the item reads.

### Its three texts

- **An item's own words are three.** Its `conversation` is the words it was asked in, copied as they were said;
  its `background` is what stands around the work; its `goal` is what the work is to reach.
- **Beside them it may hold what was found:** its `found` is what whoever raised it found of the work before
  raising it, as far as they looked — a fault's cause, the place, what it was checked against — so the work
  starts from it rather than finding it again. It is raised and rewritten as the background is, read with the
  item, and null where nothing was found.
- **A conversation entry is one message said:** `messageId`, the number the room gives it, or null where the filer
  names none; `speakerName`, who wrote it; `at`, when it was said, the time of the write where the filer names
  none; and `text`, the words. The entries stand in the order they were given. The service keeps a `messageId` as
  the filer's data and applies none: no room move reads it (the bmo-receiver port), and it reaches no judgement.
- **The three are in the language the asker used,** kept exactly as written, like every other text here, and read
  by nobody for their words. Whoever hands them to a worker renders them in the worker's language, and whoever
  shows them to a person shows them as they stand.
- **Only a rewrite changes them, and it is one act.** `POST /items/{itemId}/rewrites` takes `actorName` and any of
  `background`, `goal`, `found`, `conversation` (the pieces this instruction adds, each an entry, in the order
  they were said) and `removing` (the entries it takes out):
  - a background, a goal or a found given stands as the item's, and may not be blank; one left out stands where
    it stood, and none is ever cleared.
  - each of `removing` is `{messageId, at?}` and takes out of the conversation that stood every entry with that
    number, said at `at` where it is named. A number or an `at` no entry carries is answered 400 `bad-request`, and
    so is a number without `at` that entries of different times carry, the answer naming each one's speaker and
    `at`. An entry whose `messageId` is null cannot be named. A refused rewrite changes nothing.
  - the pieces given stand behind what is left of the conversation.
  - where a background, a goal or a found stood and this rewrite writes other words, those words, as they stood,
    become one row of the item's rewrites with `actorName` and the time. A rewrite that changes the conversation alone,
    or writes the same words again, supersedes nothing and writes no row.
  - a request naming none of `background`, `goal`, `found`, `conversation` and `removing` is answered 400
    `bad-request`.
  - a rewrite of a `done`, `dropped` or `merged` item is answered 409 `conflict`: an ended item says what it says.
- **A rewrite stops nothing and says so.** Its answer carries `runningWork: run-to-end` where the item stood
  leased before it, as a change of the item does (While leased): the words reach the item, and the stage under
  way runs to its end. The stop's own road is where that stage is taken down, which
  is what the words make necessary when they make the stage under way wrong and not before.
- **The rewrites answer on their own route and nowhere else.** `GET /items/{itemId}/rewrites` answers them, oldest
  first, each `id`, `itemId`, `background`, `goal`, `found`, `actorName` and `at`. No read a job is launched from answers
  them: not the item, not its page, not `item.changed`, and not a `waitMs` read of any of them. They are the
  record of how an item came to say what it says, for whoever reads it, and are never words told a worker. The
  entries `removing` takes out are kept nowhere.
- **No lease holds any of the three fixed.** `frozen` takes `title`, `brief`, `queueName`, `priority`, `position`,
  `assigneeName`, `requesterName` and `scope` and no other field (Leases), so a goal is rewritten freely while the
  item's work runs on it.
- **An item with no `goal` is one raised before these were fields.** Its `brief` is its text and stands as
  written; `PATCH /items/{itemId}` still changes it, which is how whoever operates the queue mends an old row.
  Nothing writes a `brief`: a raise that names one is answered 400 `bad-request`, the refusal naming the `goal`
  those words belong in, its `next` doing so too where the raise named a goal beside it. `PATCH /items/{itemId}`
  naming `background`, `goal` or `conversation` is answered 400 `bad-request`, its `next` saying to rewrite the
  item.

### Where it was asked

The labels `asked-in` and `asked-messages` record where an item was asked, and `asked-by` who asked for it. A raise
sets them, and they stay as the item was raised.

- A change that adds one, or gives it another value, is answered 422 `record-kept`, `whoMay` `nobody`, and nothing
  is written.
- A replacement of the labels by `PATCH /items/{itemId}` that leaves one out keeps it.
- A null on one the item carries, in `PATCH /items`, refuses that item with the same code; the other items change.

### Held, and why

- **A move to `held` carries its reason.** A change whose `state` moves the item to `held` carries `reason`, a
  sentence that is not blank; one without is answered 400 `reason_required`. A `reason` on a change that does
  not move the item to `held`, one on an item already held among them, is answered 400 `reason_without_hold`.
- **The item keeps it as `hold`:** `reason` as it was given, `callerName`, the caller the request's bearer names
  (Access), null for the shared token, and `at`, the time of the change. Any move out of `held` clears it, and
  `hold` is null on every item that is not held. An item held with no reason kept, such as one held before the
  service kept reasons, reads `hold` null while it stays held.
- **The same change writes the held report.** The move writes a report of the kind `held` whose `body` is the
  reason (Reports), its `actorName` the caller the bearer names, or `bmo-job` for the shared token, which names
  none. The report is told as `report.created` before the item's `item.changed`.

### A hold given on a direct instruction

- **A hold may be marked as given on a direct instruction.** A change that moves an item to `held`, or a change of
  an item standing held that keeps its `hold`, may carry `heldByOwner`. A `heldByOwner` on any other change is
  answered 400 `bad-request`, so is one on an item held with no reason kept.
- **The mark is the label `held-by-owner`, its value `hold.at` in epoch milliseconds, as text.** The service alone
  writes it: `true` on a move to held writes it, `true` on an item standing held writes it with the moment its
  hold already has, `false` takes it off, and a move to held that says nothing or says `false` carries none. A
  change of an item that stays held and says nothing keeps the mark it stands on, whatever labels it replaces or
  merges. A mark carried in `labels` is overwritten by this rule.
- **The mark falls off with the hold:** an item in any state but `held` carries none.

### What a hold waits for

- **A hold may wait on other items.** A change that moves an item to `held`, or a change of an item standing held,
  may carry `waitsFor`, a list of `{"item", "until"}`: the item waited on and the moment of it, `done` (the item
  moves to `done`) or `live` (the item is `done` and its close record is empty, so nothing of its work waits to go
  live). On an item standing held it replaces what the hold waited for, and an empty list waits on no item. A
  `waitsFor` on any other change is answered 400 `bad-request`; one naming the item itself, or an item twice, 400
  `bad-request`; one naming no item 422 `unknown-item`; and one whose moment has come already, or can no longer
  come, 409 `conflict`, its `next` saying to go on with the work or wait on what still stands.
- **The hold keeps each wait** under `hold.waitsFor`: `item`, `until`, and `outcome` and `endedAt` once it ends,
  null before. `met` is the moment reached; `unreachable` is the item ended `dropped` or `merged`, so the moment
  will never come. A move out of `held` clears the hold and its waits with it.
- **A wait ends in the change that brings its moment,** in the same transaction: the move of the waited item to
  `done`, `dropped` or `merged`, and the move of its closes that takes the last entry off its record. No pass
  looks for it. Each held item a change ends a wait of is told as `item.changed`, `changedBy` `bmo-job`, and one
  whose every wait has now ended is told as `item.wait-ended` beside it, its data the same: that event is the
  moment its holder goes on, and the service moves nothing of the held item itself.

### Notices switched off

- **A caller may switch notices of an item off,** with a change carrying `noticesOff`, `{"reason"}`: the item
  keeps it as `noticesOff`, `reason` as given, `callerName`, the caller the request's bearer names, null for the
  shared token, and `at`, the time of the change. A blank reason is answered 400 `reason_required`. A change
  carrying it again replaces it; one carrying `noticesOff` null switches notices back on, and `noticesOff` reads
  null.
- **What a notice is, and which notices a switch-off holds back, is the caller's to decide.** The service keeps
  the switch and its reason, answers them on every read and event of the item, and sends no notice itself.

### Where its closes stand

An item's `closeRecord` is what of its work stands merged and what stands permitted to merge. It is one entry
per repository, in the order the change was merged, and each
entry is `repository`, `phase` and `commit`. `repository` is null for an item closed in one repository
that names none; every close of several names each of its own. A repository is named with or without a leading
`bmo-`, and the two names are one repository: a move under either finds its one entry and leaves it standing
under the name the move gave it. An empty record says nothing of the item's work is merged, or permitted, or
waiting to go live.

- **The phases are three, and each says a fact:** `open` is the commit an examination passed, which the review
  has permitted to merge; `testing` is a close under way with its checks; `waiting-batch` is a commit that
  stands on the repository's main and waits for that repository's batch deployment. Where a commit goes live at
  the merge, because nothing deploys its repository in a batch, the close ends with no entry for it: the record
  holds only what still waits.
- **A phase is reached only from the one before it.** `waiting-batch` is therefore reached only through `open`,
  and the record itself is the proof that what merged was examined: a repository with no permission has no route
  to a main branch. `open` and `testing` stand at the permitted commit; `waiting-batch` stands at the commit that
  landed, which is the permitted one rebased onto whatever main took in the meantime. What the close holds the
  record against before it fetches, rebases or checks anything (docs/cli.md, 「`bmo-job job close`」) is the work
  the examination passed, read the one way git gives either side: the head is permitted where it is the permitted
  commit, or where the changes it carries over the main it lands on are the changes that commit carried over the
  main it stood on, which is what a clean rebase onto a main that has moved on leaves. The judgement is made at
  `open` and at `testing` alike, so an entry left `testing` by a close that died gives no leave to merge work
  written after the examination. An entry moves back to `open` when a close gives up before it merges, at the
  commit it came from; work written after an examination is permitted afresh only by the caller that examines it.
- **What a caller may move is read from who the bearer names** (Access), and the record is the only place the
  service judges a merge:
  - **a caller the settings mark as supervising** moves an entry as it likes. It is the caller that examines
    the work, so it is the one that permits a merge, and a close it makes itself — a supervisor's or a person's
    own hand — needs no permission and stands at `waiting-batch` at once, exactly as a hand close always did;
  - **the shared token and every caller the settings leave unmarked**, which is what a job's own run carries,
    may move an entry only along the phases: into `testing` from `open`, into `waiting-batch` from `open` or
    `testing`, back to `open` from `testing` when it gives up, and to no entry from `open` or `testing`. It is
    never given `open`, and never takes a `waiting-batch` entry back. So nothing a job wrote reaches a main
    branch except what somebody permitted first, whatever the job's own plan says.
- **A move the phases do not allow is refused before anything is written,** its sentence saying which phase the
  entry stands at and what the wait is for, and its `next` the step that unwinds it: the examination of what is
  new, or the watch that reads what stands live. `409 close-ordered` is the code for a move out of order,
  `403 close-supervisor` for a move only a supervising caller may make, and `400 bad-request` for a phase that
  names no commit.
- **The order of the record is the order of the merge, not of the deployment.** The entries one call names stand in
  that call's order, and every entry the call left alone keeps its place after them, so a close of several checkouts
  leaves its base library's entry ahead of what builds against it. What is deployed first is the item's label
  `deploy-order` (docs/cli.md, 「The item's verbs」), which the service does not read.
- **Nothing else writes the record.** It is not a label, so a lease freezes none of it and an item's change
  never carries it: `PATCH /items/{itemId}` neither takes nor clears it, and a change of `labels` says nothing
  of a close.

| Method and path | Does |
|---|---|
| `GET /items/{itemId}/closes` | The item's record as it stands, in its order |
| `POST /items/{itemId}/closes` | Moves each repository's close as the body says: `closes`, one entry per repository, each `repository`, `phase` (`open`, `testing`, `waiting-batch`, or null to take the entry back) and `commit`, in the order of the merge. Each move is judged against where that repository stands and against who the caller is, and one move refused refuses the call whole with nothing written. Answers 200 and the record as it now stands |

### While leased

An item a lease stands on keeps what its holder took it with until that lease ends.

- **It stays in its queue.** A change moving a leased item to another queue is answered 409 `conflict`.
- **Its approval stands.** A withdrawal (Approvals) is answered 409 `conflict`, the sentence naming the lease and
  its holder, and `next` saying the way on: withdraw once the lease has ended, given back or run out; to withdraw
  now, hold the item (state held with a reason), which ends the lease while the work it stood for runs to its end,
  then withdraw from `held`.
- **What the lease holds fixed stays as it stood.** A lease may hold fixed some of its item's fields and the
  values of some of its label keys (Leases, `frozen`): what its holder read to start the work it holds the
  item for. A change that would give one of them another value, a label key added, removed or given another
  value among them, is answered 409 `item-frozen`, the sentence naming the item, the lease and its holder,
  what the change would have touched, and the reason the holder gave, and `next` saying how to change it once
  the lease ends or now. A change giving them the values they
  hold already is no change to them and goes through, and the rest of the item changes as any other's.
- **The check reads the lease as it stood before the change,** so a change that also moves the item and ends
  its lease is refused alike: what is held fixed is given another value only once the lease has ended, by the
  holder giving it back or by a change of its own.
- **A change says what it does to the work the lease stands for.** The work runs on its holder's side, and a
  change of the item, a move to `held`, `dropped` or `merged` that ends its lease among them, never stops it:
  the holder's run goes on to its end and the change holds from the item's next lease. So the answer to a
  change of an item that stood leased before it carries `runningWork`, `run-to-end`, unless the change is the
  move to `done` that closes that work; an item that stood unleased is answered without it. `runningWork` is one
  of `run-to-end`, `graceful-resume` and `stop`, the three branches a change may take for running work, and is
  never read back on a later read of the item.

### States and moves

| From | To | By |
|---|---|---|
| `draft` | `open` | an approval of the kind `approval`: a change carrying `approval` made for a person, with or without `state: "open"` |
| `open`, `held` | `draft` | `state: "draft"`, the approval withdrawn (Approvals) |
| `open` | `leased` | a lease, `POST /leases`, and by nothing else |
| `leased` | `open` | the lease given back or run out |
| `open`, `leased` | `held` | `state: "held"` with `reason` (above); a lease standing on the item ends |
| `held` | `open` | `state: "open"` |
| `leased` | `done` | `state: "done"`; the lease ends |
| any but `done`, `dropped`, `merged` | `dropped` | `state: "dropped"`; a standing lease ends |
| any but `done`, `dropped`, `merged` | `merged` | `state: "merged"` with `mergedInto`; a standing lease ends |

A move not in the table is answered 409 `conflict`, among them `state: "open"` on a draft with no approval of the
kind `approval`, a recommendation in the same change included, and `state: "done"` on an item no final report
stands on: a finished item always carries the report of how it finished, written before it closes. `done`,
`dropped` and `merged` are final. A merge
names a standing item other than itself, neither dropped nor merged; one naming no item is answered 422
`unknown-item`, and one naming an item that cannot take it 409 `conflict`. An approval or a recommendation given
to an item past `draft` is recorded beside the others and moves nothing.

### Its waiting reason

- **An item standing in the queue carries its reason for waiting.** The reason stands on the item under the
  `wait-reason` label, one code each; a screen words the code in its own language, and the service answers the
  label's words as they stand and never rewrites them. An item in the queue is never left without one.
- **The event that puts an item in the queue keeps its reason on it, in that same change.** A raise that opens
  the item, by its unattended label or by the owner's own word, keeps `raised`; a draft opened by an approval
  writes `approved`, and a hold taken off writes `hold-released`, each over the reason an earlier event left
  where the change carries no reason of its own; a lease given back writes `lease-released`, and a lease run
  out writes `lease-expired` — the
  reason a job's end wrote before the lease ended, `close-wait` or `job-stopped`, stands as it was written,
  and every other reason gives way to the lease's end. A change carrying its own `wait-reason` keeps the
  reason it carries. The queue's other writers keep their codes under the same label beside these: agency
  writes `close-wait` and `job-stopped` at a job's end, and the console writes `hold-released` at its release.
- **The waiting reason of an item standing in the queue survives a change of its labels.** A change that
  replaces the item's labels and names no `wait-reason` keeps the reason the item stands on. A merge of
  several items' labels that takes the reason off an item standing in the queue, given null or given blank,
  is answered 400 `reason_required` for that item, as its `refused` entry. `queued` is the reason the
  service's migration to schema version 18 put on every item standing in the queue without one when the
  service moved to this version.

### The ended items

`GET /ended-items` answers the items `done`, `dropped` and `merged`, narrowed by `queueName`, `label` (as
`GET /items` reads it) and `serviceScoped` (`false` leaves out every item whose scope is written `<service>:<id>`).

| Field | Holds |
|---|---|
| `done` | The items `done`, and the merged items whose carrier is `done`, is `dropped` or cannot be followed |
| `dropped` | The items `dropped` |
| `carried` | The merged items whose carrier has not ended, all of them, in queue order |

- **A merged item's carrier** is the first item along its merges that is not merged itself. It is followed
  wherever it stands, in another queue or outside the filters.
- **`done` and `dropped` are each `items`, highest number first, and `under`,** how many the list holds under each
  group, folded ones counted.
- **`groups` names the groups there are, comma-separated,** and `by` the label key whose value names an item's
  group. A value that is none of them, and an item without the label, counts under `""`. `open` names the groups
  unfolded, an empty part naming `""` (`open=` is `""` alone); left out, every group is folded. With no `groups`,
  the list is one group, `""`, which is open.
- **Each unfolded group answers its `limit` highest items,** 50 where left out and at most 500. An item `keep`
  names, comma-separated, is answered among `done` whatever its group and place, where the filters pick it.
- **A person who holds `viewer` on every item, `job/item:*`, is answered as the query picks.** Any other is
  answered, and counted, only the items they view.

### Routes

| Method and path | Does |
|---|---|
| `GET /items` | Items in queue order, filtered by `state`, `queueName`, `assigneeName`, `scope`, `label` (a key, or `key=value`), `ids`, `raisedBy` (the items raised from that item), `mergedInto` (item numbers, comma-separated: the items merged into any one of them), `close` (the phases an entry of the record may stand at, comma-separated: `open`, `testing`, `waiting-batch` — an item is listed where any one of its entries stands at any one of them) and `q` (words found in the title, the brief or the goal, in any case) |
| `GET /ended-items` | The items `done`, `dropped` and `merged` (The ended items, below) |
| `POST /items` | Raises an item as a `draft`, or `open` where it carries an unattended label or is raised on its owner's word (above): `title`, `goal` and `queueName` required, `background`, `found`, `conversation`, `priority`, `assigneeName`, `requesterName`, `scope`, `labels`, `raisedBy` and `account` optional, `raisedBy` taken from the caller's one standing lease where it is left out (above). A raise naming `brief` is answered 400 `bad-request`, `next` saying to name those words as `goal` (Its three texts, above). A `raisedBy` naming no item is answered 422 `unknown-item`, a label value off its key's list 422 `label_value_unknown` (Label values), and a tag the account's list does not hold 422 `unknown-tag` (Tags). Answers 201 and the item |
| `GET /items/{itemId}` | One item, its three texts whole and its rewrites nowhere |
| `PATCH /items` | Changes the labels of several items at once, `ids` (1 to 200 item numbers) and `labels`, a merge of label keys: a key given a value is set to it, a key given null is taken off, and every other key stands. Each item changes as `PATCH /items/{itemId}` changing its labels alone would, a leased one as "While leased" says, and one refused does not hold back the rest. Answers 200 with `changed`, the items as they now stand, and `refused`, each `itemId`, `code`, `error` and, where it has them, `whoMay` and `next`, as that item's own change would have been refused. A null on `asked-in` or `asked-messages` an item carries refuses that item (Where it was asked) |
| `PATCH /items/{itemId}` | Changes an item as a merge patch: `state` (`draft` withdraws its approval, above), `approval` (`at`, which is the time of the change where left out; the caller is the token's), `mergedInto`, `title`, `brief` (an old row's text, above), `queueName`, `priority`, `position`, `assigneeName`, `requesterName`, `scope`, `labels`, `reason` (with a move to `held`, above), `noticesOff` (above). A nullable field set to null is cleared. A change naming `background`, `goal` or `conversation` is answered 400 `bad-request`, `next` saying to rewrite the item (Its three texts, above). A label value new or changed off its key's list is answered 422 `label_value_unknown` (Label values), and a tag newly put on the item that its account's list does not hold 422 `unknown-tag` (Tags). A leased item changes as "While leased" (above) says. `asked-in` and `asked-messages` stay as the item was raised (Where it was asked, above) |
| `POST /items/{itemId}/rewrites` | Rewrites the item's own words in one act (Its three texts, above): `actorName` required, `background`, `goal`, `found`, `conversation` (the pieces added) and `removing` (the entries taken out) each optional, and at least one of those five required. The words it supersedes become one rewrite row, never answered again on the item. Answers 200 and the item as it now stands |
| `GET /items/{itemId}/rewrites` | The item's rewrites, oldest first: each `id`, `itemId`, `background`, `goal`, `found`, `actorName` and `at`. `waitMs` waits for one |

A queue comes to stand with the first item raised or moved into it. A queue name is 1 to 64 letters, digits,
dots, underscores and hyphens.

### Closed, never deleted

- **An item is never deleted.** It is closed, `dropped`, `done` or `merged` (above), and every read answers it from
  then on, with its notes, reports and review. `DELETE /items/{itemId}` is answered 422 `record-kept`,
  `whoMay` `nobody`, its `next` saying that whoever ordered the item closes it with a move to `dropped` instead.
- **A record its writer cannot take back stays as written.** A report (Reports), a review entry (Reviews) and an
  event (Events) are written once, by the one doing the work, by whoever examines it or by the service itself, and
  nobody may change or delete one: a `PATCH`, `PUT` or `DELETE` of `/items/{itemId}/reports/{reportId}`,
  `/items/{itemId}/reviews/{reviewId}` or `/events/{eventId}` is answered 422 `record-kept`, the sentence saying so,
  `whoMay` `nobody`, and `next` the step instead, a new report or a new entry that says what changed.
- **These routes are not in the OpenAPI document, and the clients make no call of them:** they answer a call no
  caller is given to make. The clients' codes carry `record-kept`, so a caller that makes one reads the refusal.
- **The record of where an item was asked stays as raised** (Where it was asked, above): a change to it is
  answered 422 `record-kept` too.
- **Letting a scope go is the one road by which an item leaves the store** (Scopes).

## Label values

A caller may publish, for a label key, the values that key may take; the service then takes on an item only a
value of that key that stands on the list. A list is `key`, `values` and `changedAt`.

- **The list is kept as given, tidied:** each value trimmed, a blank one dropped, each kept once, in sorted order.
  A list with no values takes no value of its key. A blank key is answered 400 `bad-request`.
- **What is checked:** on `POST /items`, every label whose key has a list and whose value is not blank; on
  `PATCH /items/{itemId}` with `labels`, only such a label whose value is new or differs from the one the item
  carries. The value, trimmed, must stand on the key's list; otherwise the change is answered 422
  `label_value_unknown`, the sentence naming the key, the value and the values on the list, for the first such
  label in key order, and nothing is written.
- **What is not:** a key with no list, a blank value, and a value the item already carried unchanged, so an item
  raised before a list was published, or before a value left it, stays changeable in every other way. A list
  published or changed later checks nothing already stored.

| Method and path | Does |
|---|---|
| `GET /label-values` | Every list, in key order, past `after`, a key |
| `GET /label-values/{key}` | One list. None for the key is answered 404 `not-found` |
| `PUT /label-values/{key}` | Replaces the key's list whole, or makes it: `values` required. Answers 200 and the list |
| `DELETE /label-values/{key}` | Removes the key's list; the key is checked no more. None for the key is answered 404 `not-found`. Answers 204 |

## Goals

A goal groups items and is the unit of one version. It stands in one list, a scope's or an account's. An item
belongs to its scope's list where the scope is written `<service>:<id>`, else to its account's list, and stands
under a goal of that list by naming the goal's `id` in its `goal` label.

| Field | What it is |
|---|---|
| `id` | Its key, text |
| `scope`, `account` | The list it stands in: one of the two is set |
| `title`, `why` | 1 to 200 characters, and at most 1000, runs of space made one |
| `dueAt` | When it is due, or null |
| `state` | `planned`, as a new goal stands, `active` or `done` |
| `position` | Its place in the list, from lowest |
| `repositories` | The repositories it concerns; empty means all of them |
| `setBy`, `setAt`, `changedAt` | Who set it, as the caller named them, and when it was set and last changed |
| `progress` | `done`, its items `done`, over `total`, its items neither `dropped` nor `merged` |
| `items` | With `items=true`, each item of the list naming it: `id`, `title`, `state` and `labels` |

| Method and path | Does |
|---|---|
| `GET /goals` | The goals `scope`, `account`, `state` pick out, in `position` order, all in one page |
| `POST /goals` | Sets a goal. Where the call is made for a person and names neither `scope` nor `account`, it joins that person's list. `position` left out is the place after the list's last, and `setBy` the caller's name |
| `GET /goals/{goalId}` | One goal |
| `PATCH /goals/{goalId}` | Changes `title`, `why`, `dueAt` (null takes it off), `state`, `position` or `repositories` (the whole choice) |
| `PUT /goals/{goalId}` | Writes a goal whole under the id and times given, as one carried over from elsewhere. The same one written again changes nothing and tells nothing; an id standing in another list is answered 409 `conflict`. A call made for a person is answered 403 `forbidden` |
| `DELETE /goals/{goalId}` | Deletes it. Its items keep their label and stand on their own |
| `POST /goal-moves` | Moves 1 to 200 items (`ids`, each once) to `goal`: a goal's id, `none` for items that fit no goal, or null to take them off; a request leaving `goal` out is answered 400 `bad-request`. Answers 200 with `changed` and `refused`, each item judged by itself |
| `GET /unsorted-items` | The unsorted items of one list, `scope` or `account` (the person's own where a call made for one names neither), narrowed by `state` (comma-separated): each `id`, `title`, `state` and `assigneeName` |

### What may stand under a goal

A `goal` label newly set or changed, by a raise or a change, is judged in this order:

- the goal stands in the item's own list, else 422 `unknown-goal`;
- a goal that chose repositories covers the item's `assigneeName` and each one of its `repositories` label
  (comma-separated), else 422 `not-in-goal`;
- a `done` goal takes no item still to end, else 422 `goal-done`.

`none`, a label left as it was, and an item whose list holds no goal are not judged.

### Follow-ups

An item raised from another (Items, "Raised from an item") and naming no goal takes that item's goal, as it is
raised and whenever the other is put under a goal, and hands it to its own follow-ups in turn. It takes none
where it may not stand under that goal, the goal is `done`, it is `dropped` or `merged`, a person placed it, or
its lease holds the label fixed. One that `POST /goal-moves` names beside the other is left to its own move.

### A person's placing

`goal-by` set to `person` says a person decided where the item stands. A move made with `byPerson` true writes it,
any other move takes it off and is refused as 409 `placed-by-person` where it stands. The placing holds while the
goal it names stays in the list, and where it names none.

### Unsorted items

An item is unsorted where it names no goal or one its list does not hold, or has not ended and was raised after
its `done` goal was last changed. A `dropped` or `merged` item, one labelled `none` and one a person placed are
not.

## Tags

A tag is a mark a person keeps to sort their items by. Each stands in one account's list; a scope's tags are the
unit's that holds the scope.

| Field | What it is |
|---|---|
| `id` | Its key, text |
| `account` | The account whose list it stands in |
| `name` | 1 to 40 characters, runs of space made one; one in its list whatever its case |
| `description` | At most 500 characters, runs of space made one |
| `color` | `red`, `orange`, `amber`, `emerald`, `teal`, `sky`, `violet` or `pink` |
| `position` | Its place in the list, from lowest |

| Method and path | Does |
|---|---|
| `GET /tags` | The tags, those of `account` where it is named, in `position` order, all in one page |
| `POST /tags` | Makes a tag at the end of its list. `account` left out is the person the call is made for, and with none it is answered 400 `bad-request` |
| `PATCH /tags/{tagId}` | Changes `name`, `description`, `color` or `position` |
| `DELETE /tags/{tagId}` | Deletes it. Items keep their label |

A name another tag of the list holds is answered 422 `duplicate-tag`.

An item's `tags` label holds tag ids joined by commas. Where the item belongs to an account's list (Goals), each
id a raise or a change newly puts there must stand in that list, else 422 `unknown-tag`. An id the item already
named, an item of a scope's list and an item with no account are not judged. A reader passes over an id its list
does not hold.

## Notes

A note is words added to an item after it was raised: `id`, `itemId`, `text`, `actorName`, `labels`,
`createdAt`.

- **A note is words beside the item, not a text of it.** Adding one writes a note row and tells `note.created`
  and nothing else: no state of the item moves and no text of the item, its three among them, changes. Whose step
  the words belong to is whoever ordered the work to judge: a note reaching a running job is read as what its
  orderer added.
- **Words that change what the item is go into the item, not into a note.** An instruction that takes a running
  stage's work back is a rewrite of the item (Items, 「Its three texts」), whose words stand in its conversation
  and whose goal reaches the stages that follow; where the stage under way is wrong because of it, it is stopped
  by the stop's own road and not by a note.

| Method and path | Does |
|---|---|
| `GET /items/{itemId}/notes` | The item's notes in key order, past `after`; `waitMs` waits for one |
| `POST /items/{itemId}/notes` | Appends a note: `text` and `actorName` required, `labels` optional. Answers 201 |
| `DELETE /items/{itemId}/notes/{noteId}` | Takes a note back. Answers 204 |

## Reports

A report is what the one doing an item tells of it: `id`, `itemId`, `kind` (`progress`, `final` or `held`, why
the item waits), `body`, `actorName`, `labels`, `createdAt`. A report moves no state: the one reporting
changes the item itself. A move to `held` writes the `held` report of its reason in the same change (Items,
"Held, and why"). Its `body` is kept and answered exactly as it was written, in whatever language the one
reporting wrote it, whole: the service cuts nothing of it and reads none of its words, so a worker's account in
the requester's language stands as the worker wrote it, and a screen shows it as it stands.

Its `labels` are the writer's, and the service reads none of them. Of the reports the service's own writers make,
one carries a label: the unfinished note `bmo-job job account` keeps carries `account` at `unfinished` (docs/cli.md,
「The item's verbs」). The `held` report a hold writes, the `final` account `job account` keeps and a `job stop-here` account
carry none, so a `held` report with that label is the note on what finished work left undone, and one without it a
reason the item waits.

| Method and path | Does |
|---|---|
| `GET /items/{itemId}/reports` | The item's reports, oldest first |
| `POST /items/{itemId}/reports` | Appends a report: `kind`, `body` and `actorName` required, `labels` optional. Answers 201 |

## Reviews

A review is the record of how the work done on an item was examined before it was taken, one entry for each move
of it, in the order they were made. An entry is `id`, `itemId`, `ref` (the caller's reference of the run whose
work is examined, or null), `stage` (the stage of the item's work the entry is about, or null for the work
whole), `round` (1 upward: the turn of the examination it belongs to), `kind`, `body`, `actorName`, `labels` and
`createdAt`.

| Kind | The entry is |
|---|---|
| `plan` | The work divided into parts before it is done: how many, and what each covers |
| `report` | What the one doing the work tells of it |
| `question` | A question the one examining it puts to the one doing it |
| `answer` | The answer the one doing the work gives to a question |
| `rejection` | The work sent back: why, and what is to be done |
| `correction` | The examiner's own words standing in place of what was written: a report written again for the person it is for, or the sentences of the product the examiner would have the work put in word for word |
| `pass` | A part of the examination passed, the part its `labels` name |
| `escalation` | The work put to a person, and why |
| `ruling` | The person's word on it |
| `accepted` | The work taken whole: the review stands closed |

- **An entry moves nothing,** as a report moves nothing: whoever examines the work moves the item itself. Its
  `body` is kept and answered whole, exactly as written. A `correction` stands beside the entry it answers and
  overwrites nothing of it: `rejections` counts the `rejection` entries alone, so a thing the examiner put right
  itself is never a time the work was sent back.
- **A review stands open** from an item's first entry until its last entry is `accepted`; an entry written after
  an `accepted` one opens it again, as a rerun of the item's work does.
- **The item answers how often its work was sent back,** `rejections`, counted over every entry of its review.
- **`stage` is 1 upward and `round` is 1 upward;** either out of that range is answered 400 `bad-request`, and a
  `round` left out is 1.

| Method and path | Does |
|---|---|
| `GET /items/{itemId}/reviews` | The item's review, oldest first, past `after`; `ref` narrows it to one run's |
| `POST /items/{itemId}/reviews` | Appends an entry: `kind`, `body` and `actorName` required, `ref`, `stage`, `round` and `labels` optional. Answers 201 |

## Queues

A queue is `name`, `state` (`open` or `paused`), `holds`, `openCount` and `leasedCount` (its items in those
states), and `changedAt`. A hold is `id`, `reason`, `actorName` and `until`, a time after which it no longer
stands, or null for one that stands until it is released.

- **A queue that is paused or under a standing hold gives no lease.** Its next item is not taken, and a lease
  asked for one item of it is answered 422 `queue-not-open`, its `next` saying to read the queue's state and ask
  again once it is open.
- A hold whose `until` has passed is dropped from the queue, which is told as `queue.changed`.
- **A hold is added and released one at a time.** The service gives each hold its `id` as it is written, a number
  its queue never gave a hold before, so a hold is named by it from then on and a release names the one hold it
  means, never one added after it. Every hold carries one on every read.
- **A hold's `reason` and `actorName` are sentences that are not blank;** a hold with either blank is answered 400
  `bad-request`.
- **A pause or a hold takes no lease back:** the items leased in the queue keep their leases and their work runs on,
  and only the next lease waits. Every change of a queue, its state or its holds, answers `runningWork`,
  `run-to-end`, where an item of the queue stands leased, and none where none does.

| Method and path | Does |
|---|---|
| `GET /queues` | Every queue, by name |
| `GET /queues/{queueName}` | One queue |
| `PATCH /queues/{queueName}` | Pauses or opens it with `state`. `holds` replaces its holds whole: a hold given with the `id` of one the queue carries keeps it, once, and every other takes a new one; the list given empty releases every one |
| `POST /queues/{queueName}/holds` | Adds one hold: `reason` and `actorName` required, `until` optional. Answers 201 and the queue, the new hold among its holds |
| `DELETE /queues/{queueName}/holds/{holdId}` | Releases one hold. A hold the queue does not carry is answered 404 `not-found`. Answers 200 and the queue |

A queue none of whose items was ever raised or moved into it is answered 404 `not-found` by each of them.

## Leases

A lease is an item held by one holder for a span: `id`, `queueName`, `itemId`, `holderName`, `ttlMs`,
`expiresAt`, `createdAt`, `frozen` and `item`, the item as it stands. A lease runs out at `expiresAt` unless it is
renewed; one that runs out gives its item back to `open` and is told as `lease.expired`. An ended lease,
given back, run out or ended by its item's move, is answered 410 `gone` from then on.

- **A lease is held by the caller whose bearer took it** (Access): one taken with a caller's own token is that
  caller's, one taken with the shared token no named caller's. `holderName` is the caller's string and is not
  read for it. The service reads who holds a lease only to give an item a caller raises its `raisedBy` (Items,
  "Raised from an item").

- **`POST /leases` takes the next open item of `queueName`** for `holderName`, for `ttlMs`, which is 1 000 to
  3 600 000. An item with an `assigneeName` is taken only by a lease asking with that same `assigneeName`; one
  without, by any lease. Where nothing waits it answers 204, at once or once `waitMs` runs out.
- **With `itemId` it takes that item,** the one a push named. An `itemId` naming no item is answered 422
  `unknown-item`. The item must be in `queueName` (400 `bad-request` otherwise) and `open`: one that another
  holder took first, or that is in any other state, is answered 409 `conflict`, so harnesses told of the same
  item race for it and one wins.
- **`frozen` is what of its item the lease holds fixed** while it stands (Items, "While leased"), or null for
  nothing: `fields`, item fields among `title`, `brief`, `queueName`, `priority`, `position`, `assigneeName`,
  `requesterName` and `scope`; `labels`, label keys, a key the item does not carry held fixed as absent; and
  `reason`, the holder's own sentence for why, or null. The holder gives it as it takes the lease or as it
  renews it, and every reader of the lease reads it. A field outside that list, or a label key that is empty,
  is answered 400 `bad-request`.

| Method and path | Does |
|---|---|
| `POST /leases` | Takes an item as above, `frozen` optional. Answers 201 and the lease |
| `GET /leases` | The leases standing now, filtered by `holderName` and `queueName` |
| `GET /leases/{leaseId}` | One lease |
| `PATCH /leases/{leaseId}` | Renews it: `ttlMs` from now; `frozen`, where it is carried, set in place of what stood, null holding nothing fixed |
| `DELETE /leases/{leaseId}` | Gives it back; its item is `open` again. Answers 204 |

## Questions and replies

A question is asked about an item or on its own: `id`, `itemId`, `askerName`, `scope`, `addressee` (who it is
put to, below), `addresseeAccount` (the account whose person answers it, or null; 「The addressee」), `text`, `choices` (the two or more options it decides between; 「The addressee」), `recommendation` (the answer the asker would take
by itself, and why, or null), `state`, `dueAt`, `toldByAsker` (whether the asker puts it before whoever answers it
itself), `toldAs` (the asker's own reference to the notice it put the question before whoever answers it with,
opaque to the service, or null), `heardThrough` (the last reply its asker has been handed, or null), `readdressedBy`
and `readdressedAt` (the caller that put it to a person in the supervisor's place, and when, or null),
`supervisorOnly` (whether the supervisor alone answers it, below) and `createdAt`. A reply is `id`, `questionId`, `choice`, `text`, `actorName`, `settles`, `source` and `why` and
`createdAt`. A reply is written with `source` `supervisor` where the caller supervises the work and `person`
otherwise, and `why` null. A reply with `source` `recommendation` is written by the service alone, when a
question's due time passes on its recommendation (「When the due time passes」 below), and its `why` is that
recommendation's reason. The source is the voice a reply is heard in, whatever `actorName` says.

- **States:** `open`, `paused`, `answered`, `withdrawn`, `unsent`. `open` and `paused` move to each other, to
  `withdrawn` and to `unsent` by a change; a settling reply moves `open` or `paused` to `answered`. Any other
  move is answered 409 `conflict`. `withdrawn` is a question its asker took back or stopped waiting on; `unsent`
  is one that never reached anybody, because putting it to them failed. Neither waits for an answer, and neither
  is ever answered.
- **The due time.** Every open question has a due time, `dueAt`, whoever holds it, and the deployment's question
  wait (docs/settings.md, `[questions]`), a minute where the settings name none, is the furthest any due time is
  set ahead: no caller lengthens it.
  - **held by the supervisor,** its `dueAt` is the question wait from the moment the supervisor was given it: when
    it was asked, or when the supervisor took it back from a person. The wait is always the question wait: an
    ask's `waitMs` is a person's wait and does not count here. Where it passes with the supervisor having neither
    settled the question nor put it to a person, the supervisor is told it fell due and has the wait once more
    (「When the due time passes」 below). A word the supervisor says on it settles nothing and stops no clock.
  - **asked of a person,** its `dueAt` is the ask's `waitMs` from when it was asked;
  - **put to a person** by the supervisor, its `dueAt` is counted from the moment it is put to him: the
    supervisor's move's own `waitMs` (「The addressee」 below), and the question wait where the move names none.
    The supervisor's wait is not carried over.

  `waitMs`, where an ask or a move names it, is from 1 000 to 86 400 000 milliseconds, and one longer than the
  question wait is held to it, so `dueAt` never stands further than that wait from the moment a question reaches
  whoever holds it. Pausing a question put to a person keeps the time it had left and reads `dueAt` as null;
  opening it again sets `dueAt` that far from then, or a whole wait from then where it had no time left, as a
  question paused past its due time has, the wait being the one its due time was last counted with. A question
  the supervisor holds is never paused: a change pausing one is answered 409 `conflict`, since its wait runs
  whatever it says. A question is told of as due once each time it is put to a person: a pause and an opening
  again tell nothing of a question already told of, whose due time has passed, and the `dueAt` it reads after
  opening again passes untold. A paused question has no due time, so its time passes only once it is open again.
- **The recommendation.** `recommendation` is `{answer, why}`: `answer` is one of the question's choices, word
  for word, or a free answer where the choices do not cover it, and `why` is the one line saying why that is the
  answer. It is shown to whoever answers, and it settles a question put to a person where nobody has by its due
  time (「When the due time passes」 below). Every question carries one but the queue's own asks, which the
  supervisor alone answers: an ask without one is answered 422 `no-recommendation`. It names the choice the work
  needs done, on the merits of the work and the rules, never the cautious one that holds the work back. An answer and a reason are both required where it is given. An answer that is no choice
  but opens or closes on a choice's words, as a choice with a mark or a remark beside it does, is answered 422
  `not-a-choice`, whenever the recommendation or the choices are given: the answer settles the question by
  itself, so it names a choice exactly or is plainly a free answer.
- **A question the supervisor alone answers,** asked with `supervisorOnly`, is never put before a person by
  anybody. Only a caller that supervises the work may ask one; whatever addressee such an ask names, the question
  stands for the supervisor. When its time runs out the service does not hand it on: it counts the supervisor's
  time again from that moment for the same supervisor and tells `question.due`, so the asker puts the question to
  the same supervisor again. A change naming `addressee` `person` on such a question is answered 409 `conflict`,
  and nothing moves. Every other rule of a question the supervisor holds binds it unchanged.
- **When the due time passes** on an open question the supervisor holds, other than one it alone answers, the
  supervisor is told once and keeps it: it stands `open` with its `dueAt` the question wait from that moment and is
  told as `question.due`, so the supervisor settles it itself or puts it to a person in its own words. When that
  second due time passes as well, the service settles it on the asker's recommendation, as below. The service never
  puts a question before a person as its asker wrote it. One the supervisor alone answers keeps its supervisor and
  is told as due each time its wait passes.
- **When the due time passes** on an open question put to a person, the service settles it with its
  recommendation: a settling reply whose `source` is `recommendation`, whose `why` is the recommendation's reason,
  whose `choice` and `text` are the recommendation's answer where it is one of the choices, and whose `text` alone
  is that free answer where it is not. It is told as any settling reply is, `reply.created` and then
  `question.changed`, and never as `question.due`. A person's reply that comes after it is answered 409
  `conflict`. Every question a run asks carries a recommendation (「The recommendation」), so none waits on nobody.
- **One question, one row.** Every `POST /questions` opens a row of its own, so an asker that may ask the same
  thing again reads the item's questions first and stands by the one it finds. `bmo job ask` does so in every
  state: it waits on one `open` or `paused`, answers with the line one `answered` was settled with, and opens
  a new row only where every one it finds stands `withdrawn` or `unsent` (docs/cli.md, 「`bmo-job job ask`」).
- **A question's scope** is the one asked with, or the item's where it is left out.
- **The addressee.** A question is put to `person`, a person who settles it, where the ask names no other; or to
  `supervisor`, the caller that supervises the work under the question's scope, which judges it first: settles it
  itself with what it did or found, talks it over with the asker, or puts it to a person in its own words. Only the
  supervisor puts a question before a person. The
  service reads the addressee in seven places and nowhere else:
  - **who asks a person:** a question is opened for a person only by a caller the settings mark as supervising;
    one any other caller asks for a person, by naming `person` or no addressee, is opened for the supervisor,
    with the supervisor's due time, as one that caller had put to the supervisor;
  - **what a question offers:** every question, put to the supervisor or to a person, offers two choices or more:
    a question is a decision between named options that are each open to doubt, never a talk, an order or a
    request with one answer, so whoever settles it always decides between named answers. An ask with fewer, a move
    that puts one before a person with fewer, and a change that leaves a question with fewer are answered 422
    `no-choices`, and nothing is changed. A move that puts a question before a person also carries a
    recommendation, given in the same change or standing on the question already, or is answered 422
    `no-recommendation`. A change that names neither `choices` nor `addressee` is not judged on these: it pauses,
    opens or withdraws a person's question as it stands;
  - **who settles it:** a settling reply to a question put to the supervisor is taken only from a supervising
    caller (Access; docs/settings.md, `[callers]`), and one to a question put to a person
    only from a caller that answers for a person: the shared token or a caller the settings do not mark as
    supervising. Any other is answered 403 `not-the-addressee`, so the supervisor never answers what it put to a
    person; its `whoMay` names who settles the question, and its `next` a reply that settles nothing or, on a
    question put to a person, taking it back to the supervisor. A word that settles nothing is taken from anyone, as on every question, and is heard in its caller's
    voice: a supervisor's word on a question put to a person is the supervisor's, never the person's;
  - **who puts it to a person:** a change naming `addressee` `person` puts an `open` or `paused` question from the
    supervisor before a person, from a supervising caller alone, any other caller's answered 403 `not-the-addressee`,
    and a question the supervisor alone answers refused 409 `conflict` whatever the caller ("`supervisorOnly`",
    above);
    its `whoMay` a caller the settings mark as supervising.
    It may carry the question in the supervisor's own words, choices and recommendation in the same change, and it
    is judged as it stands once the change is made (what a person is offered, above). It may name `waitMs`, how
    long the person has, judged and held to the question wait as an ask's is, and the question wait where left
    out; `waitMs` on any other change is answered 400 `bad-request`. The question then stands `open` with its `dueAt` that wait from the moment
    (「The due time」 above), its `readdressedBy` the caller and its `readdressedAt` the moment, and it is told as
    `question.changed`;
  - **who takes it back:** a change naming `addressee` `supervisor` takes an `open` or `paused` question put to a
    person back to the supervisor while no person has settled it, whoever put it there, from a supervising
    caller alone, any other caller's answered 403 `not-the-addressee`. The question then stands `open` for the
    supervisor with its due time the question wait from the moment, its `readdressedBy` and `readdressedAt` null, and it is told as
    `question.changed`. A settled question is put nowhere, and a change naming the addressee the question
    already has is answered 409 `conflict`;
  - **its clock:** a question the supervisor holds has the question wait, and once it has passed twice the
    recommendation settles it; one put to a person has his wait, counted from the moment it is put to him,
    and settles on its recommendation once it passes (「The due time」 and 「When the due time passes」 above);
  - **the list's filter,** `addressee`, one or several comma-separated;
  - **the bmo-receiver port,** which reads only the questions put to a person (「The bmo-receiver port」).
- **The account that answers.** An ask may name `addresseeAccount`, the account whose person answers the question
  once it is put to a person: the account the question is about where that is not the asker's own, as the account
  a machine belongs to where another account's caller asks to change it. It is the asker's string, kept as asked
  and answered on every read; an empty one is answered 400 `bad-request`, and no change moves it. The service
  judges nothing by it: who asks, who settles and who moves the question stand as above. A consumer that puts a
  question before a person puts it before that account's person, and before the person its scope or item leads to
  only where it names none.
- **Who tells of it.** A consumer that watches the events tells of a new question, except one asked with
  `toldByAsker`: that asker puts it before whoever answers it itself, so it can see the failure and close the
  question `unsent`.
- **A change while it waits.** `text`, `choices` and `recommendation` put an `open` or `paused` question again in
  other words, judged as an ask is and, on a question put to a person, as what a person is offered, and answered
  409 `conflict` on any other. `heardThrough` moves on the last
  reply the asker was handed, so a reply said after it is not lost between one wait and the next; it never moves
  back. `addressee` is stated under 「The addressee」 above. `toldAs` is set or replaced as the asker gives it.
  `ifAddressee` makes the whole change conditional: where the question is no longer put to the addressee it
  names, nothing is changed and the change is answered 409 `conflict`, so an asker never withdraws a question
  the supervisor has just put to a person. A change holding none of `state`, `text`, `choices`, `recommendation`,
  `heardThrough`, `addressee` and `toldAs` is `bad-request`.
- **A reply settles the question** when its `settles` says so; left out, a reply settles when it carries a
  `choice` or the question has no choices, and is a word on the question otherwise. A `choice` is one of the
  question's choices or is answered 422 `not-a-choice`. A settling reply to a question already answered or
  withdrawn is answered 409 `conflict`; a word may be added in any state.

| Method and path | Does |
|---|---|
| `GET /questions` | Questions filtered by `scope`, `itemId`, `addressee` and `state` |
| `POST /questions` | Asks: `askerName`, `text` and `choices` required, `itemId`, `scope`, `addressee`, `addresseeAccount`, `recommendation`, `waitMs`, `toldByAsker` and `supervisorOnly` optional; a `supervisorOnly` ask from a caller that does not supervise is answered 403 `not-the-addressee`; a caller that does not supervise asks the supervisor whatever addressee it names. An `itemId` naming no item is answered 422 `unknown-item`; a question for a person with fewer than two choices 422 `no-choices`. Answers 201 |
| `GET /questions/{questionId}` | One question |
| `PATCH /questions/{questionId}` | Pauses it, opens it again, withdraws it or closes it unsent, with `state`; puts it again in other words with `text`, `choices` and `recommendation`; moves what its asker was handed with `heardThrough`; puts a question to the supervisor before a person, with `addressee` and an optional `waitMs`, held to the deployment's question wait and that wait where left out, or takes one put to a person back to the supervisor, with `addressee`. A person's question left with fewer than two choices is answered 422 `no-choices`, and a move to a person with no recommendation 422 `no-recommendation` |
| `GET /questions/{questionId}/replies` | Its replies in key order, past `after`; `waitMs` waits for one |
| `POST /questions/{questionId}/replies` | Replies: `text` and `actorName` required, `choice` and `settles` optional. Answers 201 |

## Events

The service's one stream is `GET /events`, in the shape the conventions state. Each event is
`{"id", "kind", "at", "data"}`, `data` being the member as a GET answers it, or its key alone for a `deleted`
kind: `{"id"}`, and `{"id", "itemId"}` for a member nested under an item. A stream opened with no cursor starts
with the events still to come; a page asked with none starts at the oldest the window holds.

- **An item's events say what changed and who changed it.** The data of `item.created` and `item.changed` is the
  item as a GET answers it, with two fields beside its own: `previousState`, the state the item stood in before
  the change, or null where the change left its state where it was, and on `item.created`; and `changedBy`, the
  caller the request's bearer names (Access), null for the shared token, and `bmo-job` where the service's own
  sweep made the change.
- **A rewrite of an item tells as its parts, and its superseded words tell nowhere.** A rewrite is one change of
  the item, so it is told once as `item.changed`, carrying the item as it now stands, with `changedBy` the caller
  it was asked by. The
  words it took out of the item are told by no kind and ride on no event's data: they answer at
  `GET /items/{itemId}/rewrites` (Items, 「Its three texts」), which no job is launched from.
- **Every write of an item's state is told so:** a move of the state table (Items, "States and moves"), an
  approval that opens a draft, a lease taken or given back, a lease the sweep finds run out, and a move that ends
  a standing lease. Each is one `item.changed` naming the state it left.

| Kind | When |
|---|---|
| `item.created`, `item.changed`, `item.deleted` | An item raised, changed in any field or state, or let go with its scope; the first two carry `previousState` and `changedBy` (above) |
| `item.wait-ended` | Every wait of a held item's hold has ended (Items, "What a hold waits for"); the data is the held item as `item.changed` carries it |
| `note.created`, `note.deleted` | A note appended or taken back |
| `report.created` | A report appended, or written by a move to `held` |
| `review.created` | An entry appended to an item's review |
| `queue.changed` | A queue paused, opened or its holds changed, by a change or by a hold running out |
| `lease.created`, `lease.expired`, `lease.deleted` | A lease taken, run out, or given back or ended by its item's move |
| `question.created`, `question.changed`, `question.due`, `question.deleted` | A question asked, moved, past a due time that settles nothing, or let go with its scope |
| `reply.created` | A reply given |
| `subscription.created`, `subscription.changed`, `subscription.deleted` | A subscription made, changed, moved to `failing` or back to `active`, or deleted or run out |
| `goal.created`, `goal.changed`, `goal.deleted` | A goal set, changed, or deleted, by itself or with its scope; a scope's goal carries its scope |
| `tag.created`, `tag.changed`, `tag.deleted` | A tag made, changed or deleted |

- **Narrowing:** `kinds` (comma-separated), `scope`, and `subscriptionId` for the events a subscription
  matches. An event of an item, its notes, reports, review and leases carries the item's queue and
  scope; a question's carries its scope and item.
- **The window** is seven days: events older are dropped, and a resume from before the window is answered 410
  `gone`.
- **`POST /events`** publishes an event of a process of the service's own: `kind` and `data` required, `kind`
  of the shape `<resource>.<change>`. Its `data`'s `queueName`, `scope` and `itemId`, where it has them, are
  what it is narrowed by. Answers 201 and the event.

## Subscriptions

A subscription is how a caller is told of changes: `id`, `holderName`, `kinds`, `queueNames`, `scope`,
`itemIds`, `url`, `state` (`active`, `paused` or `failing`), `ttlMs`, `expiresAt`, `failureCount`,
`deliveredEventId`, `labels`, `createdAt` and `changedAt`.

- **What it matches:** events of the kinds listed, of the queues listed, under the scope given and of the
  items listed. An empty list or a null scope matches every event on that count; each count that is given
  must match. A kind not among the service's own is answered 400 `bad-request`.
- **Where it starts:** with the first event after it was made. `deliveredEventId` is the last event handed
  over, and delivery goes on past it.
- **Pushed to a `url`:** each matching event is posted there in event order, at least once, as the
  `subscription-event` webhook the OpenAPI document states: the event as the body, the subscription's key in
  the `Job-Subscription` header and, where a `secret` was given, `sha256=` and the lowercase hex HMAC-SHA256 of
  the body under that secret in `Job-Signature`. A 2xx acknowledges it. A post is given a minute for its
  answer; a connection that is refused or breaks, a subscriber gone silent under the TCP keep-alive probe, a
  post with no answer within the minute, or any other answer than a 2xx, is tried again after one second,
  doubling to a minute; ten failures in a row move the subscription to `failing`.
- **A failing subscription is still tried,** one post every five minutes, since a subscriber down for longer
  than the retries above comes back. The first post taken moves it back to `active`, told as
  `subscription.changed`, and delivery goes on at the pace above from the event after `deliveredEventId`;
  setting its `state` back to `active` tries it at once. The subscriber drops an event it has seen by its
  `id`. A subscription whose next event has left the window moves to `failing` at once and stays there, since
  nothing can be delivered in order any more; it is deleted and made again.
- **Read as a stream:** a subscription without a `url` is read on `GET /events?subscriptionId=`, which starts
  past `deliveredEventId` where no cursor is given, and records each event it hands over as delivered. Asking
  the stream of a subscription with a `url` is answered 409 `conflict`. A paused subscription hands nothing
  over until it is active again.
- **Its span:** with `ttlMs` (1 000 to 86 400 000) it runs out at `expiresAt` unless a change renews it: every
  change, an empty one included, sets `expiresAt` to `ttlMs` from then. With none it stands until it is
  deleted. One that runs out is told as
  `subscription.deleted`, and from then on, like one deleted, answered 410 `gone`.
- **Its moves:** `active` and `paused` to each other, and `failing` to either. Setting `failing` is answered
  409 `conflict`; only delivery moves a subscription there, and back to `active` once a post is taken.
- **The secret** is kept for signing and never answered.

| Method and path | Does |
|---|---|
| `GET /subscriptions` | Subscriptions filtered by `holderName` and `state` |
| `POST /subscriptions` | Subscribes: `holderName` required, `kinds`, `queueNames`, `scope`, `itemIds`, `url` (an absolute `http` or `https` address), `secret`, `ttlMs` and `labels` optional. Answers 201 |
| `GET /subscriptions/{subscriptionId}` | One subscription |
| `PATCH /subscriptions/{subscriptionId}` | Renews it for `ttlMs` (the standing span where left out), changes `kinds`, `queueNames`, `itemIds` or `scope`, or sets its `state` |
| `DELETE /subscriptions/{subscriptionId}` | Ends it. Answers 204 |

## Scopes

What the service holds under a caller's scope is the items raised under it with their notes, reports, reviews,
work orders, tasks and standing leases, the questions under it with their replies, the subscriptions under it, and
the goals of its list.

| Method and path | Does |
|---|---|
| `GET /scopes/{scope}` | `scope`, `counts` (`items`, `notes`, `reports`, `reviews`, `workOrders`, `tasks`, `leases`, `questions`, `replies`, `subscriptions`, `goals`) and `state` null. Nothing held is answered 404 `not-found` |
| `DELETE /scopes/{scope}` | Lets all of it go, each member told as its `deleted` event, and answers the counts with `state` `deleted`; with `dryRun=true` it lets nothing go and answers them with `state` `preview` |
| `PUT /scopes/{scope}/room` | Binds the scope to the room `{"roomId": <number>}` names, or takes the binding off where it is null. Answers 204. It is a route of rooms, like the port's, and stands outside the OpenAPI document |

A scope's room is answered as `roomId` on every item under the scope, items raised before or after it was bound
alike. Binding takes no lease and tells no event. The binding is no member of the scope: it is not counted, and
letting the scope go leaves it.

## The bmo-receiver port

bmo-receiver reads the work a room's jobs put to the owner, answers a question the owner settles in their chat,
asks what a room holds before it removes the room, and tells the service when a room's number changes. These routes answer it in the shapes it reads. A
room's number is a scope written as text: an item or a question filed for a room carries the room's number as
its `scope`. Every route takes a bearer as the others do.

| Method and path | Does |
|---|---|
| `GET /rooms/{chat}/holdings` | What the service holds of the room: `{code, count}` for `room_open_items`, its items not `done`, `dropped` or `merged`, and for `room_waiting_questions`, its questions `open` or `paused`; each only where its count is not zero, in that order |
| `POST /room-moves` | Moves what is filed for one room to another: `fromRoomId`, `toRoomId` and `messages`, pairs of `from` and `to`. Answers 200 and `{"moved": {"items", "questions", "subscriptions", "goals"}}`, the rows each changed (below) |
| `GET /questions/open?chat=` | The room's questions put to a person and still waiting, the one asked last first: `id`, `options` (its `choices`, in order), `recommendation` (the recommendation's answer, or null), `why` (its reason, or null) and `talks` |
| `GET /items?open=1` | The open items in the port's shape: `{"items": [...]}`, each `id`, `approved` (whether it has an approval of the kind `approval`), `status` (its state), `title`, and `worker` (its `assigneeName`, or null). The items are those not `done`, `dropped`, `merged` or `held`, oldest first |
| `POST /question` | Settles a question with one of its choices by its number counted from zero: `id` and `chosen`. Answers 204 |
| `POST /question-talk` | Writes a line of talk on an open question and stops its clock: `id` and `say`. Answers 204 |
| `POST /queue/moved` | Puts a `queue.moved` event into the stream, its data `detail?` where one is given. Answers 204 |

- **A room moved** has the `scope` of its items, questions, goals and subscriptions, ended ones among them, rewritten from
  the old room's number to the new one's where it is exactly that number, and every scope bound to the old room
  (Scopes) bound to the new one, all in one transaction. The bindings are not among the answer's counts.
  - Nothing else is rewritten. `requesterName`, labels and free text may hold the same number as a person's, and
    an event stays narrowed by the scope it was told under.
  - `messages` says how the room's message numbers changed. The service keeps no message's number, so it reads the
    pairs and applies none. The body may be as large as 32 MiB.
  - A call made again finds nothing under the old room and answers zeros. The call with the rooms swapped puts the
    move back where the new room held nothing of its own.
  - The members' `changedAt` stays, no event is told of them, and a lease that holds an item's `scope` fixed does
    not hold the move. An event stream open on the old scope goes on reading the old scope.
  - `fromRoomId` equal to `toRoomId` is answered 400 `bad-request`.
- **The open questions** are the room's questions put to a person in `open`, whether or not their due time has
  passed, and its `paused` ones, the one asked last first: every question still waiting for their answer. A
  question put to the supervisor is not theirs to answer, and the port neither lists it nor takes a settle or a
  talk on it: either answers `question_absent` (404). The holdings count it, since the room holds it all the same. The port reads `talks` as true: any question may be talked over, which is how far the service's own
  questions go.
- **A talk is a reply that does not settle,** from the actor `owner`, its `source` a person, and the asker hears
  it as a `reply.created` event. Stopping the clock is the question moving to `paused` with what it had left.
- **A settle is a settling reply** carrying the chosen option as its `choice` and its text, from the actor
  `owner`, its `source` a person, which moves the question to `answered` as any settling reply does. A question
  already `answered`, `withdrawn` or `unsent` answers 204 and takes no reply.
- **A refused talk** answers `question_talk_settled` (409) on a question already settled,
  `question_absent` (404) for a number naming no question, and `question_talk_say` (400) for a talk with no
  words. **A refused settle** answers `question_absent` (404) for a number naming no question and
  `question_answer_wrong` (400) for a number that names no choice of it. A request of the wrong shape is
  `bad-request`, an `open` read as `false` or `0` among them.
- **The queue moved** is the port's own kind, `queue.moved`, with `detail?` as its data. It is read on the raw
  event stream; a subscription names only the service's member kinds and takes none of it.
- **These routes are not in the OpenAPI document or the clients.** They answer a caller that reads a room's
  work in its own words; this document states them and nothing generates them.

## Health

`GET /health` answers `ready`, `reason` (null when ready) and `version`, the repository's version.

## The client

The crate `bmo-job-client` in `crates/client` is the contract in Rust: every body above as a type, every route
as a call of `JobClient`, the event stream read as events, the webhook's signature checked, and the OpenAPI
document generated from those types. A `JobClient` given a second token with `falling_back_to` makes a call
once more under it where the service refuses the first 401 or 403. The package `bmo-job-client` in `package/` is the same contract in
TypeScript: the types `openapi-typescript` generates from `docs/openapi.json`, at the entry point and at the
package's `./schema` subpath, and `jobClient(baseUrl, token, fetch?, actingAccount?)`, whose calls are the
document's routes, made for the person of `actingAccount` where it is given (Access), each
answer typed by the route and each refusal read in the error shape. A caller uses one of them and writes no
client of its own.

- **Installing it.** `bun pm pack` in `package/` writes `bmo-job-client-<version>.tgz`, and a downstream
  checkout names that file in its dependencies as a `file:` address. The pack carries the manifest, the entry
  point and the generated types; `openapi-fetch` comes with it as the package's one dependency.
- **A failure says whether the service answered.** A call of `JobClient` that fails tells a service that gave
  no answer, nothing at its address, a connection that broke before the answer was whole, or a 5xx, from one
  that answered with a refusal or an answer of another shape. A caller makes the first kind again, since a
  restart is no answer.
- **Version and types.** The package carries the repository's version, and its own test fails where the
  committed types differ from what `docs/openapi.json` generates.

## The harness plugin

The plugin is `bmo-job`: the MCP server the service's own binary starts and the skill beside it in
`crates/plugin/skills/bmo-job`. The server is started with the service's address and, from the environment,
the token it calls with, the account it acts for where one is named, and the file of its unit's key where the
launcher names one (docs/cli.md). With a key it makes each call under the key, and once more under the token
where the service refuses the key 401 or 403. Every call it makes is the caller's its bearer names, made for
that account's person where one is named, so an approval given through
`job_item_update` is recorded under that caller and is of the kind `approval` only where the server acts for a
person (Items, "Approvals"); the tool takes no name of who approves.

### The tools

A launch line may leave tools out (docs/cli.md, `--without`): the harness that starts the server is then
offered the rest alone, as where another tool of its own does that work. A tool left out is not called either:
the server answers a call of one as it answers a name it does not serve.

Each tool is one route called through the client, its input the route's path, query and body together and its
output the route's answer. A route's refusal comes back as a tool error carrying its status and the refusal,
`code`, `error` and, where it has them, `whoMay` and `next`. The OpenAPI document states each under `x-tools`.

| Tool | Route |
|---|---|
| `job_items` | `GET /items` |
| `job_item_create` | `POST /items` |
| `job_item` | `GET /items/{itemId}` |
| `job_item_update` | `PATCH /items/{itemId}` |
| `job_items_relabel` | `PATCH /items` |
| `job_notes` | `GET /items/{itemId}/notes` |
| `job_note_add` | `POST /items/{itemId}/notes` |
| `job_report` | `POST /items/{itemId}/reports` |
| `job_reviews` | `GET /items/{itemId}/reviews` |
| `job_queues` | `GET /queues` |
| `job_lease_next` | `POST /leases`; nothing waiting is the output `{"lease": null}` |
| `job_lease_renew` | `PATCH /leases/{leaseId}` |
| `job_lease_release` | `DELETE /leases/{leaseId}` |
| `job_question_ask` | `POST /questions` |
| `job_question` | `GET /questions/{questionId}` |
| `job_replies` | `GET /questions/{questionId}/replies` |
| `job_reply` | `POST /questions/{questionId}/replies` |
| `job_question_change` | `PATCH /questions/{questionId}` |
| `job_subscribe` | `POST /subscriptions` |
| `job_unsubscribe` | `DELETE /subscriptions/{subscriptionId}` |

### What the server keeps for its harness

- **Leases and subscriptions it took.** A lease `job_lease_next` took and a subscription `job_subscribe` made
  are renewed by the server at half their span while the harness runs, until they are given back, ended or
  answered 410. When the harness ends the session, the server gives each back and deletes each.
- **Queues named at the start.** Started with queues, the server subscribes to `item.created` and
  `item.changed` on them under the holder name it was given, as if the harness had called `job_subscribe`.

### Notifications

Every subscription the server made without a `url` is read in the stream form, and each event is sent to the
harness:

- **as `notifications/resources/updated`** on `job://items/{itemId}` where the event belongs to an item, and on
  `job://queues/{queueName}` where it belongs to a queue. The server serves those two resource templates, so a
  harness reads the item or the queue the notification names;
- **and as a pushed message,** where the server was started with a channel: it declares that experimental
  capability and sends each event as the notification `notifications/` followed by the channel's name, with
  `content` the event as JSON text and `meta` its `kind`, `eventId`, and `itemId` and `queueName` where it has
  them, each a string. A harness that takes messages pushed into its session reads them there.

## What the service calls

The `url` of each subscription that names one, as stated under Subscriptions, and, where one is named, the
account service (Access). Nothing else: `bmo-job job ask` is a
verb in the asker's own process, and it is that process that reaches the receiver (docs/cli.md); `bmo-job job
reassign` is one in the supervisor's, which reaches the agency the same way.
