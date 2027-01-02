//! A unit calls the service under a key of its own (docs/api.md, "Access"): the account service names the unit the
//! key belongs to and says whether it holds what the call needs, for the person the call acts for where one is named,
//! no key it does not know passes, the supervisors' voice is a membership, the service's own relations are declared
//! under its key, and each owner it writes, the platform's among them, is written under it too.

use crate::support;
use crate::support::{PATIENCE, STRANGER, build_item};

use std::time::Duration;

use bmo_job::declared;
use bmo_job::relations::Relations;
use bmo_job_client::{
  EventQuery, ItemQuery, ItemState, NewItem, NewQuestion, QuestionAddressee, QueueChange, QueueQuery,
  QueueState, ScopeDeletion, ScopeRoom,
};

use support::{ACCOUNTS_TOKEN, Accounts, Service};

const OWN_KEY: &str = "job-own-key";
const AGENCY_KEY: &str = "agency-key";
const WEB_KEY: &str = "web-key";
const TESTBED_KEY: &str = "testbed-key";
const PROJECT_KEY: &str = "project-key";
const NOBODY_KEY: &str = "nobody-key";
const PERSON: i64 = 7;

/// The service judging as the deployment does, under a key of its own, with the keys of five units known to the
/// account service and the relations the service's design declares standing as tuples.
async fn keyed() -> Service {
  let service = Service::start_judging(|accounts| {
    Relations::at(&accounts.url, ACCOUNTS_TOKEN).keyed(Some(OWN_KEY.to_owned()))
  })
  .await;
  for (key, namespace) in [
    (AGENCY_KEY, "agency"),
    (WEB_KEY, "web"),
    (TESTBED_KEY, "testbed"),
    (PROJECT_KEY, "project"),
    (NOBODY_KEY, "unit-a"),
  ] {
    service.accounts.know_key(key, namespace);
  }
  let designed = declared::designed().expect("the relations read");
  for line in &designed {
    service.accounts.give(&line.subject, &line.relation, &line.object);
  }
  // The project unit is attached: the core gives it what it states itself, among the open lines.
  for object in ["job/item:*", "job/queue:*"] {
    let open = |line: &bmo_app_service::Designed| {
      line.subject == "service:?" && line.relation == "editor" && line.object == object
    };
    assert!(designed.iter().any(open), "{object} is open to an attached service");
    service.accounts.give("service:project", "editor", object);
  }
  service
}

fn asked(text: &str) -> NewQuestion {
  support::recommended(NewQuestion {
    asker_name: "tester".to_owned(),
    text: text.to_owned(),
    choices: vec!["Take the left road.".to_owned(), "Take the right road.".to_owned()],
    addressee: Some(QuestionAddressee::Person),
    ..NewQuestion::default()
  })
}

#[tokio::test]
async fn a_key_the_account_service_does_not_know_is_refused_and_no_bearer_at_all_is_unauthorized() {
  let service = keyed().await;

  let unknown = service.client_with("a-key-nobody-holds").health().await.expect_err("not a key");
  assert_eq!((unknown.status(), unknown.code()), (Some(403), Some("forbidden")));
  let unknown = service.client_with("a-key-nobody-holds").items(&ItemQuery::default()).await;
  assert_eq!(unknown.expect_err("not a key").status(), Some(403));

  let bare = reqwest::get(format!("{}/items", service.url)).await.expect("answered");
  assert_eq!(bare.status().as_u16(), 401);
  let empty = service.client_with("").health().await.expect_err("an empty bearer");
  assert_eq!((empty.status(), empty.code()), (Some(401), Some("unauthorized")));
}

#[tokio::test]
async fn a_key_that_holds_nothing_is_refused_on_every_class_of_route() {
  let service = keyed().await;
  let item = service.client().create_item(&build_item("sweep the yard")).await.expect("raised");
  let nobody = service.client_with(NOBODY_KEY);

  let health = nobody.health().await.expect_err("health");
  assert_eq!((health.status(), health.code()), (Some(403), Some("forbidden")));
  assert_eq!(nobody.items(&ItemQuery::default()).await.expect_err("the list").status(), Some(403));
  assert_eq!(nobody.item(item.id).await.expect_err("one item").status(), Some(403));
  assert_eq!(nobody.queues(&QueueQuery::default()).await.expect_err("the queues").status(), Some(403));
  assert_eq!(nobody.queue("build").await.expect_err("one queue").status(), Some(403));
  assert_eq!(
    nobody.create_item(&build_item("take it")).await.expect_err("a raise").status(),
    Some(403)
  );
  assert_eq!(nobody.ask(&asked("Which way?")).await.expect_err("an ask").status(), Some(403));
}

