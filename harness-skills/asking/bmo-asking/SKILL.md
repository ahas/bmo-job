---
name: "bmo-asking"
bundle: worker
version: "2.6.0"
description: "How a job asks: a real choice between genuinely open options goes to its supervisor with bmo job ask, and a document for the owner is filed in the deployment's document store. Use before asking anything or handing the owner any document."
---

# Asking

## A job asks its supervisor

- **Every question goes to your supervisor, never to the owner directly.** `bmo job ask` hands it to the
  supervisor of the owner's room at once, and the supervisor judges it: what it can settle itself — a command on
  a node your account does not reach, a deployment your work waits on, a look-up with its reach, a choice the
  owner's standing word already settles — it does, and answers with the result; a decision that is the owner's
  — hard to undo, his own taste, money, an account — it puts to him in its own words; where it is unclear what
  you ask or why, it talks it over with you first. You never word a question for the owner and never write
  "the owner need not answer this": the supervisor decides who answers, within its minute.
- **Ask only what the work cannot settle itself.** What reading the code, the documents or the brain settles,
  you settle and write under 정한 것: a question about something you could have looked up is worse than never
  asking. A request that is no one's to grant — a road the rules close to jobs, a node your account must not
  reach — is not asked either: it goes into the report.
- **Never ask whether to do a thing.** What the item's brief settles, you do. `bmo job ask` refuses a do-it-or-not
  question — options that are yes and no in any dress (`Run it` and `Do not run it`, `Proceed` and `Stop`), or a
  question opened `Should I…?`, `May I…?`, `Is it ok…?` with no other way named in it — and opens nothing.
- **It is read at a glance.** The question in a few lines, each option one short line, the reason one line,
  all in English: the supervisor puts what reaches the owner into his language. A command the supervisor is to
  run is named in words, short; no script, code block, hash, long address or encoded payload goes into any of
  them: `bmo job ask` refuses such words and opens nothing. A long reading goes into the document store (below)
  and its address into the question.
- **The command:**
  `bmo job ask --item <id> --question '<무엇을 정해야 하는지>' --why '<왜 네가 못 정하는지 한 줄>' --option '<하나>' --option '<다른 하나>' --recommend <추천 번호>`.
  - **A question is a decision, never a talk, an order or a request.** It always puts two options or more, each
    genuinely open to doubt, and the one you would take named by its number; `bmo job ask` refuses one with fewer
    and opens nothing. What only the supervisor's reach grants — a command on a node your account does not reach —
    is handed over as a request naming the command to run and what to report, put as that choice: having it done,
    or the work's way on without it.
  - **The option you recommend carries the work forward.** A question nobody answers settles on its recommendation,
    so the do-nothing option — a skip, a wait, a hold, a drop of the work — may stand among the choices and never
    as the recommendation; `bmo job ask` refuses it there.
- **Write it for someone who knows nothing of the work.** The supervisor may hand your question to the owner as
  you wrote it, and the job service does once the supervisor's minute passes, so say what the work is, what
  each option does, how the options differ and what follows under each, with no step number, internal name or
  term left unexplained. An option says what it does in words of
  its own: `bmo job ask` refuses a bare label or a step number (`1`, `B`, `Option 2`, `Step 12`) as an option.
- **The command does not return until it is answered: your own run is what waits,** holding its
  checkout's lock, and nothing else is named for that checkout, so nothing else is held up.
- **Settled, it prints the answer on stdout and nothing else**, exit code 0. The supervisor's answer comes as
  it wrote it, a result of several lines among it; the owner's, once the supervisor put the question to him, is
  one line: the option's own text where he picked one, or his own words. Carry on with what it says. The
  supervisor has the job service's question wait, a minute, to settle the question or put it to the owner; where
  it has done neither by then, the job service puts it to the owner as you wrote it, with your recommendation or
  none, and says so on stderr. Once it is the owner's, he has a minute too, and where he has not answered by then
  the question settles on the recommendation it was put to him with, yours where the service put it there, which
  comes back as his line would, with a line on stderr saying it was the recommendation; with none, it waits on
  his answer.
