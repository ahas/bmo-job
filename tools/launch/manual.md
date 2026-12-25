# bmo/job_reassign

## bmo/job_reassign

Moves an item's work to another agent, model or role in one call: stops its job, changes its labels, and leaves it
open for its next launch. A job is stopped only on the owner's word, so call this only when the owner asked for the
move.

- `item` (required): the item's number. A title is refused: stopping a job cannot be undone, so find the number
  with `bmo/todo_list` or `bmo/todo_show` first.
- `agent`, `model`, `role`: where the work moves; name at least one. A `model` with no `agent` takes the item's
  `agent` label off, since an agent label stands over a model label.
- `reason`: one line, the stopped job's report and the note's words; default: `Moved on the owner's word`.

```
bmo use bmo/job_reassign --json '{"item": <id>, "model": "<model>", "reason": "The owner moved it to <model>."}'
bmo use bmo/job_reassign --json '{"item": <id>, "agent": "<agent>"}'
```

The answer is one line a step: `Stopped job #<job>.` where one ran, `Item #<id> now carries <key>=<value>, …`, and
where the item waits: `It is open for its next launch.`, `It is a draft and waits for an approval first.` or
`It stays leased by <holder> until that lease ends.` The call launches nothing: launch the item as any open item.

### Refusals of bmo/job_reassign

An answer with `isError: true` is a refusal; its text says why, who may act and what to do next.

| Refusal | What to do |
|---|---|
| `job_reassign names its item by its number` | Find the number with `bmo/todo_list` or `bmo/todo_show`, and pass it. |
| `name where the work moves` | Pass `agent`, `model` or `role`. |
| `item #<id> is done` (or `dropped`, `merged`) | Its work stays where it ran; nobody moves it. File the work left with `bmo/todo_add`. |
| `item-frozen` | A lease still holds the labels fixed, named with its holder and reason; nobody changes them while it stands. Call again once it ends. |
| `label_value_unknown` | Pass one of the values the text lists. |
| `... is set nowhere` / `... could not be reached` | The agency or the job service is down or not set up here. Say the work could not be moved. |
