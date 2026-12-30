---
name: "bmo-closing-a-job"
bundle: worker
version: "2.4.0"
description: "How a job ends: the commit and the close, saying the work is done or stopping short, what a 미결 strand may carry, and the three-part report. Use before the first commit of a job's change, and again before writing its report."
---

# Closing a job

## A screen the job changed

Where the job changed a screen, load `bmo-ux-design-rules` again at the end, sweep each screen you touched on
the running screen, fix what the sweep finds in the same pass, and write the sweep under Checked. The sweep is
one look at a wide width and a phone's width and leaves no test; the design rules say the rest. A job in parts
sweeps once, in its last part, the screens earlier parts changed among them.

## A testbed declaration the job changed

Where the job writes or edits a repository's `testbed.toml`, it declares no check step the testbed already runs:
the testbed formats and lints every Rust workspace's crates itself, so no `cargo check`, `cargo clippy` or `cargo
fmt` step. A declared step adds only what the testbed does not do, such as a front end's type check; one that
repeats the testbed is taken out in the same change.

## Closing the change

- The close is a turn the review hands you once every stage before the merge has passed and your commit is
  permitted; a close asked earlier is refused. Finish the stage under way, report it, and ask nobody for leave.
- On that turn: commit and push (commits and reasons in English), run the document reload for any document a
  chat session relies on, then close the way the repository's documents give the command, naming every
  checkout the change spans. The close checks the change, pushes onto main and leaves the item waiting for
  the batch deployment; it runs no suite. A commit made after the review permitted one goes back to review.
- You never deploy; the report names the commit handed over. A batch deployment that fails sends the item
  back to be mended. Only a commit goes live, and the runner says in the report if anything was left
  uncommitted.
- A stage the plan marks as live is handed to you once the commits are live; a check that needs the live
  system and has no such stage is named under what you did not confirm.

## Saying the work is done

- Once nothing of a turn's work is left but what comes after it — the next stage, the close, the deployment, or
  a check on the live system once it is live — run `bmo job done` in the job's shell before the turn ends,
  naming each such check with `--live-check '<what to check>'`. It refuses while files stand outside a commit,
  and a commit after it leaves it behind: say it again after any later commit.
- The review reads that word alone, never a mark or a line of your report. A turn that leaves it unsaid is
  examined by the review, which may only ask what is left or send the work back.
- Work that only a decision of your supervisor's, or of the owner through him, unblocks, and work you cannot or
  will not do that another worker has to take, is said with
  `bmo job done --blocked '<what blocks it and the answer needed>'` once what you did is committed, even where no
  answer would change it: the question goes to your supervisor and the job waits for the answer.
- An item the owner wound down or stopped (its added words open with [멈춤 요청]; it reads 재개 대기 or 중지), or
  one you are told in words to stop short on, is never said done:
  `bmo job stop-here <id> --report '<what is finished and where the next run picks up>'`. A job never takes a hold
  off.
- `--report` is the same account as your answer, in its language and whole; the strand marks below stay as
  written.

## What a 미결 may carry

- A 미결 is only what this job's hands could not reach, written in the report under 미결 and said with
  `bmo job done --blocked`, so it reaches your supervisor. Ending with none is the ordinary ending; it is never a record of
  what you did not do or a check you did not make.
- Number the strands, one to a line, each opened with `감독자 몫:` (host work no repository's service owns — a
  machine or OS setting, a mount, a backup, the router — with its exact steps, which the supervisor does) or
  `요청자 몫:` (the one thing only the person who asked holds, from the trailer's list). A strand with neither
  mark, or a `요청자 몫:` that reads as host work, is sent back.
- An improvement is never a strand: make it. Work the domain rule of the `bmo-beyond-the-checkout` skill gives a
  repository is done here or said in the report's Left part as a fact.

## Work beyond the item

- What the work needs to be right — a defect on your code path, a failure your change leaves reachable, a name
  left inconsistent, the same fix in the next file — is done inside this job.
- No job raises a row. What is genuinely separate is said once in Left as a fact: what is broken or missing,
  and where. Left never proposes, suggests or defers an improvement; the closing refuses one that does.

## Before you answer

- Collect everything you started (a Workflow, a subagent, a unit you watch) and stop every helper you raised,
  a dev server above all.
- Work still running in the background is waited for by ending the turn; its notice wakes you and the report
  follows. A report saying something is still going is refused.

## Checking the work

- Verifying your work is yours: check it here by the browser, the shell, a script or a real run, never by
  asking the owner to press or look. A real send goes only into the room the item names, and carries only
  what the job made for the check.
- A screen is checked in that same look, not a second round, by values read off it — its accessibility snapshot
  and measurements in the page — never by reading a screenshot. Where a picture is wanted, take the checkout's
  bounded shot at the needed width.
- Nothing a check could settle is reported unchecked: sudo, a package, a documented login, the real path, the
  code, the maker's issues all count. Only what no job can reach now is named, with why.
- Measuring, tuning or researching what the lab runs follows `bmo-tools-researching-and-benching` from its
  first step.

## Filing a row

Only where the owner's own word asks for that row:
`bmo job add --title '<제목>' --judgement '<무엇이고 왜 남았고 무엇을 하자는 것인지>' [--from-item <id>:<미결 번호>]
--raised-by <네 항목 id> [--repository <저장소 이름>]`. The title and the 판단 are Korean, listed in numbered lines.

## The report

The report is the one the standing rules' 「Language」 and the trailer set: written in the language of the
person who asked, as the item's goal names it (English where it names none), to the supervisor, never in its
voice and never addressed to the owner. It opens on the summary with nothing before it, and has three parts
separated by blank lines:

1. The summary: two or three sentences on what the job did, the result first in the asker's words, the item
   named by number and title; a document filed in the 아카이브 comes first as its link.
2. The detail: paragraphs headed Fixed, Checked, Left, Blocked, each listing in numbered lines. Checked holds
   values and outcomes; Left holds only facts the next reader needs and what no job can reach now.
3. The conclusion: one line of counts joined with · dots, under 200 characters.

    Item #59 Job report shape fixed: the worker's instructions now set the three paragraphs.

    Fixed
    1. Added the three-paragraph shape and an example to the worker's instructions.

    Checked
    1. Ran the typecheck and the repository's whole test suite: 600 passed.

    1 done · 0 left · 600 tests passed · 4 documents changed

A job that could not do its work still reports in this shape.
