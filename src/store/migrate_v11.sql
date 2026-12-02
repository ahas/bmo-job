-- From version 11: a question the supervisor alone answers, which the service never puts before a person and
-- which returns to the same supervisor each time its time runs out (docs/api.md, 「The addressee」).
ALTER TABLE questions ADD COLUMN supervisor_only INTEGER NOT NULL DEFAULT 0;
