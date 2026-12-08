//! The schema's starting point and its steps (docs/schema.md): a database with no tables takes the 1.0.0 baseline
//! whole and every step after it, an install at the baseline takes the steps it lacks and keeps its rows, and one
//! of an older version is refused.

use bmo_job::{Clock, Store};

const SCHEMA: &str = include_str!("../src/store/schema.sql");

/// The steps from the baseline, version 9, to the current version, 17.
const STEPS: &str = concat!(
  include_str!("../src/store/migrate_v9.sql"),
  include_str!("../src/store/migrate_v10.sql"),
  include_str!("../src/store/migrate_v11.sql"),
  include_str!("../src/store/migrate_v12.sql"),
  include_str!("../src/store/migrate_v13.sql"),
  include_str!("../src/store/migrate_v14.sql"),
  include_str!("../src/store/migrate_v15.sql"),
  include_str!("../src/store/migrate_v16.sql")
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
  drop(Store::open(&url, Clock::manual(0)).await.expect("the store opens"));
  let opened = sqlx::SqlitePool::connect(&url).await.expect("the store");

  let laid_directory = tempfile::tempdir().expect("a directory");
  let laid_url = format!("sqlite://{}?mode=rwc", laid_directory.path().join("job.db").display());
  let laid = sqlx::SqlitePool::connect(&laid_url).await.expect("the store");
  sqlx::raw_sql(&format!("{SCHEMA} {STEPS} PRAGMA user_version = 17;"))
    .execute(&laid)
    .await
    .expect("the schema");

  assert_eq!(shape(&opened).await, shape(&laid).await);
  assert_eq!(shape(&opened).await.0, 17);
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

  drop(Store::open(&url, Clock::manual(0)).await.expect("the store opens"));
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, 17, "the steps are taken");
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

  drop(Store::open(&url, Clock::manual(0)).await.expect("the store opens"));
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  let fresh_directory = tempfile::tempdir().expect("a directory");
  let fresh_url = format!("sqlite://{}?mode=rwc", fresh_directory.path().join("job.db").display());
  drop(Store::open(&fresh_url, Clock::manual(0)).await.expect("the store opens"));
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

  drop(Store::open(&url, Clock::manual(0)).await.expect("the store opens again"));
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

  drop(Store::open(&url, Clock::manual(0)).await.expect("the store opens"));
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

  drop(bmo_job::Store::open(&url, Clock::manual(0)).await.expect("the store opens"));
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

  drop(Store::open(&url, Clock::manual(0)).await.expect("the store opens"));
  let pool = sqlx::SqlitePool::connect(&url).await.expect("the store");

  assert_eq!(shape(&pool).await.0, 17, "the steps are taken");
  let stood: (String, Option<String>) =
    sqlx::query_as("SELECT text, addressee_account FROM questions WHERE asker_name = 'asker'")
      .fetch_one(&pool)
      .await
      .expect("the question");

  assert_eq!(stood, ("Which way?".to_owned(), None), "an old question names no account");
}
