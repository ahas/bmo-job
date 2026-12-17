//! Where an item's closes stand, moved through the real server (docs/api.md, 「Where its closes stand」): the
//! phases only walked in order, the permission given by the caller that examines the work alone, a hand close
//! bound to no review, the record listed by phase, the order one call leaves its repositories in, and one
//! repository's two names kept as one entry.

use crate::support;

use bmo_job_client::{
  ClientFailure, Close, CloseMove, ClosePhase, ClosesMove, ItemQuery, ItemState, NewItem,
};

use support::Service;

/// An item with nothing written on it yet.
async fn item(service: &Service, title: &str) -> i64 {
  service
    .client()
    .create_item(&NewItem {
      title: title.to_owned(),
      goal: "the goal".to_owned(),
      queue_name: "todo".to_owned(),
      ..NewItem::default()
    })
    .await
    .expect("the item is raised")
    .id
}

fn closed(repository: &str, phase: ClosePhase, commit: Option<&str>) -> Close {
  Close {
    repository: Some(repository.to_owned()),
    phase,
    commit: commit.map(str::to_owned),
  }
}

fn asked(repository: &str, phase: Option<ClosePhase>, commit: Option<&str>) -> CloseMove {
  CloseMove {
    repository: Some(repository.to_owned()),
    phase,
    commit: commit.map(str::to_owned),
  }
}

async fn move_one(client: &bmo_job_client::JobClient, item: i64, move_of: CloseMove) -> Vec<Close> {
  client
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![move_of],
      },
    )
    .await
    .expect("the move lands")
}

/// The code and the status a refusal answered with.
fn code_of(failure: ClientFailure) -> (u16, String) {
  let status = failure.status().expect("the service answered");

  (status, failure.code().expect("the refusal names its code").to_owned())
}

#[tokio::test]
async fn nothing_merges_without_a_permission_and_only_a_supervisor_gives_one() {
  let service = Service::start().await;
  let job = service.client();
  let item = item(&service, "a job's own change").await;

  // The close of a job's run: the shared caller, which the settings leave unmarked.
  assert_eq!(
    code_of(
      job
        .move_closes(
          item,
          &ClosesMove {
            closes: vec![asked("web", Some(ClosePhase::Testing), None)]
          }
        )
        .await
        .expect_err("nothing stands open")
    ),
    (409, "close-ordered".to_owned()),
    "a close with no permission is refused before it checks"
  );
  assert_eq!(
    code_of(
      job
        .move_closes(
          item,
          &ClosesMove {
            closes: vec![asked("web", Some(ClosePhase::WaitingBatch), Some("aaa1"))]
          },
        )
        .await
        .expect_err("nothing stands open")
    ),
    (409, "close-ordered".to_owned())
  );
  assert_eq!(
    code_of(
      job
        .move_closes(
          item,
          &ClosesMove {
            closes: vec![asked("web", Some(ClosePhase::Open), Some("aaa1"))]
          }
        )
        .await
        .expect_err("a job permits nothing")
    ),
    (403, "close-supervisor".to_owned()),
    "only the caller that examines the work permits a merge"
  );
  assert!(job.closes(item).await.expect("the record reads").is_empty(), "nothing was written");

  // The review reaches the close and permits the commit it examined; the close then walks the phases.
  let review = service.supervisor();

  assert_eq!(
    move_one(&review, item, asked("web", Some(ClosePhase::Open), Some("aaa1"))).await,
    vec![closed("web", ClosePhase::Open, Some("aaa1"))]
  );
  assert_eq!(
    move_one(&job, item, asked("web", Some(ClosePhase::Testing), None)).await,
    vec![closed("web", ClosePhase::Testing, Some("aaa1"))],
    "a move that names no commit stands at the permitted one"
  );
  assert_eq!(
    move_one(&job, item, asked("web", Some(ClosePhase::WaitingBatch), Some("bbb2"))).await,
    vec![closed("web", ClosePhase::WaitingBatch, Some("bbb2"))],
    "a clean rebase leaves the entry at the commit that landed"
  );
  assert_eq!(
    service.client().item(item).await.expect("the item").close_record,
    vec![closed("web", ClosePhase::WaitingBatch, Some("bbb2"))]
  );
}

