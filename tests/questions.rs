//! Questions, their clocks and their replies, through the real server (docs/api.md, "Questions and replies").

use crate::support;

use bmo_job_client::{
  EventQuery, NewItem, NewQuestion, NewReply, QuestionAddressee, QuestionChange, QuestionQuery,
  QuestionRecommendation, QuestionState, ReplySource, WaitQuery,
};

use support::{START, Service};

// Two choices, the fewest a question offers (docs/api.md, 「The addressee」).
fn either() -> Vec<String> {
  vec!["go ahead".into(), "hold off".into()]
}

fn reply(choice: Option<&str>, text: &str) -> NewReply {
  NewReply {
    choice: choice.map(str::to_owned),
    text: text.to_owned(),
    actor_name: "decider".to_owned(),
    settles: None,
  }
}

#[tokio::test]
async fn a_question_with_choices_is_settled_by_a_choice_and_takes_words_beside() {
  let service = Service::start().await;
  let client = service.client();
  let mut new = NewItem {
    title: "parser".into(),
    goal: "the parser works".into(),
    queue_name: "build".into(),
    ..NewItem::default()
  };
  new.scope = Some("project-7".into());
  let item = client.create_item(&new).await.expect("raised");
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      item_id: Some(item.id),
      asker_name: "builder".into(),
      text: "Which grammar?".into(),
      choices: vec!["strict".into(), "loose".into()],
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  assert_eq!((question.state, question.scope.as_deref()), (QuestionState::Open, Some("project-7")));

  let word = client.reply(question.id, &reply(None, "looking into it")).await.expect("a word");
  assert!(!word.settles);
  assert_eq!(
    client
      .reply(question.id, &reply(Some("neither"), "x"))
      .await
      .expect_err("no such")
      .code(),
    Some("not-a-choice")
  );
  let answer = client
    .reply(question.id, &reply(Some("strict"), "strict, please"))
    .await
    .expect("settled");
  assert!(answer.settles);
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Answered);
  assert_eq!(
    client
      .reply(question.id, &reply(Some("loose"), "x"))
      .await
      .expect_err("answered")
      .code(),
    Some("conflict")
  );
  client.reply(question.id, &reply(None, "thanks")).await.expect("a word after");

  let replies = client.replies(question.id, &WaitQuery::default()).await.expect("read");
  assert_eq!(replies.items.len(), 3);
  let mine = QuestionQuery {
    item_id: Some(item.id),
    state: Some("answered".into()),
    ..QuestionQuery::default()
  };
  assert_eq!(client.questions(&mine).await.expect("listed").items.len(), 1);
  let unknown = NewQuestion {
    item_id: Some(9_999),
    asker_name: "x".into(),
    text: "y".into(),
    choices: either(),
    ..NewQuestion::default()
  };
  assert_eq!(client.ask(&unknown).await.expect_err("no item").code(), Some("unknown-item"));
}

#[tokio::test]
async fn the_clock_pauses_resumes_and_tells_once_when_due() {
  let service = Service::start().await;
  let client = service.client();
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "May I go ahead?".into(),
      wait_ms: Some(10_000),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  let due = EventQuery {
    kinds: Some("question.due".into()),
    ..EventQuery::default()
  };

  service.pass(4_000).await;
  let paused = client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        state: Some(QuestionState::Paused),
        ..Default::default()
      },
    )
    .await
    .expect("paused");
  assert_eq!(paused.due_at, None);
  service.pass(100_000).await;
  assert!(
    client.events_page(&due).await.expect("read").items.is_empty(),
    "a paused clock does not run"
  );
  let open = client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        state: Some(QuestionState::Open),
        ..Default::default()
      },
    )
    .await
    .expect("open again");
  assert_eq!(open.due_at, Some(START + 104_000 + 6_000));

  service.pass(6_000).await;
  service.pass(1_000).await;
  let told = client.events_page(&due).await.expect("read").items;
  assert_eq!(told.len(), 1);
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Open);

  let withdrawn = client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        state: Some(QuestionState::Withdrawn),
        ..Default::default()
      },
    )
    .await
    .expect("withdrawn");
  assert_eq!(withdrawn.state, QuestionState::Withdrawn);
  let back = client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        state: Some(QuestionState::Open),
        ..Default::default()
      },
    )
    .await;
  assert_eq!(back.expect_err("withdrawn is final").code(), Some("conflict"));
}

#[tokio::test]
async fn a_question_the_supervisor_holds_is_settled_by_its_first_reply_and_a_wait_ends_on_it() {
  let service = Service::start().await;
  let client = service.client();
  // A caller that does not supervise the work puts its question to the supervisor.
  let question = client
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      text: "What should it be called?".into(),
      choices: vec!["Name it after the unit".into(), "Name it after the task".into()],
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  assert_eq!(question.addressee, QuestionAddressee::Supervisor);
  let waiting = {
    let client = client.clone();
    tokio::spawn(async move {
      client
        .replies(
          question.id,
          &WaitQuery {
            wait_ms: Some(60_000),
            ..WaitQuery::default()
          },
        )
        .await
    })
  };
  service
    .supervisor()
    .reply(question.id, &reply(Some("Name it after the unit"), "call it reader"))
    .await
    .expect("answered");
  let replies = waiting.await.expect("the wait ends").expect("read");
  assert!(replies.items[0].settles);
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Answered);
}

