-- From version 25: a person keeps tags of their own (docs/api.md, "Tags").

CREATE TABLE tags (
  id TEXT PRIMARY KEY,
  account INTEGER NOT NULL,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  color TEXT NOT NULL,
  position REAL NOT NULL
);

CREATE INDEX tags_by_account ON tags (account, position);
