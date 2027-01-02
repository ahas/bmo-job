//! The schema's starting point and its steps (docs/schema.md): a database with no tables takes the 1.0.0 baseline
//! whole and every step after it, an install at the baseline takes the steps it lacks and keeps its rows, and one
//! of an older version is refused.

use bmo_job::{Clock, Store};

const SCHEMA: &str = include_str!("../src/store/schema.sql");

/// The version the steps bring a store to, the current one.
const CURRENT: i64 = 26;

/// The steps from the baseline, version 9, to the current version.
const STEPS: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql"),
  include_str!("../src/store/migrate_v13.sql"),
  include_str!("../src/store/migrate_v14.sql"),
  include_str!("../src/store/migrate_v15.sql"),
  include_str!("../src/store/migrate_v16.sql"),
  include_str!("../src/store/migrate_v17.sql"),
  include_str!("../src/store/migrate_v18.sql"),
  include_str!("../src/store/migrate_v19.sql"),
  include_str!("../src/store/migrate_v20.sql"),
  include_str!("../src/store/migrate_v21.sql"),
  include_str!("../src/store/migrate_v22.sql"),
  include_str!("../src/store/migrate_v23.sql"),
  include_str!("../src/store/migrate_v24.sql"),
  include_str!("../src/store/migrate_v25.sql")
);

/// The steps as far as version 23, which is where an install stands that keeps no goals.
const THROUGH_V23: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql"),
  include_str!("../src/store/migrate_v13.sql"),
  include_str!("../src/store/migrate_v14.sql"),
  include_str!("../src/store/migrate_v15.sql"),
  include_str!("../src/store/migrate_v16.sql"),
  include_str!("../src/store/migrate_v17.sql"),
  include_str!("../src/store/migrate_v18.sql"),
  include_str!("../src/store/migrate_v19.sql"),
  include_str!("../src/store/migrate_v20.sql"),
  include_str!("../src/store/migrate_v21.sql"),
  include_str!("../src/store/migrate_v22.sql")
);

/// The steps as far as version 20, which is where an install stands whose priorities still count the other way.
const THROUGH_V20: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql"),
  include_str!("../src/store/migrate_v13.sql"),
  include_str!("../src/store/migrate_v14.sql"),
  include_str!("../src/store/migrate_v15.sql"),
  include_str!("../src/store/migrate_v16.sql"),
  include_str!("../src/store/migrate_v17.sql"),
  include_str!("../src/store/migrate_v18.sql"),
  include_str!("../src/store/migrate_v19.sql")
);

/// The steps as far as version 16, which is where an install stands whose items name no account.
const THROUGH_V16: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql"),
  include_str!("../src/store/migrate_v13.sql"),
  include_str!("../src/store/migrate_v14.sql"),
  include_str!("../src/store/migrate_v15.sql")
);

/// The steps as far as version 15, which is where an install stands whose questions name no account that answers.
const THROUGH_V15: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql"),
  include_str!("../src/store/migrate_v13.sql"),
  include_str!("../src/store/migrate_v14.sql")
);

/// The steps as far as version 14, which is where an install stands whose items hold no texts of their own.
const THROUGH_V14: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql"),
  include_str!("../src/store/migrate_v13.sql")
);

/// The steps as far as version 11, which is where an install whose closes still stand as labels is left.
const BEFORE: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql")
);

/// The steps as far as version 12, which is where an install stands whose plan is still written in lines.
const THROUGH_V12: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql")
);

// Every object of the database as SQLite keeps it, and its user version.
async fn shape(pool: &sqlx::SqlitePool) -> (i64, Vec<(String, String)>) {
  let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(pool).await.expect("the version");
  let objects: Vec<(String, String)> = sqlx::query_as(
    "SELECT name, COALESCE(sql, '') FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
  )
  .fetch_all(pool)
  .await
  .expect("the objects");
  (version, objects)
}

// A database at `version` holding the baseline's schema, an item and a task, as an install left it.
async fn installed(directory: &tempfile::TempDir, version: i64) -> String {
  let path = directory.path().join("job.db");
  let url = format!("sqlite://{}?mode=rwc", path.display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!(
    "{SCHEMA} INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, \
     created_at, changed_at) VALUES ('An item', 'Its brief', 'todo', 'todo', 1, 0, '{{}}', '[]', 1, 1); \
     INSERT INTO tasks (item_id, stage, title, state, changed_at) VALUES (1, 1, 'A step', 'waiting', 1); \
     PRAGMA user_version = {version};"
  ))
  .execute(&pool)
  .await
  .expect("the install");
  pool.close().await;
  url
}