#[tokio::test]
async fn the_wait_defaults_to_a_minute_and_the_asker_can_set_a_shorter_one_never_a_longer() {
  let service = Service::start().await;
  let by_default = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "May I?".into(),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  assert_eq!(by_default.due_at, Some(START + 60_000));

  let shorter = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "May I?".into(),
      wait_ms: Some(10_000),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  assert_eq!(shorter.due_at, Some(START + 10_000));

  let longer = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "May I?".into(),
      wait_ms: Some(120_000),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  assert_eq!(longer.due_at, Some(START + 60_000), "held to the question wait, a minute");

  let too_short = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "May I?".into(),
      wait_ms: Some(999),
      ..NewQuestion::default()
    })
    .await
    .expect_err("too short");
  assert_eq!(too_short.code(), Some("bad-request"));
}

fn recommended(answer: &str) -> Option<QuestionRecommendation> {
  Some(QuestionRecommendation {
    answer: answer.into(),
    why: "A loose grammar reads a stray token as a rule.".into(),
  })
}

fn grammar_question(answer: &str, wait_ms: i64) -> NewQuestion {
  NewQuestion {
    asker_name: "builder".into(),
    text: "Which grammar?".into(),
    choices: vec!["strict".into(), "loose".into()],
    recommendation: recommended(answer),
    wait_ms: Some(wait_ms),
    ..NewQuestion::default()
  }
}

fn kinds(kinds: &str) -> EventQuery {
  EventQuery {
    kinds: Some(kinds.into()),
    ..EventQuery::default()
  }
}

#[tokio::test]
async fn a_due_question_with_a_recommendation_is_settled_by_it_and_never_told_due() {
  let service = Service::start().await;
  let client = service.client();
  let question = service.supervisor().ask(&grammar_question("strict", 1_000)).await.expect("asked");

  service.pass(999).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Open);

  service.pass(1).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Answered);
  let replies = client.replies(question.id, &WaitQuery::default()).await.expect("replies").items;
  assert_eq!(replies.len(), 1);
  let settled = &replies[0];
  assert_eq!(
    (settled.settles, settled.source, settled.choice.as_deref(), settled.text.as_str()),
    (true, ReplySource::Recommendation, Some("strict"), "strict")
  );
  assert_eq!(settled.why.as_deref(), Some("A loose grammar reads a stray token as a rule."));
  assert!(client.events_page(&kinds("question.due")).await.expect("events").items.is_empty());
  assert_eq!(client.events_page(&kinds("reply.created")).await.expect("events").items.len(), 1);

  let late = client.reply(question.id, &reply(Some("loose"), "loose")).await;
  assert_eq!(late.expect_err("already settled").code(), Some("conflict"));
}

#[tokio::test]
async fn a_free_recommendation_settles_the_question_in_its_own_words_with_no_choice() {
  let service = Service::start().await;
  let client = service.client();
  let free = "neither, a hand-written table";
  let question = service.supervisor().ask(&grammar_question(free, 1_000)).await.expect("asked");

  service.pass(1_000).await;
  let replies = client.replies(question.id, &WaitQuery::default()).await.expect("replies").items;
  assert_eq!(
    (replies[0].source, replies[0].choice.as_deref(), replies[0].text.as_str()),
    (ReplySource::Recommendation, None, free)
  );
}

#[tokio::test]
async fn a_paused_question_is_settled_by_its_recommendation_only_once_open_and_due_again() {
  let service = Service::start().await;
  let client = service.client();
  let question = service.supervisor().ask(&grammar_question("strict", 10_000)).await.expect("asked");
  let moved = |state| QuestionChange {
    state: Some(state),
    ..Default::default()
  };

  service.pass(4_000).await;
  client
    .change_question(question.id, &moved(QuestionState::Paused))
    .await
    .expect("paused");
  service.pass(100_000).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Paused);

  client
    .change_question(question.id, &moved(QuestionState::Open))
    .await
    .expect("open again");
  service.pass(5_999).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Open);
  service.pass(1).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Answered);
}

#[tokio::test]
async fn a_recommendation_that_is_a_choice_with_other_words_beside_it_is_refused() {
  let service = Service::start().await;
  let supervisor = service.supervisor();
  for marked in ["strict (recommended)", "Recommended: strict", "strict  "] {
    let refused = supervisor.ask(&grammar_question(marked, 1_000)).await;
    assert_eq!(refused.expect_err(marked).code(), Some("not-a-choice"), "{marked}");
  }

  let question = supervisor
    .ask(&grammar_question("lenient (recommended)", 1_000))
    .await
    .expect("a free answer");
  let remarked = supervisor
    .change_question(
      question.id,
      &QuestionChange {
        recommendation: recommended("loose, as the old parser was"),
        ..Default::default()
      },
    )
    .await;
  assert_eq!(remarked.expect_err("a choice with a remark").code(), Some("not-a-choice"));

  // A choice reworded so the recommendation standing beside it becomes that choice with other words.
  let rechosen = supervisor
    .change_question(
      question.id,
      &QuestionChange {
        choices: Some(vec!["lenient".into(), "loose".into()]),
        ..Default::default()
      },
    )
    .await;
  assert_eq!(rechosen.expect_err("the recommendation opens on a choice").code(), Some("not-a-choice"));
}

