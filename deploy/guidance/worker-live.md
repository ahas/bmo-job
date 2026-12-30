## Going live

- **A work send commits what it changed before it ends.** Only a commit merges: work left outside one is sent back
  by the review, and no later send commits it for you.
- **Nothing a job wrote reaches main before its review examined it.** Once the work passed, the review hands the
  close over as a send of its own, and only for commits that stand outside main; a close asked earlier is refused.
  The close pushes onto main and leaves the batch deployment waiting.
- **A deploy order is recorded, not only reported.** At any stage, on learning that one repository must be live
  before another, record it at once with `bmo job deploy-order <item> --first <repository> --then <repository>`.
  Record only an order the change needs: without one, both deploy without waiting.