#[tokio::test]
async fn a_merged_commit_waits_for_its_deployment_and_only_the_hand_that_reads_live_takes_it_back() {
  let service = Service::start().await;
  let job = service.client();
  let review = service.supervisor();
  let item = item(&service, "merged and waiting").await;

  move_one(&review, item, asked("web", Some(ClosePhase::Open), Some("aaa1"))).await;
  move_one(&job, item, asked("web", Some(ClosePhase::WaitingBatch), Some("aaa1"))).await;

  for (refused, code) in [
    (asked("web", Some(ClosePhase::Testing), Some("aaa1")), (409, "close-ordered")),
    (asked("web", None, None), (409, "close-ordered")),
    // A permission over a merged commit is a new examination, and only the examiner gives one.
    (asked("web", Some(ClosePhase::Open), Some("ccc3")), (403, "close-supervisor")),
  ] {
    assert_eq!(
      code_of(
        job
          .move_closes(
            item,
            &ClosesMove {
              closes: vec![refused.clone()]
            }
          )
          .await
          .expect_err("it waits")
      ),
      (code.0, code.1.to_owned()),
      "{refused:?}"
    );
  }

  assert_eq!(
    job
      .move_closes(
        item,
        &ClosesMove {
          closes: vec![asked("web", Some(ClosePhase::WaitingBatch), Some("aaa1"))]
        }
      )
      .await
      .expect("the same move again"),
    vec![closed("web", ClosePhase::WaitingBatch, Some("aaa1"))],
    "a close that writes its waiting commit twice changes nothing"
  );

  assert_eq!(
    review
      .move_closes(
        item,
        &ClosesMove {
          closes: vec![asked("web", None, None)]
        }
      )
      .await
      .expect("taken back"),
    vec![]
  );
}

#[tokio::test]
async fn a_close_that_gives_up_leaves_the_permission_standing() {
  let service = Service::start().await;
  let job = service.client();
  let review = service.supervisor();
  let item = item(&service, "stopped mid-check").await;

  move_one(&review, item, asked("web", Some(ClosePhase::Open), Some("aaa1"))).await;
  move_one(&job, item, asked("web", Some(ClosePhase::Testing), None)).await;

  assert_eq!(
    move_one(&job, item, asked("web", Some(ClosePhase::Open), None)).await,
    vec![closed("web", ClosePhase::Open, Some("aaa1"))],
    "the same commit stays permitted, so the close is run again without another examination"
  );

  // A new commit is permitted only by the caller that examined it, over the phase the entry stands at.
  assert_eq!(
    code_of(
      job
        .move_closes(
          item,
          &ClosesMove {
            closes: vec![asked("web", Some(ClosePhase::Open), Some("ccc3"))]
          }
        )
        .await
        .expect_err("a job permits nothing")
    ),
    (403, "close-supervisor".to_owned())
  );
  assert_eq!(
    move_one(&review, item, asked("web", Some(ClosePhase::Open), Some("ccc3"))).await,
    vec![closed("web", ClosePhase::Open, Some("ccc3"))]
  );
}

#[tokio::test]
async fn a_hand_close_permits_itself_and_stands_at_the_commit_it_merged() {
  let service = Service::start().await;
  let hand = service.supervisor();
  let item = item(&service, "closed by hand").await;

  assert_eq!(
    move_one(&hand, item, asked("web", Some(ClosePhase::WaitingBatch), Some("aaa1"))).await,
    vec![closed("web", ClosePhase::WaitingBatch, Some("aaa1"))],
    "a supervisor's or a person's own close is bound to no review"
  );
  assert_eq!(
    move_one(&hand, item, asked("web", Some(ClosePhase::Testing), None)).await,
    vec![closed("web", ClosePhase::Testing, Some("aaa1"))],
    "a hand moves an entry as it likes"
  );
}

#[tokio::test]
async fn a_phase_that_names_a_commit_is_refused_where_none_is_named() {
  let service = Service::start().await;
  let review = service.supervisor();
  let item = item(&service, "no commit").await;

  assert_eq!(
    code_of(
      review
        .move_closes(
          item,
          &ClosesMove {
            closes: vec![asked("web", Some(ClosePhase::Open), None)]
          }
        )
        .await
        .expect_err("nothing carries a commit")
    ),
    (400, "bad-request".to_owned())
  );
}

