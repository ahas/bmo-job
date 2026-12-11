# Repository checks

These checks hold the repository's own rules. Most are tests of the root package, so the workspace's test run
carries them and a change that breaks a rule fails like any other test; where the testbed holds a rule
instead, the section says so.

## The code holds no language but English

- **What holds it:** the testbed's `language` quick check, enabled in `testbed.toml`, reads every code file of
  the repository and fails a file holding more lines with a letter that is not English than
  `docs/language-ledger.json` allows that file. A file the ledger does not name is allowed none, and settling
  the ledger only ever lowers it.
- **Why it holds:** the service answers in English sentences and codes. Words a person reads in another
  language belong to whoever shows them.
- **What the ledger is for:** the Korean the code itself reads, and the test input that reaches it, stay. They
  are written as Korean, never behind an escape, and the ledger names the file and how many such lines it
  holds: the status words of the export the importer reads, and a test's sample of them; the words and the
  commit messages a close refuses for holding Hangul; a report kept exactly as written in the requester's
  language; the letters of another script a title's script gate is tried with. A line is added to the ledger
  only with that reason, and a line taken out of the code lowers it.

## No personal data

- **The rule:** `docs/PERSONAL-DATA.md` states what the repository may not hold, where a value goes instead,
  and the values it allows.
- **What it reads:** every file in the repository, at any depth, skipping build output, git's directory,
  installed packages and a deployment's `settings.toml`.
- **What fails:** each of these, with every line named by file, line and what was found there:
  - a home directory: a Unix-like `/home/`, `/Users/` or `/root/` followed by a name, or a Windows path's
    `Users` folder followed by one;
  - an email address, other than the address the rule allows;
  - a telephone number written in groups, with an optional country or area code;
  - a credential: a long value assigned to a token, key, secret or password name, and the shape a vendor
    gives its keys;
  - a private network address in the RFC 1918 ranges or the link-local range; a loopback address is
    neither and passes;
  - the name of the machine the check runs on, as a whole word in any case.
- **The check keeps no list of personal terms:** it matches shapes, reads the machine's name where it stands,
  and allows only the values the rule names.

## The contract names nothing of its callers

- **What it reads:** the OpenAPI document the code generates, its tools among it, and the `bmo-job` skill.
- **What fails:** a word that names a unit's caller or a concept only a caller holds: an agent, the agency, a
  worker, a room, the owner, a persona, the receiver, the console. Callers are the caller's own
  opaque `scope`, `<role>Name` and `labels`.

## The committed contract is the generated one

- **`docs/openapi.json`** is compared with what the code generates; a difference fails, and `bmo-job openapi`
  writes it again.
- **The tools** are exactly the draft's twenty-two, in its order, each calling a route the document states.
- **Every stated route is served:** a request on each answers with anything but `no-route`.
- **The TypeScript types** in `package/` are compared with what openapi-typescript generates from the committed
  document, by the package's own test; `bun run generate` in `package/` writes them again.

## The declared relations

- **`relations.toml`** is the file the binary declares: every line reads with its `why`, its object stands in
  `job/`, its subject is one a declaration takes, and a whole kind takes only the relations a kind takes.
- **A key is judged by the account service,** a stand-in of the tests': a key it does not know or one that holds
  less is refused, one that holds what the call needs passes, and so does a unit acting for a person it acts for.

## The layout

- **Only Cargo manifests at the root.** A manifest of any other build tool at the root fails.
- **No directory named after its parent,** at any depth, the root's own name included. Build output, installed
  packages and the git directory are skipped.

## Dependencies

- **What it reads:** every `Cargo.toml` in the repository, through a TOML library, and every dependency table
  in it: the normal, development and build tables, their per-target forms, the workspace's shared table and
  each patch source's table.
- **A path dependency stays inside the repository,** a base library's alone excepted. Any other whose path
  resolves outside the root fails. A dependency taken from the workspace is checked where the workspace's
  shared table names it.
- **No other unit's crate.** A dependency named `bmo-` something fails unless it is one of the base libraries
  `bmo-chat`, `bmo-chat-client`, `bmo-app-service` and `bmo-ui`, or a crate of this repository reached by a
  path inside it. The name read is the package's own where a dependency renames it.
