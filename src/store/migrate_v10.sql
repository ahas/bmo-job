-- From version 10: the last key a queue gave a hold, so no key is given twice; 0 on every queue standing.
ALTER TABLE queues ADD COLUMN last_hold_id INTEGER NOT NULL DEFAULT 0;