#[tokio::test]
async fn a_unit_reaches_what_its_declared_relations_cover_and_no_more() {
  let service = keyed().await;

  service
    .client_with(TESTBED_KEY)
    .health()
    .await
    .expect("the testbed reads the readiness");
  let refused = service
    .client_with(TESTBED_KEY)
    .create_item(&build_item("not for the testbed"))
    .await
    .expect_err("it holds viewer on the health alone");
  assert_eq!((refused.status(), refused.code()), (Some(403), Some("forbidden")));
  assert_eq!(
    refused.refusal().and_then(|body| body.who_may.as_deref()),
    Some(
      "A unit the account service holds editor on the items for, which the service's declared relations or \
       whoever governs this service give."
    )
  );

  let agency = service.client_with(AGENCY_KEY);
  let item = agency.create_item(&build_item("tidy the shelf")).await.expect("the agency raises");
  assert_eq!(item.state, ItemState::Draft, "a unit's own raise is a draft, as the platform's was");
  agency.item(item.id).await.expect("and reads it");
  let listed = agency.items(&ItemQuery::default()).await.expect("and lists");
  assert_eq!(listed.items.len(), 1);
  agency.queue("build").await.expect("and reads the queue");

  let item = service.client_with(WEB_KEY).item(item.id).await.expect("the console reads its own");
  assert_eq!(item.title, "tidy the shelf");
}

#[tokio::test]
async fn an_answer_says_the_key_was_taken_where_a_refusal_is_not_the_key_s() {
  let service = keyed().await;
  let item = service.client().create_item(&build_item("sweep the yard")).await.expect("raised");
  let taken = |key: &'static str, person: Option<i64>| {
    let mut request = reqwest::Client::new()
      .get(format!("{}/items/{}", service.url, item.id))
      .bearer_auth(key);
    if let Some(person) = person {
      request = request.header("Acting-Account", person);
    }

    async move {
      let answer = request.send().await.expect("answered");
      (answer.status().as_u16(), answer.headers().contains_key("key-taken"))
    }
  };

  assert_eq!(taken(AGENCY_KEY, None).await, (200, true));
  assert_eq!(taken(NOBODY_KEY, None).await, (403, false), "the unit holds nothing");
  assert_eq!(taken(NOBODY_KEY, Some(PERSON)).await, (403, false), "the unit acts for nobody");
  assert_eq!(taken(WEB_KEY, Some(PERSON)).await, (403, true), "the person holds nothing");
  assert_eq!(taken(support::TOKEN, None).await, (200, false), "a token is no key");
}

#[tokio::test]
async fn the_project_unit_works_its_items_and_queues_and_nothing_of_the_whole_service() {
  let service = keyed().await;
  let project = service.client_with(PROJECT_KEY);

  let item = project.create_item(&build_item("plan the goal")).await.expect("files");
  project.items(&ItemQuery::default()).await.expect("lists");
  project.item(item.id).await.expect("reads");
  let paused = QueueChange {
    state: Some(QueueState::Paused),
    ..QueueChange::default()
  };
  project.change_queue("build", &paused).await.expect("holds its queue");

  let scoped = NewItem {
    scope: Some("project:7".to_owned()),
    ..build_item("reach the goal")
  };
  let scoped = project.create_item(&scoped).await.expect("files under its scope");
  let room = ScopeRoom {
    room_id: Some(-1001),
  };
  project.set_scope_room("project:7", &room).await.expect("binds the scope's room");
  assert_eq!(project.item(scoped.id).await.expect("reads").room_id, Some(-1001));
  let refused = project
    .delete_scope("project:7", &ScopeDeletion::default())
    .await
    .expect_err("the scope");
  assert_eq!(refused.status(), Some(403));

  let refused = project.events_page(&EventQuery::default()).await.expect_err("the service's stream");
  assert_eq!(refused.status(), Some(403));
}