#[tokio::test]
async fn one_call_leaves_its_repositories_in_the_order_the_change_goes_live() {
  let service = Service::start().await;
  let review = service.supervisor();
  let item = item(&service, "across repositories").await;

  assert_eq!(
    code_of(
      review
        .move_closes(item, &ClosesMove { closes: vec![] })
        .await
        .expect_err("it names nothing")
    ),
    (400, "bad-request".to_owned()),
    "a move names at least one repository"
  );

  let stood = review
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![
          asked("chat", Some(ClosePhase::Open), Some("aaa1")),
          asked("web", Some(ClosePhase::Open), Some("bbb2")),
        ],
      },
    )
    .await
    .expect("both permitted");

  assert_eq!(
    stood,
    vec![
      closed("chat", ClosePhase::Open, Some("aaa1")),
      closed("web", ClosePhase::Open, Some("bbb2"))
    ],
    "the base library stands first, as the close that named them ordered it"
  );

  // A later close of one of them alone leaves the order of the rest standing.
  let stood = review
    .move_closes(
      item,
      &ClosesMove {
        closes: vec![asked("chat", Some(ClosePhase::WaitingBatch), Some("aaa1"))],
      },
    )
    .await
    .expect("the base merged");

  assert_eq!(
    stood,
    vec![
      closed("chat", ClosePhase::WaitingBatch, Some("aaa1")),
      closed("web", ClosePhase::Open, Some("bbb2"))
    ]
  );
}

#[tokio::test]
async fn a_repository_named_under_either_of_its_names_is_one_entry() {
  let service = Service::start().await;
  let job = service.client();
  let review = service.supervisor();
  let one = item(&service, "named both ways").await;

  move_one(&review, one, asked("web", Some(ClosePhase::Open), Some("aaa1"))).await;

  // The same repository permitted under its registered name: one entry, in its place, standing under that name.
  assert_eq!(
    move_one(&review, one, asked("bmo-web", Some(ClosePhase::Open), Some("bbb2"))).await,
    vec![closed("bmo-web", ClosePhase::Open, Some("bbb2"))],
    "the two names are one repository, so the record never splits into two rows"
  );
  assert_eq!(
    move_one(&job, one, asked("web", Some(ClosePhase::Testing), None)).await,
    vec![closed("web", ClosePhase::Testing, Some("bbb2"))],
    "the entry written under the registered name is the old name's own, and keeps its commit"
  );
  assert_eq!(
    move_one(&review, one, asked("bmo-web", None, None)).await,
    vec![],
    "taken back under either name, the one entry goes"
  );

  // One call naming the same repository under both of its names leaves it once, as the later move wrote it.
  let both = item(&service, "both names in one call").await;

  assert_eq!(
    review
      .move_closes(
        both,
        &ClosesMove {
          closes: vec![
            asked("web", Some(ClosePhase::Open), Some("aaa1")),
            asked("bmo-web", Some(ClosePhase::Open), Some("bbb2")),
          ],
        },
      )
      .await
      .expect("both names permitted"),
    vec![closed("bmo-web", ClosePhase::Open, Some("bbb2"))]
  );
}

#[tokio::test]
async fn items_are_listed_by_where_their_closes_stand() {
  let service = Service::start().await;
  let review = service.supervisor();
  let permitted = item(&service, "permitted").await;
  let waiting = item(&service, "waiting").await;
  let bare = item(&service, "nothing of its own").await;

  move_one(&review, permitted, asked("web", Some(ClosePhase::Open), Some("aaa1"))).await;
  move_one(&review, waiting, asked("web", Some(ClosePhase::WaitingBatch), Some("bbb2"))).await;

  async fn listed(service: &Service, close: &str) -> Vec<i64> {
    service
      .client()
      .items(&ItemQuery {
        close: Some(close.to_owned()),
        state: Some(format!("{},{}", ItemState::Draft.as_str(), ItemState::Open.as_str())),
        ..ItemQuery::default()
      })
      .await
      .expect("the list reads")
      .items
      .into_iter()
      .map(|item| item.id)
      .collect()
  }

  assert_eq!(listed(&service, "waiting-batch").await, vec![waiting]);
  assert_eq!(
    listed(&service, "open,waiting-batch").await,
    vec![permitted, waiting],
    "the queue's own order, not the phases'"
  );
  assert!(listed(&service, "testing").await.is_empty());
  assert!(
    service.client().item(bare).await.expect("the item").close_record.is_empty(),
    "an item that was never closed carries nothing"
  );
}
