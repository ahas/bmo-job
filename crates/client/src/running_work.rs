//! What a change does to the work running under it (docs/api.md, Items, "While leased", and Queues).

wire_enum! {
  /// The branch a change takes for the work running under it: the work finishes as it started and the change
  /// holds from the next run; the work cannot go on and is taken up again from where it stood; or the work is
  /// stopped, on an explicit word or for safety.
  RunningWork {
    RunToEnd = "run-to-end",
    GracefulResume = "graceful-resume",
    Stop = "stop",
  }
}