#[tokio::test]
async fn a_database_with_no_tables_takes_the_baseline_whole_and_every_step() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = format!("sqlite://{}?mode=rwc", directory.path().join("job.db").display());
  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let opened = sqlx::SqlitePool::connect(&url).await.expect("the store");

  let laid_directory = tempfile::tempdir().expect("a directory");
  let laid_url = format!("sqlite://{}?mode=rwc", laid_directory.path().join("job.db").display());
  let laid = sqlx::SqlitePool::connect(&laid_url).await.expect("the store");
  sqlx::raw_sql(&format!("{SCHEMA} {STEPS} PRAGMA user_version = {CURRENT};"))
    .execute(&laid)
    .await
    .expect("the schema");

  assert_eq!(shape(&opened).await, shape(&laid).await);
  assert_eq!(shape(&opened).await.0, CURRENT);
}

/// An install at version 14, whose items hold their words in one brief, takes the step for the three texts and
/// keeps every row as it stands: an old item is answered as it was written, with no background, no goal, an empty
/// conversation and no rewrite (docs/schema.md).
#[tokio::test]
async fn an_install_at_version_14_takes_the_three_texts_and_keeps_its_briefs() {
  let directory = tempfile::tempdir().expect("a directory");
  let path = directory.path().join("job.db");
  let url = format!("sqlite://{}?mode=rwc", path.display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!(
    r#"{SCHEMA} {THROUGH_V14}
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Written before', 'One long text', 'open', 'todo', 1, 0, '{{}}', '[]', 1, 1);
     PRAGMA user_version = 14;"#
  ))
  .execute(&pool)
  .await
  .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, CURRENT, "the steps are taken");
  let stood: (String, Option<String>, Option<String>, String, Option<i64>) = sqlx::query_as(
    "SELECT brief, background, goal, conversation, account FROM items WHERE title = 'Written before'",
  )
  .fetch_one(&pool)
  .await
  .expect("the item");

  assert_eq!(
    stood,
    ("One long text".to_owned(), None, None, "[]".to_owned(), None),
    "an old item keeps its brief, takes no invented texts and stays the platform's own"
  );
  let rewrites: i64 = sqlx::query_scalar("SELECT count(*) FROM rewrites")
    .fetch_one(&pool)
    .await
    .expect("the table");
  assert_eq!(rewrites, 0, "a step writes no history");
}

#[tokio::test]
async fn an_install_at_the_baseline_takes_the_steps_it_lacks_and_keeps_its_rows() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = installed(&directory, 9).await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  let fresh_directory = tempfile::tempdir().expect("a directory");
  let fresh_url = format!("sqlite://{}?mode=rwc", fresh_directory.path().join("job.db").display());
  Store::open(&fresh_url, Clock::manual(0)).await.expect("the store opens").close().await;
  let fresh = sqlx::SqlitePool::connect(&fresh_url).await.expect("the store");
  assert_eq!(shape(&pool).await, shape(&fresh).await);

  let titles: Vec<String> =
    sqlx::query_scalar("SELECT title FROM items").fetch_all(&pool).await.expect("the items");
  assert_eq!(titles, ["An item"]);
  let tasks: Vec<(String, Option<i64>, Option<String>)> =
    sqlx::query_as("SELECT title, after_item_id, after_repository FROM tasks")
      .fetch_all(&pool)
      .await
      .expect("the tasks");
  assert_eq!(tasks, [("A step".to_owned(), None, None)]);
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens again").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  assert_eq!(shape(&pool).await, shape(&fresh).await, "a current database is read as it stands");
}