#[tokio::test]
async fn a_unit_acts_for_a_person_only_where_it_acts_for_them_and_they_hold_the_relation() {
  let service = keyed().await;
  let item = service
    .client_with(AGENCY_KEY)
    .create_item(&NewItem {
      account: Some(PERSON),
      ..build_item("mend the gate")
    })
    .await
    .expect("raised for the person");
  assert!(service.accounts.written(PERSON, "owner", &format!("job/item:{}", item.id)));

  let console = |person| service.client_with(WEB_KEY).acting_for(person);
  console(PERSON).item(item.id).await.expect("the console acts for the owner");
  let refused = console(STRANGER).item(item.id).await.expect_err("the person holds nothing on it");
  assert_eq!((refused.status(), refused.code()), (Some(403), Some("forbidden")));

  let listed = console(PERSON).items(&ItemQuery::default()).await.expect("the person's list");
  assert_eq!(listed.items.len(), 1);
  let listed = console(STRANGER).items(&ItemQuery::default()).await.expect("the stranger's list");
  assert!(listed.items.is_empty(), "a list is narrowed to what the person views");

  let testbed = service.client_with(TESTBED_KEY).acting_for(PERSON);
  let refused = testbed.item(item.id).await.expect_err("the testbed acts for nobody");
  assert_eq!((refused.status(), refused.code()), (Some(403), Some("forbidden")));
  let refused = testbed.items(&ItemQuery::default()).await.expect_err("nor lists for them");
  assert_eq!(refused.status(), Some(403));
}

#[tokio::test]
async fn a_member_of_the_supervisors_speaks_as_the_supervisor_and_a_unit_that_is_not_does_not() {
  let service = keyed().await;
  service.accounts.give("service:unit-a", "editor", "job/item:*");
  service.accounts.give("service:unit-a", "editor", "job/service:root");

  let by_agency = service.client_with(AGENCY_KEY).ask(&asked("Which way?")).await.expect("asked");
  assert_eq!(by_agency.addressee, QuestionAddressee::Person, "the supervisors may put it to a person");
  let by_another = service.client_with(NOBODY_KEY).ask(&asked("Which way?")).await.expect("asked");
  assert_eq!(by_another.addressee, QuestionAddressee::Supervisor, "any other asks the supervisor");
}

#[tokio::test]
async fn a_unit_s_key_is_asked_about_under_the_service_s_own_key() {
  let service = keyed().await;
  service
    .client_with(TESTBED_KEY)
    .health()
    .await
    .expect("the testbed reads the readiness");

  let checks: Vec<_> = service
    .accounts
    .keys_heard()
    .into_iter()
    .filter(|(route, _)| route == "callers")
    .collect();
  assert!(!checks.is_empty());
  assert!(checks.iter().all(|(_, key)| key.as_deref() == Some(OWN_KEY)), "{checks:?}");
}

#[tokio::test]
async fn a_platform_raise_makes_the_platform_its_owner_under_the_service_s_key() {
  let service = keyed().await;
  let item = service
    .client_with(AGENCY_KEY)
    .create_item(&build_item("sort the mail"))
    .await
    .expect("raised");

  assert!(service.accounts.written_for("system:root", "owner", &format!("job/item:{}", item.id)));
  let heard = service.accounts.keys_heard();
  assert!(heard.iter().any(|(route, _)| route == "write"));
  assert!(
    heard.iter().all(|(_, key)| key.as_deref() == Some(OWN_KEY)),
    "every check and write carries the service's key: {heard:?}"
  );
}

#[tokio::test]
async fn a_platform_raise_is_kept_while_the_account_service_is_down_and_its_owner_is_written_later() {
  let service = keyed().await;
  let item = service.client().create_item(&build_item("feed the cat")).await.expect("raised");
  service.accounts.set_down(true);
  let second = service
    .client()
    .create_item(&build_item("water the plants"))
    .await
    .expect("kept all the same");
  service.accounts.set_down(false);

  let relations = Relations::at(&service.accounts.url, ACCOUNTS_TOKEN).keyed(Some(OWN_KEY.to_owned()));
  assert_eq!(bmo_job::owners::write_owners(&service.store, &relations).await.expect("a pass"), 0);
  for id in [item.id, second.id] {
    assert!(service.accounts.written_for("system:root", "owner", &format!("job/item:{id}")));
  }
}