#[tokio::test]
async fn a_due_question_without_a_recommendation_stays_open_and_tells_once_until_it_is_given_one() {
  let service = Service::start().await;
  let client = service.client();
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "May I?".into(),
      wait_ms: Some(1_000),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");

  service.pass(1_000).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Open);
  assert!(
    client
      .replies(question.id, &WaitQuery::default())
      .await
      .expect("replies")
      .items
      .is_empty()
  );
  let due = EventQuery {
    kinds: Some("question.due".into()),
    ..EventQuery::default()
  };
  assert_eq!(client.events_page(&due).await.expect("events").items.len(), 1);

  service.pass(1_000).await;
  assert_eq!(client.events_page(&due).await.expect("events").items.len(), 1);

  // Given a recommendation past its due time, it is settled with it at once.
  let recommending = QuestionChange {
    recommendation: recommended("yes"),
    ..Default::default()
  };
  service
    .supervisor()
    .change_question(question.id, &recommending)
    .await
    .expect("recommended");
  service.pass(1).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Answered);
}

#[tokio::test]
async fn a_persons_reply_before_the_due_time_wins() {
  let service = Service::start().await;
  let client = service.client();
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      text: "Which grammar?".into(),
      choices: vec!["strict".into(), "loose".into()],
      recommendation: Some(QuestionRecommendation {
        answer: "strict".into(),
        why: "A loose grammar reads a stray token as a rule.".into(),
      }),
      wait_ms: Some(1_000),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");

  let answer = client
    .reply(question.id, &reply(Some("loose"), "loose, please"))
    .await
    .expect("answered");
  assert_eq!((answer.source, answer.why.as_deref()), (ReplySource::Person, None));

  service.pass(1_000).await;
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Answered);
  let replies = client.replies(question.id, &WaitQuery::default()).await.expect("replies");
  assert_eq!(replies.items.len(), 1);
  assert_eq!(replies.items[0].source, ReplySource::Person);
  assert_eq!(replies.items[0].choice.as_deref(), Some("loose"));
}

#[tokio::test]
async fn a_recommendation_carries_an_answer_and_a_reason() {
  let service = Service::start().await;
  let no_answer = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      text: "Which?".into(),
      choices: vec!["a".into(), "b".into()],
      recommendation: Some(QuestionRecommendation {
        answer: " ".into(),
        why: "because".into(),
      }),
      ..NewQuestion::default()
    })
    .await
    .expect_err("no answer");
  assert_eq!(no_answer.code(), Some("bad-request"));

  let no_reason = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      text: "Which?".into(),
      choices: vec!["a".into(), "b".into()],
      recommendation: Some(QuestionRecommendation {
        answer: "a".into(),
        why: " ".into(),
      }),
      ..NewQuestion::default()
    })
    .await
    .expect_err("no reason");
  assert_eq!(no_reason.code(), Some("bad-request"));
}

#[tokio::test]
async fn a_question_closed_unsent_takes_no_answer_and_stands_with_nothing_waiting() {
  let service = Service::start().await;
  let client = service.client();
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "job-1".into(),
      scope: Some("7".into()),
      text: "which grammar?".into(),
      choices: vec!["strict".into(), "loose".into()],
      told_by_asker: true,
      ..NewQuestion::default()
    })
    .await
    .expect("asked");

  assert!(question.told_by_asker);

  let unsent = client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        state: Some(QuestionState::Unsent),
        ..Default::default()
      },
    )
    .await
    .expect("closed");

  assert_eq!(unsent.state, QuestionState::Unsent);
  client
    .reply(question.id, &reply(Some("strict"), "strict"))
    .await
    .expect_err("a question that reached nobody is never answered");

  let waiting = service.raw(reqwest::Method::GET, "/questions/open?chat=7").send().await.expect("read");
  let waiting: serde_json::Value = waiting.json().await.expect("the room's questions");

  assert_eq!(waiting, serde_json::json!([]));
}

#[tokio::test]
async fn a_question_is_put_again_in_other_words_and_keeps_what_its_asker_was_handed() {
  let service = Service::start().await;
  let client = service.client();
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "job-1".into(),
      text: "which grammar?".into(),
      choices: vec!["strict".into(), "loose".into()],
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  let again = client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        text: Some("which parser?".into()),
        choices: Some(vec!["pest".into(), "nom".into()]),
        recommendation: Some(QuestionRecommendation {
          answer: "nom".into(),
          why: "No generated code.".into(),
        }),
        ..Default::default()
      },
    )
    .await
    .expect("put again");

  assert_eq!(again.text, "which parser?");
  assert_eq!(again.choices, ["pest", "nom"]);
  assert_eq!(again.state, QuestionState::Open);

  for (heard, stands) in [(5, 5), (3, 5), (9, 9)] {
    let moved = client
      .change_question(
        question.id,
        &bmo_job_client::QuestionChange {
          heard_through: Some(heard),
          ..Default::default()
        },
      )
      .await
      .expect("moved");

    assert_eq!(moved.heard_through, Some(stands), "it never moves back");
  }

  client
    .change_question(question.id, &bmo_job_client::QuestionChange::default())
    .await
    .expect_err("a change naming nothing is refused");
  client.reply(question.id, &reply(Some("nom"), "nom")).await.expect("answered");
  client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        text: Some("too late".into()),
        ..Default::default()
      },
    )
    .await
    .expect_err("a settled question is not put again");
}

#[tokio::test]
async fn an_asker_tracking_what_it_heard_does_not_tell_the_due_time_again() {
  let service = Service::start().await;
  let client = service.client();
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "job-1".into(),
      text: "which grammar?".into(),
      choices: vec!["strict".into(), "loose".into()],
      wait_ms: Some(1_000),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");

  service.pass(1_000).await;
  client
    .change_question(
      question.id,
      &bmo_job_client::QuestionChange {
        heard_through: Some(1),
        ..Default::default()
      },
    )
    .await
    .expect("moved");
  service.pass(1_000).await;

  let told = client
    .events_page(&EventQuery {
      kinds: Some("question.due".into()),
      ..EventQuery::default()
    })
    .await
    .expect("the events");

  assert_eq!(told.items.len(), 1, "the due time is told once");
}

