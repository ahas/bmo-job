//! Notes and reports on an item through the real server (docs/api.md, "Notes" and "Reports").

use crate::support;

use bmo_job_client::{EventQuery, NewItem, NewNote, NewReport, PageQuery, ReportKind, WaitQuery};

use support::Service;

/// An item raised with the one text every item must carry.
fn raised(queue: &str, title: &str) -> NewItem {
  NewItem {
    title: title.to_owned(),
    goal: format!("the goal of {title}"),
    queue_name: queue.to_owned(),
    ..NewItem::default()
  }
}

fn note(text: &str) -> NewNote {
  NewNote {
    text: text.to_owned(),
    actor_name: "asker".to_owned(),
    ..NewNote::default()
  }
}

/// A note is words beside the item: appending one tells `note.created` and nothing else, writes no text of the
/// item, its three among them, and leaves no rewrite behind (docs/api.md, "Notes").
#[tokio::test]
async fn a_note_writes_no_text_of_the_item_and_leaves_no_rewrite() {
  let service = Service::start().await;
  let client = service.client();
  let item = client
    .create_item(&NewItem {
      background: Some("the grounds".to_owned()),
      conversation: vec![support::piece(Some(3), "owner", None, "asked in the room")],
      ..raised("build", "the row")
    })
    .await
    .expect("raised");

  client
    .add_note(item.id, &note("one more condition, said an hour in"))
    .await
    .expect("appended");

  let stood = client.item(item.id).await.expect("read");

  assert_eq!(stood.goal.as_deref(), Some("the goal of the row"), "the goal says what it said");
  assert_eq!(stood.background.as_deref(), Some("the grounds"));
  assert_eq!(stood.conversation.len(), 1, "a note adds no conversation piece");
  assert_eq!(stood.changed_at, item.changed_at, "a note changes no field of the item");
  assert!(client.rewrites(item.id, &WaitQuery::default()).await.expect("read").items.is_empty());

  let told = service
    .client()
    .events_page(&EventQuery {
      kinds: Some("item.changed".to_owned()),
      limit: Some(500),
      ..EventQuery::default()
    })
    .await
    .expect("read")
    .items
    .into_iter()
    .filter(|event| event.item_id() == Some(item.id))
    .count();

  assert_eq!(told, 0, "the note is told as note.created, never as a change of the item");
}

#[tokio::test]
async fn notes_are_appended_read_past_a_cursor_and_taken_back() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "one").await;
  let first = client.add_note(item.id, &note("also cover the edge case")).await.expect("appended");
  let second = client.add_note(item.id, &note("and the docs")).await.expect("appended");

  let all = client.notes(item.id, &WaitQuery::default()).await.expect("read");
  assert_eq!(all.items.iter().map(|note| note.id).collect::<Vec<_>>(), [first.id, second.id]);
  let past = WaitQuery {
    after: Some(first.id),
    ..WaitQuery::default()
  };
  assert_eq!(client.notes(item.id, &past).await.expect("read").items, std::slice::from_ref(&second));

  client.delete_note(item.id, first.id).await.expect("taken back");
  assert_eq!(client.notes(item.id, &WaitQuery::default()).await.expect("read").items, [second]);
  assert_eq!(client.delete_note(item.id, first.id).await.expect_err("gone").code(), Some("not-found"));
  assert_eq!(
    client.add_note(item.id, &note(" ")).await.expect_err("empty").code(),
    Some("bad-request")
  );
  assert_eq!(client.add_note(9_999, &note("x")).await.expect_err("no item").code(), Some("not-found"));
}

#[tokio::test]
async fn a_wait_for_notes_ends_when_one_is_appended() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "one").await;
  let waiting = {
    let client = client.clone();
    tokio::spawn(async move {
      client
        .notes(
          item.id,
          &WaitQuery {
            wait_ms: Some(60_000),
            ..WaitQuery::default()
          },
        )
        .await
    })
  };
  let appended = client.add_note(item.id, &note("one more thing")).await.expect("appended");
  let page = waiting.await.expect("the wait ends").expect("read");
  assert_eq!(page.items, [appended]);

  let nothing = WaitQuery {
    wait_ms: Some(20),
    after: Some(page.items[0].id),
    ..WaitQuery::default()
  };
  assert!(client.notes(item.id, &nothing).await.expect("read").items.is_empty());
}

#[tokio::test]
async fn reports_are_appended_oldest_first() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "one").await;
  for (kind, body) in [(ReportKind::Progress, "halfway"), (ReportKind::Final, "done, tests pass")] {
    let report = NewReport {
      kind,
      body: body.to_owned(),
      actor_name: "builder".to_owned(),
      labels: Default::default(),
    };
    client.add_report(item.id, &report).await.expect("appended");
  }
  let reports = client.reports(item.id, &PageQuery::default()).await.expect("read");
  let kinds: Vec<ReportKind> = reports.items.iter().map(|report| report.kind).collect();
  assert_eq!(kinds, [ReportKind::Progress, ReportKind::Final]);

  let wrong = service
    .raw(reqwest::Method::POST, &format!("/items/{}/reports", item.id))
    .json(&serde_json::json!({ "kind": "rumour", "body": "x", "actorName": "y" }))
    .send()
    .await
    .expect("answered");
  assert_eq!(wrong.status(), 400);
}

#[tokio::test]
async fn a_report_in_any_language_is_kept_and_answered_exactly_as_written() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "one").await;
  // A worker's account in the requester's language, Korean here: a heading, numbered lines and a closing
  // line of figures, long enough that any cut would show.
  let line = "작업을 끝냈습니다";
  let body = format!(
    "## {line}\n\n{}\n\n{line} 12/12",
    (1..=400).map(|n| format!("{n}. {line}")).collect::<Vec<_>>().join("\n")
  );
  let report = NewReport {
    kind: ReportKind::Final,
    body: body.clone(),
    actor_name: "builder".to_owned(),
    labels: Default::default(),
  };

  let appended = client.add_report(item.id, &report).await.expect("appended");
  let read = client.reports(item.id, &PageQuery::default()).await.expect("read");

  assert_eq!(appended.body, body, "answered as written");
  assert_eq!(read.items[0].body, body, "kept whole, byte for byte");
  assert!(body.len() > 10_000 && read.items[0].body.chars().count() == body.chars().count());
}
