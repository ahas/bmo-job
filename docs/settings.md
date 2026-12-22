# Settings

The service reads one TOML file of settings when `bmo-job serve` starts. Nothing a deployment chooses stands in
the code: where it listens, the tokens it takes and the callers they name, whose approval opens a draft, and the
labels whose items open by themselves and the database it keeps its members in come from this file.

## Where the file is

- **The path in `BMO_JOB_SETTINGS`,** where that variable is set and not empty.
- **Otherwise `settings.toml` in the working directory.** That file is the deployment's own and git ignores it.
- `settings.example.toml` at the root is the checked-in example, and loads as it stands.

## What the file holds

Two sections required, `[server]` and `[database]`, and four optional, `[callers]`, `[accounts]`, `[unattended]`
and `[questions]`. A key the service does not know is refused, so a misspelt setting fails at start rather than
standing silently at a default.

### `[server]`

| Key | What it holds |
|---|---|
| `listen` | The address and port the service listens on; port 0 takes a free port the system gives, which the service says as it starts (docs/cli.md) |
| `token_file` | The file holding the shared bearer token, which a request may carry and which names no caller; its surrounding whitespace is dropped, and a file holding no token is refused |

### `[callers]`

One table for each caller with a token of its own, keyed by the caller's name: 1 to 64 letters, digits, dots,
underscores and hyphens. A request carrying a caller's token is that caller's, and an approval it gives is
recorded under that name (docs/api.md, "Approvals").

| Key | What it holds |
|---|---|
| `token_file` | The file holding the caller's bearer token, read as `[server] token_file` is; a token that is the shared one or another caller's is refused |
| `supervises` | Whether the caller supervises the work: `true` lets it settle a question put to the supervisor, ask a person, put such a question to a person instead and take one back, and bars it from settling a question put to a person (docs/api.md, 「The addressee」), lets it permit a merge and make a close of its own (docs/api.md, 「Where its closes stand」); left out it is `false`, the caller answers for a person, and a close it makes merges only a commit somebody permitted |

No caller is marked as an approver. An approval opens a draft where the call is made for a person who holds
`editor` on the item, and is a recommendation where it is the platform's (docs/api.md, "Access").

A deployment marks as supervising the caller whose token the supervisors of its work carry, and no other. Every
caller it leaves unmarked, and the shared token, answers for a person: the console a person answers from among
them. A deployment that marks none has no caller that settles a question put to the supervisor or asks a person, so
every question stays with the supervisor until it is withdrawn or its recommendation settles it, and no caller but
a hand one permits a merge, so nothing any job wrote can reach a main branch. The caller a job's own run carries is never a marked one: the
shared token is what a run is handed, and a worker's close is bound by it to what its review examined.

### `[accounts]`

The account service the service asks who reaches what (docs/api.md, "Access").

| Key | What it holds |
|---|---|
| `address` | The account service's base address |
| `token_file` | The file holding the bearer token the account service takes for its relation routes, read as `[server] token_file` is |

The service calls it under its own key, the file `env/identity/job.token` of the data root, which the deployment makes
once; where that file is not read, the service says so as it starts, declares no relation and calls the account service
with the bearer alone. The key is also what the service asks the account service about when a unit calls it under
one (docs/api.md, "Access").

It is read in console mode alone (docs/api.md, "Access"). Left out there, nothing is asked: every call made for a
person is answered 503 `access-unchecked`, and the platform's calls pass as before. In standalone mode the section
is not read, its token file included.

### `[unattended]`

The labels whose items need no approval, each a key at a value. An item raised carrying one opens at once, with a note that it opened by
itself under this setting (docs/api.md, "Unattended labels"). Left out, every item is raised a draft.

| Key | What it holds |
|---|---|
| `labels` | The labels, each `key=value`, matched where an item's labels hold that key at that value, as the `label` filter reads that shape; an entry with no `=`, an empty key or an empty value is refused |

A deployment names here the work a worker takes up and settles on its own, such as the review of a pull request a
worker holds, which is filed with the label `lane` at `pr-review` (docs/base-libraries.md, "The road").

### `[questions]`

How long a question waits on whoever holds it (docs/api.md, 「Questions and replies」).

| Key | What it holds |
|---|---|
| `wait_ms` | The question wait, 1 000 to 86 400 000 milliseconds; left out, 60 000, a minute. On a question the supervisor holds, the supervisor is told it fell due once this long has passed and has as long again, after which its recommendation settles it; a question put to a person waits on him this long where its ask or the supervisor's move names no shorter wait, and its recommendation then settles it. A value outside the range is refused at start |

It binds every caller alike: an ask or a move naming a longer wait is held to it, and a question the supervisor
holds is never paused, so no caller keeps a question waiting longer than the deployment says.

### `[database]`

| Key | What it holds |
|---|---|
| `url` | The SQLite database the service keeps its members in, as an address starting `sqlite:`, for example `sqlite://job.db?mode=rwc`; any other address is refused. Its tables are made where it has none (docs/schema.md) |

## The tokens an install makes

The install declaration names five tokens, each a file under the data root that the deployed settings name by its
path: `job.server`, the shared token, in `job/tokens/server.token`, and one per caller, `job.agency`,
`job.receiver`, `job.console` and `job.review`, each in `job/tokens/<caller>.token`.

- **The install writes each as `sk-bmo-` followed by 64 hexadecimal digits,** so the platform's secret shapes find
  it by its prefix. It never rewrites a token file that stands, and the service compares the whole value, so a
  token made before in another shape keeps working.
- **`bmo install --rotate <token-name>`,** such as `bmo install --rotate job.agency`, makes one anew: it writes the
  file, carries the value into every install-declared settings and line file that holds the old one, and restarts
  each live repository reading it, this service among them, since its settings name the file.
- **Each caller's copy stands in its own install-declared settings,** so the rotation reaches it: the agency holds
  `job.agency`, the receiver `job.receiver`, the web console `job.console` and the review `job.review`; a unit
  handed the shared token holds `job.server` the same way. A copy a person put anywhere else is not reached and is
  changed by hand.

## What the code fixes

The spans and bounds docs/api.md states are the service's contract, not a deployment's choice, so they stand in
the code: the page sizes, the longest an answer is held open, a lease's and a subscription's span, the event
window, and webhook delivery's wait for an answer, its retries, the failures that move a subscription to `failing`
and the pace a failing one is tried at.
