# bmo/search and bmo/job_reassign

## bmo/search

Sends a research out; the run picks the mind-map preset its question calls for. The call answers at once with the
run's line, `Research run <id> on search is <state> on <provider> · <model>.`; the result comes back to the room
when the research ends.

- `query`: what to find out. Give `query` or `import`; with both, `query` is asked.
- `import`: a page address to bring in whole instead of a question.
- `demand`: `explicit` where the person insisted on the research, else `optional`.
- `period`, `region`, `shape`, `exclude`: the span, the region, the shape of the answer and the sources to leave
  out, each in plain words.
- `language`: `ko` or `en` for the document and its narration; default: the question's script, Korean where it
  holds Hangul and English otherwise.
- `chat`: the room the result goes to, by chat id; default: this turn's room.
- `mode`, `into`, `message`: accepted and ignored.

```
bmo use bmo/search --json '{"query": "Which GPUs support FP8 inference?", "shape": "a table", "language": "en"}'
bmo use bmo/search --json '{"import": "<url>", "language": "ko"}'
```

### Refusals of bmo/search

An answer with `isError: true` is a refusal; its text says why. Nothing was sent.

| Refusal | What to do |
|---|---|
| `nothing was asked` | Pass `query` or `import`. |
| `this call names no room for the result` | Pass `chat`, the room's id. |
| `this call was handed no call-back socket` / a refusal from `research/run` | The research unit could not be asked. Say the search could not start. |

## bmo/job_reassign

Moves an item's work to another agent, model or role in one call: stops its job, changes its labels, and leaves it
open for its next launch. A job is stopped only on the owner's word, so call this only in the turn that carries it:
the agency refuses the stop in any other turn.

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
| `not-owner` / `no-turn` | Only the owner's word stops a job, and this turn does not carry it; nothing changed. Ask the owner, and call again in the turn that carries their word. |
| `item-frozen` | A lease still holds the labels fixed, named with its holder and reason; nobody changes them while it stands. Call again once it ends. |
| `label_value_unknown` | Pass one of the values the text lists. |
| `... is set nowhere` / `... could not be reached` | The agency or the job service is down or not set up here. Say the work could not be moved. |