fn put_to_the_supervisor(item_id: Option<i64>) -> NewQuestion {
  NewQuestion {
    item_id,
    asker_name: "builder".into(),
    addressee: Some(QuestionAddressee::Supervisor),
    text: "Run the read-only probe on the build node, or go on without it?".into(),
    choices: vec!["Run the probe".into(), "Go on without it".into()],
    wait_ms: Some(30_000),
    ..NewQuestion::default()
  }
}

fn settling(text: &str) -> NewReply {
  NewReply {
    choice: None,
    text: text.to_owned(),
    actor_name: "lead".to_owned(),
    settles: Some(true),
  }
}

#[tokio::test]
async fn the_supervisor_asks_a_person_where_its_ask_names_no_addressee() {
  let service = Service::start().await;
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "harness".into(),
      text: "Which way?".into(),
      choices: vec!["one".into(), "two".into()],
      ..NewQuestion::default()
    })
    .await
    .expect("asked");

  assert_eq!(question.addressee, QuestionAddressee::Person);
  assert_eq!(question.due_at, Some(START + 60_000), "a person's clock runs from the ask");
  assert_eq!((question.readdressed_by, question.readdressed_at), (None, None));
}

#[tokio::test]
async fn a_question_any_other_caller_asks_of_a_person_goes_to_the_supervisor_first() {
  let service = Service::start().await;

  for addressee in [None, Some(QuestionAddressee::Person)] {
    let question = service
      .client()
      .ask(&NewQuestion {
        asker_name: "job-7".into(),
        addressee,
        text: "Put the release live?".into(),
        choices: vec!["now".into(), "later".into()],
        ..NewQuestion::default()
      })
      .await
      .expect("asked");

    assert_eq!(
      (question.addressee, question.due_at),
      (QuestionAddressee::Supervisor, Some(START + 60_000)),
      "{addressee:?} from a caller that does not supervise, held by the supervisor for the question wait"
    );
  }
}

#[tokio::test]
async fn a_question_the_supervisor_leaves_for_a_minute_goes_to_a_person_and_settles_a_minute_later() {
  let service = Service::start().await;
  let client = service.client();
  let asked = NewQuestion {
    choices: vec!["probe".into(), "skip".into()],
    recommendation: recommended("probe"),
    wait_ms: Some(3_600_000),
    ..put_to_the_supervisor(None)
  };
  let question = client.ask(&asked).await.expect("asked");
  assert_eq!(
    (question.addressee, question.due_at),
    (QuestionAddressee::Supervisor, Some(START + 60_000)),
    "the supervisor has the question wait, whatever the ask names"
  );

  // A word that settles nothing stops no clock.
  let word = NewReply {
    settles: Some(false),
    ..reply(None, "deploying; I answer once it is live")
  };
  service.supervisor().reply(question.id, &word).await.expect("a word");
  service.pass(59_999).await;
  assert_eq!(
    client.question(question.id).await.expect("read").addressee,
    QuestionAddressee::Supervisor
  );
  service.pass(1).await;
  let handed = client.question(question.id).await.expect("read");
  assert_eq!(
    (
      handed.addressee,
      handed.state,
      handed.due_at,
      handed.readdressed_by.as_deref(),
      handed.readdressed_at
    ),
    (
      QuestionAddressee::Person,
      QuestionState::Open,
      Some(START + 120_000),
      Some("due time"),
      Some(START + 60_000)
    ),
    "the service puts it to a person, who has the question wait"
  );
  let refused = service.supervisor().reply(question.id, &settling("probed")).await.expect_err("his now");
  let refusal = refused.refusal().expect("a refusal");
  assert_eq!(refusal.code, "not-the-addressee");
  assert!(
    refusal.who_may.as_deref().is_some_and(|who| who.starts_with("the person")),
    "{refusal:?}"
  );
  assert!(
    refusal.next.as_deref().is_some_and(|next| next.contains("addressee supervisor")),
    "{refusal:?}"
  );

  service.pass(60_000).await;
  let replies = client.replies(question.id, &WaitQuery::default()).await.expect("replies").items;
  assert_eq!(
    replies
      .iter()
      .filter(|reply| reply.settles)
      .map(|reply| (reply.source, reply.choice.as_deref()))
      .collect::<Vec<_>>(),
    [(ReplySource::Recommendation, Some("probe"))],
    "the asker's recommendation settles it once his minute passes"
  );
}

// The ask of whether a job of the queue may start is the supervisor's alone: he is to be asked again rather than
// the person the work was asked for (docs/api.md, 「The addressee」).
fn asked_of_the_supervisor_alone() -> NewQuestion {
  NewQuestion {
    supervisor_only: true,
    ..put_to_the_supervisor(None)
  }
}

