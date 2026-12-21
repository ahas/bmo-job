-- From version 22: the room each scope belongs to, which its items are answered with (docs/api.md, "Scopes").

CREATE TABLE scope_rooms (
  scope TEXT PRIMARY KEY,
  room_id INTEGER NOT NULL
);