// An install at version 12 whose item carries its closes as labels, and whose work order names no live stage.
async fn closed_at_v12(directory: &tempfile::TempDir) -> String {
  let path = directory.path().join("job.db");
  let url = format!("sqlite://{}?mode=rwc", path.display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!(
    r#"{SCHEMA} {BEFORE}
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Waiting', 'Its brief', 'leased', 'todo', 1, 0,
               '{{"lane":"todo","close-phase":"waiting-batch","close-commit":"aaa1","close-phase:chat":"waiting-batch","close-commit:chat":"aaa1","close-phase:web":"testing"}}', '[]', 1, 1);
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Older', 'Its brief', 'leased', 'todo', 2, 0,
               '{{"close-phase:drive":"waiting-live","close-commit:drive":"bbb2"}}', '[]', 1, 1);
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Unclosed', 'Its brief', 'open', 'todo', 3, 0, '{{}}', '[]', 1, 1);
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('One close', 'Its brief', 'leased', 'todo', 4, 0,
               '{{"close-phase":"waiting-batch","close-commit":"ccc3"}}', '[]', 1, 1);
     INSERT INTO work_orders (item_id, purpose, directive, steps, state, changed_at)
       VALUES (1, 'p', 'd', '["one","two"]', 'running', 1);
     PRAGMA user_version = 12;"#
  ))
  .execute(&pool)
  .await
  .expect("the install");
  pool.close().await;
  url
}

// An install whose plan is still written as lines: the step of a line changes no repository of its own and is
// examined as it ends, which is what its task is given with the plan written whole.
#[tokio::test]
async fn an_install_whose_plan_is_still_written_in_lines_takes_whole_steps() {
  let directory = tempfile::tempdir().expect("a directory");
  let path = directory.path().join("job.db");
  let url = format!("sqlite://{}?mode=rwc", path.display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!(
    r#"{SCHEMA} {THROUGH_V12}
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Planned', 'Its brief', 'leased', 'todo', 1, 0, '{{}}', '[]', 1, 1);
     INSERT INTO work_orders (item_id, purpose, directive, steps, live_stage, state, changed_at)
       VALUES (1, 'p', 'd', '["read","build"]', 2, 'running', 1);
     INSERT INTO tasks (item_id, stage, title, state, changed_at) VALUES (1, 1, 'read', 'done', 1);
     PRAGMA user_version = 13;"#
  ))
  .execute(&pool)
  .await
  .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  let steps: String = sqlx::query_scalar("SELECT steps FROM work_orders WHERE item_id = 1")
    .fetch_one(&pool)
    .await
    .expect("the plan");
  assert_eq!(
    steps,
    r#"[{"title":"read","repository":null,"examined":true},{"title":"build","repository":null,"examined":true}]"#
  );
  assert_eq!(
    sqlx::query_scalar::<_, String>("SELECT steps FROM work_orders WHERE item_id = 1")
      .fetch_one(&pool)
      .await
      .expect("the plan read again"),
    steps,
    "the plan whole is written once"
  );

  let task: (i64, Option<String>) =
    sqlx::query_as("SELECT examined, repository FROM tasks WHERE item_id = 1 AND stage = 1")
      .fetch_one(&pool)
      .await
      .expect("the task");
  assert_eq!(task, (1, None), "the task of a line is examined and changes no repository");
}

#[tokio::test]
async fn an_install_with_its_closes_written_as_labels_takes_a_record_and_loses_the_labels() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = closed_at_v12(&directory).await;

  bmo_job::Store::open(&url, Clock::manual(0))
    .await
    .expect("the store opens")
    .close()
    .await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  let stood: Vec<(String, String, String)> =
    sqlx::query_as("SELECT title, labels, close_record FROM items ORDER BY id")
      .fetch_all(&pool)
      .await
      .expect("the items");
  let (title, labels, record) = &stood[0];

  assert_eq!(title, "Waiting");
  assert_eq!(labels, r#"{"lane":"todo"}"#, "every close label is taken back, the rest kept");
  assert_eq!(
    serde_json::from_str::<Vec<serde_json::Value>>(record).expect("a JSON array").len(),
    2,
    "one entry per repository the item carried a pair for, the summing pair among them not twice: {record}"
  );
  assert!(
    record.contains(r#""phase":"waiting-batch""#) && record.contains(r#""commit":"aaa1""#),
    "{record}"
  );
  assert!(
    stood[1].2.contains(r#""phase":"waiting-batch""#),
    "a close an older service left waiting-live waits for its batch like any other: {}",
    stood[1].2
  );
  assert_eq!(stood[2].2, "[]", "an item never closed carries nothing");
  assert_eq!(
    stood[3].2, r#"[{"repository":null,"phase":"waiting-batch","commit":"ccc3"}]"#,
    "an item whose one close named no repository keeps that one entry: {}",
    stood[3].2
  );
  assert_eq!(stood[1].1, "{}", "a pair with no label left beside it leaves an empty map");

  let live: Vec<(Option<i64>,)> = sqlx::query_as("SELECT live_stage FROM work_orders ORDER BY item_id")
    .fetch_all(&pool)
    .await
    .expect("orders");
  assert_eq!(live, vec![(None,)], "a plan written without the mark has no live stage");
}

#[tokio::test]
async fn an_install_short_of_the_last_release_before_the_baseline_is_refused() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = installed(&directory, 8).await;

  let refused = Store::open(&url, Clock::manual(0)).await.expect_err("an older version is refused");
  assert!(format!("{refused:?}").contains("version 8"), "{refused:?}");
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  assert_eq!(shape(&pool).await.0, 8);
}

/// An install at version 15 takes the step for the account that answers a question and keeps its questions as
/// they stand, each naming no account (docs/schema.md).
#[tokio::test]
async fn an_install_at_version_15_keeps_its_questions_naming_no_account() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = format!("sqlite://{}?mode=rwc", directory.path().join("job.db").display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!(
    r#"{SCHEMA} {THROUGH_V15}
     INSERT INTO questions (asker_name, text, choices, state, due_told, created_at)
       VALUES ('asker', 'Which way?', '["a","b"]', 'open', 0, 1);
     PRAGMA user_version = 15;"#
  ))
  .execute(&pool)
  .await
  .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, CURRENT, "the steps are taken");
  let stood: (String, Option<String>) =
    sqlx::query_as("SELECT text, addressee_account FROM questions WHERE asker_name = 'asker'")
      .fetch_one(&pool)
      .await
      .expect("the question");

  assert_eq!(stood, ("Which way?".to_owned(), None), "an old question names no account");
}