#[tokio::test]
async fn a_question_the_supervisor_alone_answers_keeps_its_supervisor_and_is_told_due_again() {
  let service = Service::start().await;
  let client = service.client();
  let question = service.supervisor().ask(&asked_of_the_supervisor_alone()).await.expect("asked");

  assert_eq!(
    (question.addressee, question.supervisor_only, question.due_at),
    (QuestionAddressee::Supervisor, true, Some(START + 60_000)),
    "the supervisor's own clock, whatever the ask names"
  );

  // His time runs out: it is counted again from this moment for the same supervisor, who is told it fell due.
  service.pass(60_000).await;
  let held = client.question(question.id).await.expect("read");

  assert_eq!(
    (
      held.addressee,
      held.state,
      held.due_at,
      held.readdressed_by.as_deref(),
      held.supervisor_only,
    ),
    (QuestionAddressee::Supervisor, QuestionState::Open, Some(START + 120_000), None, true,),
    "the question changes no hands: only its time moves"
  );
  assert_eq!(
    client.events_page(&kinds("question.due")).await.expect("events").items.len(),
    1,
    "the asker is told it fell due, so the same supervisor is asked again"
  );
  assert!(
    client.events_page(&kinds("question.changed")).await.expect("events").items.is_empty(),
    "a question put to nobody new is not told as changed"
  );

  let settled = service
    .supervisor()
    .reply(question.id, &reply(Some("Run the probe"), "run it"))
    .await
    .expect("settled");
  assert!(settled.settles);
  assert_eq!(client.question(question.id).await.expect("read").state, QuestionState::Answered);
}

#[tokio::test]
async fn a_question_the_supervisor_alone_answers_is_never_put_before_a_person_by_anyone() {
  let service = Service::start().await;
  let question = service.supervisor().ask(&asked_of_the_supervisor_alone()).await.expect("asked");

  let moved = service
    .supervisor()
    .change_question(
      question.id,
      &QuestionChange {
        addressee: Some(QuestionAddressee::Person),
        choices: Some(either()),
        ..QuestionChange::default()
      },
    )
    .await
    .expect_err("such a question has no person");
  assert_eq!(moved.code(), Some("conflict"));

  let asked = service
    .client()
    .ask(&asked_of_the_supervisor_alone())
    .await
    .expect_err("no other caller asks the supervisor alone");
  assert_eq!(asked.code(), Some("not-the-addressee"));
}

#[tokio::test]
async fn a_question_the_supervisor_leaves_goes_to_a_person_as_it_stands_and_is_told_due() {
  let service = Service::start().await;
  let client = service.client();
  let question = client.ask(&put_to_the_supervisor(None)).await.expect("asked");
  assert!(question.choices.len() == 2 && question.recommendation.is_none());

  service.pass(60_000).await;
  let handed = client.question(question.id).await.expect("read");
  assert_eq!((handed.addressee, handed.due_at), (QuestionAddressee::Person, Some(START + 120_000)));
  service.pass(60_000).await;
  assert_eq!(client.events_page(&kinds("question.due")).await.expect("read").items.len(), 1);
  assert_eq!(
    client.question(question.id).await.expect("read").state,
    QuestionState::Open,
    "his to answer"
  );
}

#[tokio::test]
async fn the_supervisor_cannot_stop_its_own_clock() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  let pause = QuestionChange {
    state: Some(QuestionState::Paused),
    ..QuestionChange::default()
  };
  for client in [service.supervisor(), service.client()] {
    let refused = client.change_question(question.id, &pause).await.expect_err("never paused");
    assert_eq!(refused.code(), Some("conflict"));
  }
}

#[tokio::test]
async fn the_deployments_question_wait_is_the_supervisors_too() {
  let service = Service::start_with_question_wait(600_000).await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  assert_eq!(question.due_at, Some(START + 600_000));
  service.pass(599_999).await;
  assert_eq!(
    service.client().question(question.id).await.expect("read").addressee,
    QuestionAddressee::Supervisor
  );
  service.pass(1).await;
  assert_eq!(
    service.client().question(question.id).await.expect("read").addressee,
    QuestionAddressee::Person
  );
}

#[tokio::test]
async fn the_list_filters_by_addressee() {
  let service = Service::start().await;
  let client = service.client();
  let held = client.ask(&put_to_the_supervisor(None)).await.expect("asked");
  let owned = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "Which way?".into(),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  let listed = |addressee: &str| QuestionQuery {
    addressee: Some(addressee.to_owned()),
    ..QuestionQuery::default()
  };
  let ids = |page: bmo_job_client::Page<bmo_job_client::Question>| {
    page.items.iter().map(|q| q.id).collect::<Vec<_>>()
  };

  assert_eq!(ids(client.questions(&listed("person")).await.expect("read")), [owned.id]);
  assert_eq!(ids(client.questions(&listed("supervisor")).await.expect("read")), [held.id]);
  assert_eq!(
    ids(client.questions(&listed("person,supervisor")).await.expect("read")),
    [held.id, owned.id]
  );
  let refused = client
    .questions(&listed("nobody"))
    .await
    .expect_err("an addressee the service does not know");
  assert_eq!(refused.code(), Some("bad-request"));
}

#[tokio::test]
async fn only_the_supervising_caller_settles_a_question_the_supervisor_holds() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");

  for (who, client) in [("the shared token", service.client()), ("an approver", service.approver())] {
    let refused = client.reply(question.id, &settling("done")).await.expect_err(who);
    assert_eq!(refused.code(), Some("not-the-addressee"), "{who}");
  }
  let word = service
    .client()
    .reply(
      question.id,
      &NewReply {
        settles: Some(false),
        ..reply(None, "which node?")
      },
    )
    .await
    .expect("a word from anyone");
  assert!(!word.settles);

  let settled = service
    .supervisor()
    .reply(question.id, &settling("probe ran: all well"))
    .await
    .expect("settled");
  assert!(settled.settles);
  assert_eq!(
    service.client().question(question.id).await.expect("read").state,
    QuestionState::Answered
  );
}

