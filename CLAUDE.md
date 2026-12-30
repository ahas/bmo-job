# Working in bmo-job

These rules hold every change to this repository.

## The documents come first

- **A document is optional.** Where one is written, it states concise structural facts and goals only, as
  "feature A works through B"; an existing one that says far more may be cut down to that.
- A document states what is true now: no change history, no rationale told through an earlier
  design, no pasted source, signature or config fragment, and no file-and-line pins.
- A document names no file outside this repository. Another unit is named by its name, and what it
  keeps is its own documents' to state.
- Every document a comment or a document cites, and every section it cites by name, exists.

## Boundaries

- **The service is middleware:** it stores and serves, and never executes. Its outgoing calls are a delivery
  to the address a subscriber registered and the account service's relation routes, which judge who reaches what.
  It keeps no access rule of its own. The routes it serves are listed in
  its API document, and the OpenAPI document is generated from the client's types.
- **Dependencies:** crates from the registry pinned in the workspace manifest, crates of this
  repository by a path inside it, and among other repositories only the base libraries
  `bmo-app-call`, `bmo-app-openapi`, `bmo-app-testing`, `bmo-app-transport`, `bmo-chat`, `bmo-chat-client`,
  `bmo-app-service`, `bmo-text` and `bmo-ui`. Another unit is reached over HTTP on the road the transport
  gives it. The dependency check in `tests/` holds this.
- **A base library's missing part is changed there, not copied here.** The road a job takes, and the
  rule its pull request keeps, are in `docs/base-libraries.md`.
- **No lookup table standing in for polymorphism.** A value that differs per member belongs to that
  member.
- **No hand-written parser for a general format.** TOML, JSON, markdown, command lines and their kin
  are read by a maintained library.

## Language

- Everything in this repository is English: code, comments, strings, tests, documents, commit messages
  and branch names. The Korean the code itself reads, and the test input that reaches it, stay, written as
  Korean and never behind an escape; the testbed's `language` quick check holds every code file to
  `docs/language-ledger.json`, which counts the lines each file holds. docs/checks.md states which lines those
  are and why they stay. The README's Korean, Japanese and Chinese translations at the root
  (`README.ko.md`, `README.ja.md`, `README.zh-CN.md`) are the one exception, beside the Korean words the agents'
  guidance (`deploy/guidance/`, `harness-skills/`) has them write or read.
- What the service answers is an English sentence for a person or a status code and a snake_case code
  for a machine. Words a person reads in another language are the web console's language packs.
- No personal data: no user names, home directories, machine names or names of any agent. The testbed's
  `personal-data` check holds this over every tracked file, and the contract check holds the API, its tools and the
  skill free of every caller's concepts. `docs/PERSONAL-DATA.md` states the rule and the values it allows.

## Layout

- Only Cargo manifests at the root, which `tests/layout.rs` holds, and no directory named after its parent,
  which the testbed's `layout` check holds.
- Tests live in `tests/`: the root package's in the root `tests/`, a crate's in its own `tests/`.

## The stages of a change

1. **Writing:** the only check is `cargo check --workspace --all-targets`, on the narrowest crate that
   is cheaper.
2. **Review:** read the whole diff against the document governing it, then `cargo fmt --all --check`
   and `cargo clippy --workspace --all-targets -- -D warnings`.
3. **Verification:** the tests of the crates touched, then `cargo test --workspace` and the package's
   `bun run check` once, output written to a file and the file read.

A change is not done before stage 3 has passed. A change to the contract writes `docs/openapi.json` and the
package's generated types again (README.md, "Commands"), and the checks fail until it does.

## Closing and deploying

- A job commits its own steps to this repository and never deploys.
- bmo-testbed deploys this repository by `testbed.toml`; the service runs as `deploy/bmo-job.service`,
  `bmo-job serve` out of the deploy tree (docs/deploy.md). A change to what a release holds, the service's
  unit or its start line changes `testbed.toml`, the unit and docs/deploy.md together.
