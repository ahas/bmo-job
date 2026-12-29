-- From version 23: goals, what items are grouped under (docs/api.md, "Goals"). A goal stands in one list, a
-- scope's or an account's, and its key is text the service makes or a whole write brings.

CREATE TABLE goals (
  id TEXT PRIMARY KEY,
  scope TEXT,
  account INTEGER,
  title TEXT NOT NULL,
  why TEXT NOT NULL,
  due_at INTEGER,
  state TEXT NOT NULL,
  position REAL NOT NULL,
  repositories TEXT NOT NULL,
  set_by TEXT NOT NULL,
  set_at INTEGER NOT NULL,
  changed_at INTEGER NOT NULL,
  CHECK ((scope IS NULL) <> (account IS NULL))
);

CREATE INDEX goals_by_scope ON goals (scope);
CREATE INDEX goals_by_account ON goals (account);
