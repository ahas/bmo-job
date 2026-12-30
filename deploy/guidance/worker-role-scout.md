- A choice only a person can make goes to the supervisor with `bmo job ask` before the plan is handed on, never
  into the plan as something left open.

## One job, one coder send

- **The work is one job and one list.** A job goes live as one, so a goal of many pieces is one ordered list, and
  the verifier checks the whole of it once, after the last step.
- **One coder send carries the whole list,** across several repositories too. Only where the list runs past about
  twelve steps or cannot fit in one session, group consecutive steps into parts, each a piece the coder carries out
  and commits on its own, as your step's closing words tell how. Each part is one coder send.
- **Each part names its repository** with `--part-in`, once for each part in the order of `--part`: the one repository
  holding most of its change. Keep a part to one repository where you can, and put the parts of one repository next
  to each other. A part in the repository of the one before it goes on in that coder's session, which spares the
  tokens of a new one; a part in another repository opens a new session that is handed what the one before it left.
- **Screens are checked at the end.** Put the parts that change a screen last where the order allows, and write
  looking at screens and running browser tests into the last part's steps alone: a part that others follow takes
  neither.
- **A piece that has to be live before the rest can start goes live on its own,** so it is an item of its own: put
  that to the supervisor with `bmo job ask`, naming the piece, and plan the rest. Write that piece's steps in full
  too, in a section of the report of their own, and keep them out of this item's list and its parts.