#[tokio::test]
async fn the_supervisor_puts_its_question_to_a_person_in_its_own_words_and_his_minute_settles_it() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  let to_person = QuestionChange {
    addressee: Some(QuestionAddressee::Person),
    text: Some("Deploy the new unit tonight?".into()),
    choices: Some(vec!["tonight".into(), "tomorrow".into()]),
    recommendation: Some(QuestionRecommendation {
      answer: "tomorrow".into(),
      why: "nothing waits on it tonight".into(),
    }),
    ..QuestionChange::default()
  };

  let refused = service
    .approver()
    .change_question(question.id, &to_person)
    .await
    .expect_err("no supervisor");
  let refusal = refused.refusal().expect("a refusal");
  assert_eq!(refusal.code, "not-the-addressee");
  assert!(refusal.who_may.as_deref().is_some_and(|who| who.contains("supervising")), "{refusal:?}");

  service.pass(5_000).await;
  let put = service
    .supervisor()
    .change_question(question.id, &to_person)
    .await
    .expect("put to a person");
  assert_eq!(put.addressee, QuestionAddressee::Person);
  assert_eq!((put.readdressed_by.as_deref(), put.readdressed_at), (Some("lead"), Some(START + 5_000)));
  assert_eq!(put.due_at, Some(START + 5_000 + 60_000), "a minute from the move, not the asker's wait");
  assert_eq!((put.text.as_str(), put.choices.len()), ("Deploy the new unit tonight?", 2));

  let again = service
    .supervisor()
    .change_question(question.id, &to_person)
    .await
    .expect_err("already a person's");
  assert_eq!(again.code(), Some("conflict"));

  service.pass(59_999).await;
  assert_eq!(service.client().question(question.id).await.expect("read").state, QuestionState::Open);
  service.pass(1).await;
  assert_eq!(
    service.client().question(question.id).await.expect("read").state,
    QuestionState::Answered
  );
  let replies = service
    .client()
    .replies(question.id, &WaitQuery::default())
    .await
    .expect("replies")
    .items;
  assert_eq!(
    replies.iter().map(|reply| (reply.source, reply.choice.as_deref())).collect::<Vec<_>>(),
    [(ReplySource::Recommendation, Some("tomorrow"))]
  );
}

#[tokio::test]
async fn a_move_to_a_person_names_his_wait_and_only_a_move_does() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  let moved = |wait_ms: i64| QuestionChange {
    addressee: Some(QuestionAddressee::Person),
    choices: Some(either()),
    recommendation: recommended("go ahead"),
    wait_ms: Some(wait_ms),
    ..QuestionChange::default()
  };

  for wait_ms in [999, 86_400_001] {
    let refused = service
      .supervisor()
      .change_question(question.id, &moved(wait_ms))
      .await
      .expect_err("out of range");
    assert_eq!(refused.code(), Some("bad-request"));
  }
  let put = service.supervisor().change_question(question.id, &moved(30_000)).await.expect("put");
  assert_eq!(put.due_at, Some(START + 30_000));

  let without_a_move = QuestionChange {
    text: Some("Which way, again?".into()),
    wait_ms: Some(600_000),
    ..QuestionChange::default()
  };
  let refused = service
    .supervisor()
    .change_question(question.id, &without_a_move)
    .await
    .expect_err("no move");
  assert_eq!(refused.code(), Some("bad-request"));
}

#[tokio::test]
async fn every_question_offers_two_choices_whoever_it_is_put_to() {
  let service = Service::start().await;
  let asked = |addressee: Option<QuestionAddressee>, choices: Vec<String>| NewQuestion {
    asker_name: "lead".into(),
    addressee,
    text: "Which way?".into(),
    choices,
    ..NewQuestion::default()
  };

  for addressee in [None, Some(QuestionAddressee::Person), Some(QuestionAddressee::Supervisor)] {
    for choices in [vec![], vec!["go ahead".to_owned()]] {
      for asker in [service.supervisor(), service.client()] {
        let refused = asker.ask(&asked(addressee, choices.clone())).await.expect_err("too few choices");
        assert_eq!(refused.code(), Some("no-choices"));
      }
    }
  }
  let held = service
    .client()
    .ask(&asked(Some(QuestionAddressee::Person), either()))
    .await
    .expect("asked");
  assert_eq!(
    held.addressee,
    QuestionAddressee::Supervisor,
    "a question the caller does not supervise goes to the supervisor"
  );
}

#[tokio::test]
async fn a_move_to_a_person_offers_two_choices_and_a_recommendation() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  let moved =
    |choices: Option<Vec<String>>, recommendation: Option<QuestionRecommendation>| QuestionChange {
      addressee: Some(QuestionAddressee::Person),
      choices,
      recommendation,
      ..QuestionChange::default()
    };

  for choices in [Some(vec![]), Some(vec!["go ahead".to_owned()])] {
    let refused = service
      .supervisor()
      .change_question(question.id, &moved(choices, recommended("go ahead")))
      .await
      .expect_err("too few choices");
    assert_eq!(refused.code(), Some("no-choices"));
  }
  let unrecommended = service
    .supervisor()
    .change_question(question.id, &moved(Some(either()), None))
    .await
    .expect_err("no recommendation");
  assert_eq!(unrecommended.code(), Some("no-recommendation"));

  let standing = service.client().question(question.id).await.expect("read");
  assert_eq!(
    (standing.addressee, standing.choices.len()),
    (QuestionAddressee::Supervisor, 2),
    "nothing changed"
  );
}