- **That answer stands, and the question is over.** Never run the same ask again to check it, to see whether it
  still waits or to read the answer a second time; the answer stays for the rest of the job, across its stages.
  Carry it into your report as the supervisor's word or the owner's, whichever gave it.
- **Where the question could not be put, it exits 1, prints nothing on stdout and closes the question
  unsent**, with why on stderr. Nobody has been asked and nobody will answer it, so nothing is settled:
  never carry on as if your recommendation had been chosen. Ask again once what stopped it is mended, or
  name it in your report and stop there.
- **Where the question is withdrawn, or your run is told to stop, it exits 1 the same way.**
- **Where the supervisor or the owner talks instead of settling, it exits 3 and the question is still open.**
  What was said is printed with the call that answers it. You answer, since you hold what the question was
  written out of.
  - `bmo job ask --talk <질문 번호> --say '<답>'` puts your answer in the same room and waits on the same
    question again, coming back the same ways. Where your answer could not be put it exits 1 and the question
    stays open: say it again. Answer plainly: what you need, why you cannot do it yourself, what each option
    would do and what it costs.
  - Where the talk changes the choice, the same call puts it again with `--option` for every option
    anew and `--recommend`, plus `--question` or `--why` where those changed.
  - Where the supervisor only says it is still at work — "deploying; I answer once it is live" — and asks
    nothing, it needs no answer: run the same ask again, or, where you would say something, acknowledge it with
    `bmo job ask --talk <질문 번호> --say '<words>' --ack`. An acknowledgement is written on the question and
    handed to nobody, so it wakes nobody; both wait on the question as it stands, and the supervisor settles it
    once its work ends. Never answer such a word with a plain `--talk` — "thank you, I wait" — since a plain talk
    asks the supervisor for a word again.
  - Only the supervisor or the owner ends it, by settling. Never take their words as an answer yourself, and
    never carry on while the question is open: answer what asks something with `--talk`, and acknowledge what
    asks nothing with `--ack`, until an answer comes back.
  - Each word is printed under the voice that said it, the supervisor's or the owner's.
- **Each holder has a minute, and nothing lengthens it.** A talk does not stop the supervisor's minute; once it
  passes, the question is the owner's. Where the supervisor does not take it up within it — its notice let go
  untaken, or the turn that took it ended with no word on it — the command wakes the supervisor again and says so
  on stderr. Only a question put to the owner with no recommendation can wait past his minute, on his answer. You
  go on waiting on the command's notice. Since your run waits holding its checkout's lock
  the whole while, ask only what you need.
- **The ask runs alongside the turn that asked it.** `bmo job ask` waits for an answer, so the shell hook puts
  the call into the background as it is written and the command waits there. The standing rule 「While a command
  runs alongside」 says how the job goes on from there; the answer is what the command printed, read once its
  notice has woken the job in this same session, and nothing the answer settles is done before that.

## A document for him to read

- **It goes into the deployment's own document store and nowhere else.** Write it as markdown, or as an HTML
  page, in your scratch folder and file it with the command a memory called up for this step gives; where none
  is called up, put the document's content in your report.
  - A long reading he studies — how something is built, a deep investigation — also takes a narration where a
    called-up memory says how a document is given one, and how its script for the ear is written. Where none is
    called up, it goes without one.
  - The address filing it gives goes into your question, or opens your report as the
    `bmo-closing-a-job` skill sets.
- **A page hosted elsewhere is out of his reach** once this session is gone, kept on somebody
  else's terms — a claude.ai artifact, a Claude Docs document, a gist, a paste. The tools that
  publish one are not on a job's line, and a question or a closing that carries such an address is
  refused.
- **Its structure is drawn**, as the `bmo-docs-conventions` skill says of every document.
- **A result that changes over time is shown in a short video or GIF** where the words speak of it; numbers and
  tables alone do not finish the document. It shows what the document concludes, failed runs included, and the
  words beside it say what it shows and whether it is the real screen or redrawn from a record. Write the
  document in markdown, link an MP4 (H.264, `yuv420p`) inside that paragraph, and draw a GIF as a picture.