#[tokio::test]
async fn a_key_is_refused_while_the_account_service_cannot_be_asked() {
  let service = keyed().await;
  service.accounts.set_down(true);

  let refused = service.client_with(AGENCY_KEY).health().await.expect_err("nothing judges it");
  assert_eq!((refused.status(), refused.code()), (Some(503), Some("access-unchecked")));
}

#[tokio::test]
async fn standalone_and_an_unnamed_account_service_take_no_key() {
  for (case, judging) in [
    ("standalone", (|_: &Accounts| Relations::standalone()) as fn(&Accounts) -> Relations),
    ("no account service", |_| Relations::none()),
  ] {
    let service = Service::start_judging(judging).await;
    let refused = service.client_with(AGENCY_KEY).health().await.expect_err("a key judged by nobody");
    assert_eq!((refused.status(), refused.code()), (Some(401), Some("unauthorized")), "{case}");
    service.client().health().await.expect("the token is taken as before");
  }
}

#[tokio::test]
async fn the_relations_are_declared_under_the_service_s_key_and_a_refusal_is_not_asked_again() {
  let service = keyed().await;
  let relations = Relations::at(&service.accounts.url, ACCOUNTS_TOKEN).keyed(Some(OWN_KEY.to_owned()));
  declared::keep_declared(relations.clone(), Duration::from_millis(1)).await;

  let sent = service.accounts.declarations();
  assert_eq!(sent.len(), 1);
  assert_eq!(sent[0].0.as_deref(), Some(OWN_KEY));
  let lines = sent[0].1["relations"].as_array().expect("the lines");
  assert_eq!(lines.len(), declared::designed().expect("the relations read").len());
  assert!(lines.iter().all(|line| line["why"].as_str().is_some_and(|why| !why.is_empty())));

  service.accounts.refuse_declarations(400);
  let lines = declared::designed().expect("the relations read");
  let refused = relations.declare(&lines, Duration::from_millis(1)).await.expect_err("refused");
  assert!(refused.contains("400"), "{refused}");
  assert_eq!(service.accounts.declarations().len(), 2, "a refusal is asked once");
}

#[tokio::test]
async fn a_service_without_a_key_declares_nothing() {
  let service = Service::start().await;
  let lines = declared::designed().expect("the relations read");
  let refused = Relations::at(&service.accounts.url, ACCOUNTS_TOKEN)
    .declare(&lines, Duration::from_millis(1))
    .await
    .expect_err("no key");

  assert!(refused.contains("key"), "{refused}");
  assert!(service.accounts.declarations().is_empty());
}

/// The writer of the waiting owners outlives its first clean pass: a platform owner the account service does not
/// take later is written once it answers again.
#[tokio::test]
async fn an_owner_missed_while_the_service_runs_is_written_without_a_restart() {
  let service = keyed().await;
  let relations = Relations::at(&service.accounts.url, ACCOUNTS_TOKEN).keyed(Some(OWN_KEY.to_owned()));
  let missed = async |title: &str| {
    service.accounts.set_down(true);
    let item = service.client().create_item(&build_item(title)).await.expect("kept all the same");
    service.accounts.set_down(false);
    format!("job/item:{}", item.id)
  };
  let written = async |object: String| {
    tokio::time::timeout(PATIENCE, async {
      while !service.accounts.written_for("system:root", "owner", &object) {
        tokio::time::sleep(Duration::from_millis(1)).await;
      }
    })
    .await
    .unwrap_or_else(|_| panic!("the owner of {object} was never written"));
  };

  let first = missed("feed the cat").await;
  let writing = tokio::spawn(bmo_job::owners::keep_writing_owners(
    service.store.clone(),
    relations,
    Duration::from_millis(1),
  ));
  written(first).await;
  let second = missed("water the plants").await;
  written(second).await;

  writing.abort();
}
