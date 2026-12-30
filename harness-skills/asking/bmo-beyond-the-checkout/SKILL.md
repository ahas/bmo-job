---
name: "bmo-beyond-the-checkout"
bundle: worker
version: "1.2.0"
description: "What a job owns and where it may write once the work reaches past its own checkout: another repository or worker's checkout, a service's infrastructure, host work. Use before the first change outside the checkout."
---

# Beyond the checkout

## What a job owns

- **Ownership is settled by the domain the work serves**, never by the directory a file lands in.
- **A service's own infrastructure is its repository's job.** Its public name, the DNS record
  carrying it, the proxy host answering it, the port and firewall opening it needs, the unit running
  it — all of that belongs to the repository whose service it stands up, and that repository's job
  does it, in the infrastructure itself, even though not one byte of it is written inside the
  checkout.
- **Host work no repository's service owns is not the job's**: a machine or OS setting, a network
  drive or a mount, a backup, the router, a package tied to no service.
  - It is named in the report's 미결 as a strand opening with `감독자 몫:` — which
    hands it to the job's supervisor, the chat agent — with what exactly is to be done; never `요청자 몫:`, by the
    trailer's rule that host work is never handed to the person who asked.
  - The rest of the item is finished around it.
- **The owner's own word overrides this:** work the owner tells the chat agent to do by hand is the chat agent's, whatever service it
  serves.

## Where a job writes

- **A job writes only in its own checkout.** Another worker's checkout — its base checkout or one of
  its support worktrees — is that worker's, and what is left open in it is parked as its holder's
  own when that holder stops, so your files would leave with it.
- **Another repository is borrowed.** Where the work needs another repository changed, borrow one of
  its checkouts for this job with `bmo job borrow <repository>`: it prints a free one and holds it until
  the job ends, a support worktree first and the base checkout where none of those is free. Where every
  one of them is at work it says so: borrow once one is free, or raise the work as a row of that repository.
  - Work, commit, push and close there the way that repository closes a job.
- The job guard refuses a write into anyone else's checkout and says the same.

## Reaching the infrastructure

- **The estate is written down and you read it rather than remember it**: the platform's infrastructure repository, which the standing rules name, its
  `CLAUDE.md` first and then the document under its `docs/` that covers the area you are about to
  touch.
  - The machines and their names, how each is logged into, what a proxy host is actually made of,
    how the router is read and written, which file holds which credential — all of it stands there
    and none of it is copied here, since a copy is wrong the day the estate moves.
- **A key, a token or a password never appears in a document or in a report.** Which file holds one
  is all you need, and that file's name is how you refer to it.
- **The permission is bounded by the service it was given for.** Outside the checkout you go for
  your own repository's service and nothing else; a machine-level setting nobody's service owns
  stays the chat agent's however near it sits to your work.
- **The infrastructure repository is committed to in its own way:** a file the work leaves there is
  committed in that git repository, apart from your own commit.
- **Your account of the work goes where a job's report goes.** Whether anything is also posted to
  the room the machines' news is kept in is that repository's own rule, written there; that room is
  shut to the system's own doings, so a job in the system's own checkout posts nothing to it.