/// An item as an install at version 16 kept it: `(id, labels, requester, scope, raised from)`.
type KeptItem<'a> = (i64, &'a str, Option<&'a str>, Option<&'a str>, Option<i64>);

// A database at version 16 holding `items`, as an install left it.
async fn installed_at_v16(directory: &tempfile::TempDir, items: &[KeptItem<'_>]) -> String {
  let url = format!("sqlite://{}?mode=rwc", directory.path().join("job.db").display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!("{SCHEMA} {THROUGH_V16} PRAGMA user_version = 16;"))
    .execute(&pool)
    .await
    .expect("the install");
  for (id, labels, requester, scope, raised_by) in items {
    sqlx::query(
      "INSERT INTO items (id, title, brief, state, queue_name, position, priority, requester_name, scope, labels, \
       approvals, raised_by, created_at, changed_at) VALUES ($1, 'An item', '', 'done', 'todo', $1, 0, $2, $3, $4, \
       '[]', $5, 1, 1)",
    )
    .bind(id)
    .bind(requester)
    .bind(scope)
    .bind(labels)
    .bind(raised_by)
    .execute(&pool)
    .await
    .expect("an item");
  }
  pool.close().await;
  url
}

/// An install at version 16 gives each item the account its own record names, and puts every one that takes an
/// account in line for its owner relation; an item with no trace takes none (docs/schema.md, version 17).
#[tokio::test]
async fn an_install_at_version_16_gives_its_items_the_accounts_their_records_name() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = installed_at_v16(
    &directory,
    &[
      (1, r#"{"account":"7"}"#, Some("tester"), Some("100"), None),
      (2, "{}", None, None, Some(1)),
      (3, "{}", None, None, Some(2)),
      (4, "{}", None, Some("100"), None),
      (5, "{}", Some("tester"), None, None),
      (6, "{}", Some("100"), None, None),
      (7, r#"{"requester_id":"100"}"#, None, None, None),
      (8, r#"{"account":"8"}"#, None, Some("200"), None),
      (9, r#"{"account":"9"}"#, None, Some("200"), None),
      (10, "{}", None, Some("200"), None),
      (11, r#"{"account":"none"}"#, Some("someone"), None, None),
      (12, "{}", None, None, Some(12)),
    ],
  )
  .await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, CURRENT, "the steps are taken");
  let accounts: Vec<(i64, Option<i64>)> = sqlx::query_as("SELECT id, account FROM items ORDER BY id")
    .fetch_all(&pool)
    .await
    .expect("the items");
  assert_eq!(
    accounts,
    vec![
      (1, Some(7)),
      (2, Some(7)),
      (3, Some(7)),
      (4, Some(7)),
      (5, Some(7)),
      (6, Some(7)),
      (7, Some(7)),
      (8, Some(8)),
      (9, Some(9)),
      (10, None),
      (11, None),
      (12, None),
    ],
    "a label, the line raised from, and a scope or requester tied to one account each name it; a scope tied to \
     two, a label naming no account and a line of its own name none"
  );
  let waiting: Vec<(i64,)> = sqlx::query_as("SELECT item_id FROM owners_unwritten ORDER BY item_id")
    .fetch_all(&pool)
    .await
    .expect("the line");
  assert_eq!(
    waiting,
    (1..=12).map(|id| (id,)).collect::<Vec<_>>(),
    "every item waits for its owner: the person it took, or the platform where it took none"
  );
}

/// The owners waiting are written to the account service and let go; while it is down they stay and are counted,
/// and a later pass writes them (docs/api.md, "Access").
#[tokio::test]
async fn the_owners_waiting_are_written_once_the_account_service_answers() {
  use bmo_job::owners::write_owners;
  use bmo_job::relations::Relations;

  let directory = tempfile::tempdir().expect("a directory");
  let url = installed_at_v16(
    &directory,
    &[
      (1, r#"{"account":"7"}"#, None, None, None),
      (2, r#"{"account":"8"}"#, None, None, None),
      (3, "{}", None, None, None),
    ],
  )
  .await;
  let store = Store::open(&url, Clock::manual(0)).await.expect("the store opens");
  let (accounts, answering) = crate::support::Accounts::start().await;
  let relations = Relations::at(&accounts.url, crate::support::ACCOUNTS_TOKEN);

  accounts.set_down(true);
  assert_eq!(
    write_owners(&store, &relations).await.expect("a pass"),
    3,
    "all wait while the service is down"
  );
  assert!(!accounts.written(7, "owner", "job/item:1"));

  accounts.set_down(false);
  assert_eq!(
    write_owners(&store, &relations).await.expect("a pass"),
    0,
    "none is left once it answers"
  );
  assert!(accounts.written(7, "owner", "job/item:1"));
  assert!(accounts.written(8, "owner", "job/item:2"));
  assert!(
    accounts.written_for("system:root", "owner", "job/item:3"),
    "an item holding no account is the platform's own"
  );
  assert!(
    store.owners_unwritten(0, 10).await.expect("the line").is_empty(),
    "each is let go once written"
  );
  answering.abort();
}

/// An item whose account the account service does not know is let go unwritten after one call, its account as it
/// was; a 404 that does not say so leaves the item waiting (docs/api.md, "Access").
#[tokio::test]
async fn an_owner_whose_account_is_gone_is_not_tried_again() {
  use bmo_job::owners::write_owners;
  use bmo_job::relations::Relations;

  let directory = tempfile::tempdir().expect("a directory");
  let url = installed_at_v16(
    &directory,
    &[(1, r#"{"account":"7"}"#, None, None, None), (2, r#"{"account":"8"}"#, None, None, None)],
  )
  .await;
  let store = Store::open(&url, Clock::manual(0)).await.expect("the store opens");
  let (accounts, answering) = crate::support::Accounts::start().await;
  let relations = Relations::at(&accounts.url, crate::support::ACCOUNTS_TOKEN);

  accounts.set_unrouted(true);
  assert_eq!(write_owners(&store, &relations).await.expect("a pass"), 2);

  accounts.set_unrouted(false);
  accounts.remove(7);
  assert_eq!(write_owners(&store, &relations).await.expect("a pass"), 0);
  assert!(accounts.written(8, "owner", "job/item:2"));
  assert!(!accounts.written(7, "owner", "job/item:1"));
  assert!(!accounts.written_for("system:root", "owner", "job/item:1"));
  assert_eq!(store.item(1).await.expect("the item").account, Some(7));

  let asked = accounts.asked();
  assert_eq!(write_owners(&store, &relations).await.expect("a pass"), 0);
  assert_eq!(accounts.asked(), asked, "nothing is asked of it again");
  answering.abort();
}

/// An install at version 16 stands items in the queue that carry no waiting reason; the step for the reason
/// puts the queue's own reason on each of them, keeps a reason an item already carries, and touches nothing
/// of an item set aside (docs/api.md, "Its waiting reason").
#[tokio::test]
async fn an_install_at_version_16_puts_the_queues_reason_on_its_items_standing_in_it() {
  let directory = tempfile::tempdir().expect("a directory");
  let path = directory.path().join("job.db");
  let url = format!("sqlite://{}?mode=rwc", path.display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!(
    r#"{SCHEMA} {THROUGH_V16}
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Standing in the queue', 'Its brief', 'open', 'todo', 1, 0, '{{}}', '[]', 1, 1);
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Already told', 'Its brief', 'open', 'todo', 2, 0, '{{"wait-reason":"job-stopped"}}', '[]', 1, 1);
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Set aside', 'Its brief', 'held', 'todo', 3, 0, '{{}}', '[]', 1, 1);
     PRAGMA user_version = 16;"#
  ))
  .execute(&pool)
  .await
  .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, CURRENT, "the steps are taken");
  let reasons: Vec<(String, String)> = sqlx::query_as(
    r#"SELECT title, COALESCE(json_extract(labels, '$."wait-reason"'), '') FROM items ORDER BY position"#,
  )
  .fetch_all(&pool)
  .await
  .expect("the reasons");

  assert_eq!(
    reasons,
    vec![
      ("Standing in the queue".to_owned(), "queued".to_owned()),
      ("Already told".to_owned(), "job-stopped".to_owned()),
      ("Set aside".to_owned(), String::new()),
    ],
    "an item standing in the queue without a reason takes the queue's own, one it carries stands, and an item set aside is touched nothing"
  );
}

/// An install at version 20 counted a higher priority first; the step for the new order negates each priority it
/// keeps, so one that stood at 5 reads -5 (docs/api.md, "Its place in a queue").
#[tokio::test]
async fn an_install_at_version_20_reads_its_priorities_the_other_way() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = format!("sqlite://{}?mode=rwc", directory.path().join("job.db").display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!(
    r#"{SCHEMA} {THROUGH_V20}
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('High', 'Its brief', 'open', 'todo', 1, 5, '{{}}', '[]', 1, 1);
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Plain', 'Its brief', 'open', 'todo', 2, 0, '{{}}', '[]', 1, 1);
     INSERT INTO items (title, brief, state, queue_name, position, priority, labels, approvals, created_at,
                        changed_at)
       VALUES ('Low', 'Its brief', 'open', 'todo', 3, -2, '{{}}', '[]', 1, 1);
     PRAGMA user_version = 20;"#
  ))
  .execute(&pool)
  .await
  .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, CURRENT, "the step is taken");
  let priorities: Vec<(String, i64)> =
    sqlx::query_as("SELECT title, priority FROM items ORDER BY position")
      .fetch_all(&pool)
      .await
      .expect("the priorities");
  assert_eq!(
    priorities,
    vec![("High".to_owned(), -5), ("Plain".to_owned(), 0), ("Low".to_owned(), 2)],
    "each priority is negated and zero stays"
  );
}

#[tokio::test]
async fn an_install_at_version_23_takes_the_goals_table() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = format!("sqlite://{}?mode=rwc", directory.path().join("job.db").display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  sqlx::raw_sql(&format!("{SCHEMA} {THROUGH_V23} PRAGMA user_version = 23;"))
    .execute(&pool)
    .await
    .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, CURRENT, "the step is taken");
  let goals: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goals")
    .fetch_one(&pool)
    .await
    .expect("counted");
  assert_eq!(goals, 0);
}

#[tokio::test]
async fn an_install_at_version_24_takes_the_index_of_merges() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = format!("sqlite://{}?mode=rwc", directory.path().join("job.db").display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  let goals = include_str!("../src/store/migrate_v23.sql");
  sqlx::raw_sql(&format!("{SCHEMA} {THROUGH_V23} {goals} PRAGMA user_version = 24;"))
    .execute(&pool)
    .await
    .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  let (version, objects) = shape(&pool).await;
  assert_eq!(version, CURRENT, "the step is taken");
  assert!(objects.iter().any(|(name, _)| name == "items_by_merged_into"));
}

#[tokio::test]
async fn an_install_at_version_25_takes_the_tags_table() {
  let directory = tempfile::tempdir().expect("a directory");
  let url = format!("sqlite://{}?mode=rwc", directory.path().join("job.db").display());
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");
  let since = concat!(
    include_str!("../src/store/migrate_v23.sql"),
    include_str!("../src/store/migrate_v24.sql")
  );
  sqlx::raw_sql(&format!("{SCHEMA} {THROUGH_V23} {since} PRAGMA user_version = 25;"))
    .execute(&pool)
    .await
    .expect("the install");
  pool.close().await;

  Store::open(&url, Clock::manual(0)).await.expect("the store opens").close().await;
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  let (version, objects) = shape(&pool).await;
  assert_eq!(version, CURRENT, "the step is taken");
  assert!(objects.iter().any(|(name, _)| name == "tags"));
}
