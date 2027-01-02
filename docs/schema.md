# Schema

The service keeps everything it holds in one SQLite database, the one `[database] url` names (docs/settings.md).
The schema starts at the 1.0.0 baseline, version 9, and each step since raises its version by one; the
current version is 24. The database's own user version records the version it holds. The first time the
service opens a database with no tables it makes every table of the baseline and takes every step after it.
A database at the baseline or a step past it takes the steps it lacks when the service opens it, each adding
what it adds and keeping every row; an install from before 1.0.0 at its last release holds the baseline
already. A database of a version older than the baseline is refused, with its version named: the last release
before 1.0.0 brings it up first. One of a later version than the current is refused too.

| Version | What its step adds |
|---|---|
| 10 | A task's `after`, the item and the repository it waits on, null on every task standing then |
| 11 | A queue's `last_hold_id`, the last key it gave a hold, 0 on every queue standing then |
| 12 | A question's `supervisor_only`, whether the supervisor alone answers it, false on every question standing then |
| 13 | An item's `close_record`, where its closes stand, and a work order's `live_stage`, the first stage that works on the live system. An item standing then with a close written in its labels takes a record of the same closes, its `close-phase` and `close-commit` labels taken back as the record is made; a work order standing then is marked at no stage |
| 14 | A step's `repository` and `examined`, and a work order's `open`, whether its plan is finished with. A step written as a plain line changes no repository of its own and is examined as it ends, which is what its task is given here; the plan's steps are kept whole from here on, and its titles are what the work order answers |
| 15 | An item's `background`, `goal` and `conversation`, the three texts of its own, and the `rewrites` table, where the background and goal a rewrite supersedes stand. An item standing then takes no background, no goal and an empty conversation, keeps its `brief` as the one text it has, and holds no rewrite |
| 16 | A question's `addressee_account`, the account whose person answers it as its asker named it, null on every question standing then |
| 17 | An item's `account`, the account whose person its work is for, and the `owners_unwritten` table, the items whose owner relation the account service is still to be told. An item standing then takes the account its record names: its own `account` label, else the nearest item up its `raised_by` line that carries one, else, up the same line, the one account every labelled item of its scope, or of its requester's name, names. One with no such trace takes none and stays the platform's own. Every item that takes an account waits in `owners_unwritten` |
| 18 | Every item standing in the queue carries its waiting reason: one standing there without one takes `queued` |
| 19 | An item's `hold_waits`, what its hold waits for, an empty list on every item standing then |
| 20 | An item's `found`, what was found of its work before it was raised, and the found a rewrite supersedes, kept on its `rewrites` row. An item standing then has found nothing, and every row standing then holds an empty found |
| 21 | Every item's `priority` negated, so that a lower priority comes first and a priority may be negative, and the queue's index (`items_by_queue`) ordered by `priority` from the lowest |
| 22 | Every item standing with no account waits in `owners_unwritten`, so the platform's owner relation is written for it |
| 23 | The `scope_rooms` table, the room each scope is bound to, empty as it is made |
| 24 | The `goals` table, empty as it is made |
| 25 | The index of items by the item they were merged into (`items_by_merged_into`) |
| 26 | The `tags` table, empty as it is made |

## The rules of every table

- **The database gives a member its key,** never handing out the same number twice, even after the member
  goes. A goal's and a tag's key are not the database's to give: each is text the service makes, or for a
  goal the one a whole write brings.
- **A time is epoch milliseconds,** and a yes-or-no is `0` or `1`.
- **Lists and maps are JSON text:** labels, approvals, steps, holds, choices, recommendation, an item's
  conversation, where an item's closes stand, what a subscription matches, what a lease holds fixed, a label
  key's values, and a goal's repositories.
- **No foreign keys.** A row names another by its key, and the code that writes it keeps the reference.
- **One connection writes.** Every change runs alone in one transaction, with the events it tells, so a lease
  raced for by several holders goes to one.

## The tables

| Table | One row is |
|---|---|
| `items` | An item: its conversation, background and goal, or the one brief of an item raised before those texts were fields, its state, queue and place there, the names and scope the caller gave, its labels, approvals, where its closes stand, merge, the item it was raised from, the account whose person its work is for, standing lease, the reason, caller and time of its hold and what it waits for while it is held, and the reason, caller and time of its notices switched off while they are |
| `notes` | A note on an item |
| `rewrites` | One background, goal and found a rewrite of an item took out of it, with who superseded them and when. A rewrite answers them and nothing else, and no read a job is launched from does |
| `reports` | A report on an item |
| `reviews` | An entry of an item's review: the run it examines, its stage and round, its kind, words and labels |
| `work_orders` | An item's work order from when items carried a plan of steps, keyed by the item; kept as history, and nothing writes it now |
| `tasks` | A task of such a work order; kept as history, and nothing writes it now |
| `queues` | A queue by its name: its state, its holds, each under its key, and the last key it gave a hold |
| `leases` | A lease, standing or ended, the caller whose token took it, and what of its item it holds fixed; an ended one is kept so its key is answered `gone` |
| `questions` | A question: its words and choices, the recommendation it carries and why, who it is put to and the account whose person answers it, its state, the wait its due time is counted with (the supervisor's question wait, the ask's, or the move's once it is put to a person), its due time, the time its clock had left when paused, whether its due time was told, whether its asker tells of it itself, the last reply its asker was handed, and who put it to a person in the supervisor's place (`due time` on a row no caller put there), and when, and the asker's reference to the notice it told it with |
| `replies` | A reply to a question: its choice and words, who gave it, whether it settled, and where the recommendation gave it, that source and its reason |
| `subscriptions` | A subscription, standing or ended: what it matches, where it posts and its secret, its state, span, failures, and the events it starts after and has handed over |
| `owners_unwritten` | An item that holds an account whose owner relation the service has still to write to the account service, an item raised in standalone mode among them; the row goes once the relation is written, once the account service answers that the account does not exist, or once its item is gone |
| `label_values` | The values one label key may take, keyed by the key, and when the list last changed |
| `scope_rooms` | The room a scope is bound to, keyed by the scope |
| `goals` | A goal of one list, a scope's or an account's, never both: its title, why, due time, state, place, repositories, and who set it and when it was set and last changed |
| `tags` | A tag of one account's list: its name, description, colour and place |
| `events` | An event told, with the queue, scope and item it is narrowed by, kept for the window |
