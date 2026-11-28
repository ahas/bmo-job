# bmo/task and bmo/search

## bmo/task

Files a job for this turn through the agency. The agency reads the turn's room and whether the owner asked: an
item the owner asked for opens at once, any other waits as a draft until an approver approves it.

- `prompt` (required): what the job is to do. Its first line, cut to 80 characters, becomes the item's title;
  the whole prompt becomes its brief.
- `worker`: the repository the work is in. Leave it out for host work.
- `model`: the job model, kept as the item's `model` label.
- `why`: for a job with no item, one line naming what it is for, kept as the item's `why` label.
- `chat`: accepted and not used; the item's room is always the turn's own.
- `todo`: always refused. An item already filed is leased from its queue by a worker; never file it again.

```
bmo use bmo/task --json '{"prompt": "Repair the queue reading\nThe list skips held items.", "worker": "<repository>", "model": "<model>"}'
```

The answer is `itemId`, `state` (`open` or `draft`) and `scope` (the room).

## bmo/search

Sends a research out at a depth. The call answers at once with the run's line, `Research run <id> on <key> is
<state> on <provider> · <model>.`; the result comes back to the room when the research ends.

- `query`: what to find out. Give `query` or `import`; with both, `query` is asked.
- `import`: a page address to bring in whole instead of a question.
- `depth`: `basic`, `thorough` or `exhaustive`; default: `basic`.
- `demand`: `explicit` where the person insisted on the depth, else `optional`.
- `period`, `region`, `shape`, `exclude`: the span, the region, the shape of the answer and the sources to leave
  out, each in plain words.
- `chat`: the room the result goes to, by chat id; default: this turn's room.
- `mode`, `into`, `message`: accepted and ignored.

```
bmo use bmo/search --json '{"query": "Which GPUs support FP8 inference?", "depth": "thorough", "shape": "a table"}'
bmo use bmo/search --json '{"import": "https://example.org/page"}'
```

## Refusals

An answer with `isError: true` is a refusal; its text says why. Nothing was filed or sent.

| Refusal | What to do |
|---|---|
| `item #N is already filed` | Pass no `todo`. The item waits in its queue; read it with `bmo/todo_show`. |
| `this call names no agent to file for` | Call it from a turn's session; a call outside a turn cannot file. |
| `the agency's address is set nowhere` / `the agency's token is set nowhere` / `... could not be reached` | The agency is down or not set up on this machine. Say the job could not be filed. |
| `no-turn` | The session carries no turn now. Call it inside a turn. |
| `agent-unnamed` | The text lists the role's agents. File the item with `agency/file_item`, naming an agent in its labels. |
| `unknown-agent` / `no-candidate` | Pass a `model` an agent of the role runs, as the text lists, or file with `agency/file_item` naming the agent. |
| `steps-unchecked` | The text names the steps' check and its mark. File the item with `agency/file_item`, passing that mark as `stepsCheck`. |
| `unknown-repository` | Pass a `worker` the job service holds, or none for host work. |
| `foreign-repository` | That repository is not on this side. Leave `worker` out, or ask the owner. |
| `label_value_unknown` | The text lists the allowed values. Pass one of them as `model`. |
| `upstream-failed` | The job service refused or failed; the text says why. Fix what it names, or say the job could not be filed. |
| `depth is "..."` | Pass `depth` as `basic`, `thorough` or `exhaustive`. |
| `nothing was asked` | Pass `query` or `import`. |
| `this call names no room for the result` | Pass `chat`, the room's id. |
| `this call was handed no call-back socket` / a refusal from `research/run` | The research unit could not be asked. Say the search could not start. |