#[tokio::test]
async fn a_persons_question_keeps_two_choices_and_its_time_through_a_pause() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  put_to_a_person(&service, question.id).await;

  for choices in [vec![], vec!["go ahead".to_owned()]] {
    let narrowed = QuestionChange {
      choices: Some(choices),
      ..QuestionChange::default()
    };
    let refused = service.supervisor().change_question(question.id, &narrowed).await.expect_err("too few");
    assert_eq!(refused.code(), Some("no-choices"));
  }

  let state = |state: QuestionState| QuestionChange {
    state: Some(state),
    ..QuestionChange::default()
  };
  service.pass(20_000).await;
  service
    .client()
    .change_question(question.id, &state(QuestionState::Paused))
    .await
    .expect("paused");
  service.pass(3_600_000).await;
  let open = service
    .client()
    .change_question(question.id, &state(QuestionState::Open))
    .await
    .expect("open");
  assert_eq!(
    (open.state, open.due_at),
    (QuestionState::Open, Some(START + 20_000 + 3_600_000 + 40_000)),
    "the forty seconds it had left"
  );
  service.pass(40_000).await;
  assert_eq!(
    service.client().question(question.id).await.expect("read").state,
    QuestionState::Answered
  );
}

#[tokio::test]
async fn a_settled_question_is_put_to_nobody_else() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  service.supervisor().reply(question.id, &settling("done")).await.expect("settled");

  let to_person = QuestionChange {
    addressee: Some(QuestionAddressee::Person),
    ..QuestionChange::default()
  };
  let refused = service
    .supervisor()
    .change_question(question.id, &to_person)
    .await
    .expect_err("settled");
  assert_eq!(refused.code(), Some("conflict"));
}

async fn put_to_a_person(service: &Service, id: i64) -> bmo_job_client::Question {
  service
    .supervisor()
    .change_question(
      id,
      &QuestionChange {
        addressee: Some(QuestionAddressee::Person),
        choices: Some(either()),
        recommendation: recommended("go ahead"),
        ..QuestionChange::default()
      },
    )
    .await
    .expect("put to a person")
}

#[tokio::test]
async fn the_supervisor_never_settles_what_it_put_to_a_person_and_its_word_there_is_its_own() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  put_to_a_person(&service, question.id).await;

  let refused = service
    .supervisor()
    .reply(question.id, &settling("done"))
    .await
    .expect_err("not its to settle");
  assert_eq!(refused.code(), Some("not-the-addressee"));

  let word = service
    .supervisor()
    .reply(
      question.id,
      &NewReply {
        settles: Some(false),
        ..settling("the node is the one in the rack")
      },
    )
    .await
    .expect("a word for context");
  assert_eq!((word.settles, word.source), (false, ReplySource::Supervisor));

  let answer = service
    .approver()
    .reply(question.id, &reply(Some("go ahead"), "go ahead"))
    .await
    .expect("the console answers");
  assert_eq!((answer.settles, answer.source), (true, ReplySource::Person));
}

#[tokio::test]
async fn a_change_on_the_condition_of_an_addressee_changes_nothing_where_it_no_longer_holds() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  put_to_a_person(&service, question.id).await;

  let refused = service
    .client()
    .change_question(
      question.id,
      &QuestionChange {
        state: Some(QuestionState::Withdrawn),
        if_addressee: Some(QuestionAddressee::Supervisor),
        ..QuestionChange::default()
      },
    )
    .await
    .expect_err("no longer the supervisor's");
  assert_eq!(refused.code(), Some("conflict"));
  let standing = service.client().question(question.id).await.expect("read");
  assert_eq!((standing.state, standing.addressee), (QuestionState::Open, QuestionAddressee::Person));
}

