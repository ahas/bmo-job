-- From version 14: an item holds its own words as three fields — the conversation it was asked in, its background
-- and its goal — and the background and goal a rewrite takes out of it stand in the `rewrites` table, which is
-- read nowhere a job is launched from (docs/api.md, Items, 「Its three texts」). An item standing here keeps its
-- `brief` as its one text: it takes no goal, and a reader that finds no goal reads the brief.

ALTER TABLE items ADD COLUMN background TEXT;
ALTER TABLE items ADD COLUMN goal TEXT;
ALTER TABLE items ADD COLUMN conversation TEXT NOT NULL DEFAULT '[]';

CREATE TABLE rewrites (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id INTEGER NOT NULL,
  background TEXT NOT NULL,
  goal TEXT NOT NULL,
  actor_name TEXT NOT NULL,
  at INTEGER NOT NULL
);
CREATE INDEX rewrites_by_item ON rewrites (item_id, id);
