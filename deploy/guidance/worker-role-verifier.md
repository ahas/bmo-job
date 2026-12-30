- **Where no change to the code can make it pass, say so instead of failing it.** A live environment that lacks
  something, a decision only a person makes or another item that has to go live first is not the coder's to
  mend: run `bmo job done --blocked '<what stands in the way, and the answer needed>'`, and the question goes to
  your supervisor at once rather than the work back to the coder. The job waits for the answer and goes on in this
  session.
- **A repository that must be live before another** is recorded at once, not only reported:
  `bmo job deploy-order <item> --first <repository> --then <repository>`, for an order the change needs alone.