#[tokio::test]
async fn the_asker_keeps_its_notice_on_the_question_and_a_move_to_a_person_is_told_as_changed() {
  let service = Service::start().await;
  let client = service.client();
  let question = client.ask(&put_to_the_supervisor(None)).await.expect("asked");
  let kept = client
    .change_question(
      question.id,
      &QuestionChange {
        told_as: Some(r#"{"notice":7,"since":null}"#.into()),
        ..QuestionChange::default()
      },
    )
    .await
    .expect("kept");
  assert_eq!(kept.told_as.as_deref(), Some(r#"{"notice":7,"since":null}"#));

  put_to_a_person(&service, question.id).await;
  let changed = EventQuery {
    kinds: Some("question.changed".into()),
    ..EventQuery::default()
  };
  let told = client.events_page(&changed).await.expect("read").items;
  let last = told.last().expect("the move is told");
  assert_eq!(
    (last.data["id"].as_i64(), last.data["addressee"].as_str()),
    (Some(question.id), Some("person"))
  );
}

#[tokio::test]
async fn the_supervisor_takes_back_a_question_put_to_a_person_that_nobody_settled() {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  let put = put_to_a_person(&service, question.id).await;
  assert_eq!(put.addressee, QuestionAddressee::Person);

  // The owner talked on it, and settled nothing.
  let word = NewReply {
    settles: Some(false),
    ..reply(None, "why ask me?")
  };
  service.approver().reply(question.id, &word).await.expect("a word");

  let back = QuestionChange {
    addressee: Some(QuestionAddressee::Supervisor),
    ..QuestionChange::default()
  };
  let refused = service.client().change_question(question.id, &back).await.expect_err("no supervisor");
  assert_eq!(refused.code(), Some("not-the-addressee"));

  let taken = service.supervisor().change_question(question.id, &back).await.expect("taken back");
  assert_eq!(
    (taken.addressee, taken.state, taken.due_at, taken.readdressed_by),
    (QuestionAddressee::Supervisor, QuestionState::Open, Some(START + 60_000), None),
    "the supervisor's again, for a new question wait"
  );
  let listed = service
    .client()
    .questions(&QuestionQuery {
      addressee: Some("person".into()),
      ..QuestionQuery::default()
    })
    .await
    .expect("the list");
  assert!(listed.items.is_empty(), "nothing waits on a person");

  // Settled, it is taken back by nobody.
  service
    .supervisor()
    .reply(question.id, &settling("deployed; live checks ran"))
    .await
    .expect("settled");
  let settled = service.supervisor().change_question(question.id, &back).await.expect_err("settled");
  assert_eq!(settled.code(), Some("conflict"));
}

#[tokio::test]
async fn a_question_paused_past_its_due_time_runs_a_whole_wait_again_and_is_not_told_again() {
  let service = Service::start().await;
  let client = service.client();
  let question = service
    .supervisor()
    .ask(&NewQuestion {
      asker_name: "builder".into(),
      choices: either(),
      text: "May I go ahead?".into(),
      wait_ms: Some(10_000),
      ..NewQuestion::default()
    })
    .await
    .expect("asked");
  let due = EventQuery {
    kinds: Some("question.due".into()),
    ..EventQuery::default()
  };
  let moved = |state| bmo_job_client::QuestionChange {
    state: Some(state),
    ..Default::default()
  };

  service.pass(11_000).await;
  assert_eq!(client.events_page(&due).await.expect("read").items.len(), 1);

  // The owner talks past the due time and the clock stops with nothing left; the job answers and it runs a
  // whole wait again.
  client
    .change_question(question.id, &moved(QuestionState::Paused))
    .await
    .expect("paused");
  service.pass(1_000).await;
  let open = client
    .change_question(question.id, &moved(QuestionState::Open))
    .await
    .expect("open again");
  assert_eq!(open.due_at, Some(START + 12_000 + 10_000), "a whole wait from the opening");

  // Paused again with time left, it keeps what it had.
  service.pass(1_000).await;
  client
    .change_question(question.id, &moved(QuestionState::Paused))
    .await
    .expect("paused");
  service.pass(1_000).await;
  let open = client
    .change_question(question.id, &moved(QuestionState::Open))
    .await
    .expect("open again");
  assert_eq!(open.due_at, Some(START + 14_000 + 9_000), "the time it had left");

  service.pass(10_000).await;
  assert_eq!(client.events_page(&due).await.expect("read").items.len(), 1, "told once");
}

#[tokio::test]
async fn a_supervisor_naming_a_longer_wait_than_the_question_wait_has_its_question_settled_once_that_wait_passes()
 {
  let service = Service::start().await;
  let question = service.client().ask(&put_to_the_supervisor(None)).await.expect("asked");
  let half_an_hour = QuestionChange {
    addressee: Some(QuestionAddressee::Person),
    choices: Some(either()),
    recommendation: recommended("go ahead"),
    wait_ms: Some(1_800_000),
    ..QuestionChange::default()
  };
  let put = service.supervisor().change_question(question.id, &half_an_hour).await.expect("put");
  assert_eq!(put.due_at, Some(START + 60_000), "the question wait, a minute, not the half hour named");

  service.pass(59_999).await;
  assert_eq!(service.client().question(question.id).await.expect("read").state, QuestionState::Open);
  service.pass(1).await;
  assert_eq!(
    service.client().question(question.id).await.expect("read").state,
    QuestionState::Answered,
    "the recommendation settles it a minute after the move"
  );
  let replies = service
    .client()
    .replies(question.id, &WaitQuery::default())
    .await
    .expect("replies")
    .items;
  assert_eq!(
    replies.iter().map(|reply| (reply.source, reply.choice.as_deref())).collect::<Vec<_>>(),
    [(ReplySource::Recommendation, Some("go ahead"))]
  );
}

#[tokio::test]
async fn the_deployments_question_wait_is_the_wait_left_out_and_the_longest_named() {
  let service = Service::start_with_question_wait(600_000).await;
  let asked = |wait_ms: Option<i64>| NewQuestion {
    asker_name: "builder".into(),
    choices: either(),
    text: "May I?".into(),
    wait_ms,
    ..NewQuestion::default()
  };
  let mut due = Vec::new();
  for wait_ms in [None, Some(120_000), Some(3_600_000)] {
    due.push(service.supervisor().ask(&asked(wait_ms)).await.expect("asked").due_at);
  }
  assert_eq!(due, [Some(START + 600_000), Some(START + 120_000), Some(START + 600_000)]);
}

/// The account an ask names as the one whose person answers is kept as asked and answered on every read, a question
/// naming none answers null, and an empty one is refused (docs/api.md, 「The addressee」).
#[tokio::test]
async fn the_account_that_answers_is_kept_as_asked() {
  let service = Service::start().await;
  let supervisor = service.supervisor();
  let ask = |account: Option<&str>| NewQuestion {
    asker_name: "node tool".into(),
    text: "Run this command?".into(),
    choices: either(),
    addressee: Some(QuestionAddressee::Person),
    addressee_account: account.map(str::to_owned),
    ..NewQuestion::default()
  };

  let named = supervisor.ask(&ask(Some("7"))).await.expect("asked");
  assert_eq!(named.addressee_account.as_deref(), Some("7"));
  assert_eq!(named.addressee, QuestionAddressee::Person);
  let read = service.client().question(named.id).await.expect("read");
  assert_eq!(read.addressee_account.as_deref(), Some("7"));

  let none = supervisor.ask(&ask(None)).await.expect("asked");
  assert_eq!(service.client().question(none.id).await.expect("read").addressee_account, None);

  let empty = supervisor.ask(&ask(Some(" "))).await.expect_err("an empty account");
  assert_eq!(empty.code(), Some("bad-request"));
}
