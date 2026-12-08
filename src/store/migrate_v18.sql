-- From version 18: what a hold waits for, the items a held item waits on and the moment of each (docs/api.md,
-- "What a hold waits for"). An item standing held then waits on no item: its reason is all its hold says.

ALTER TABLE items ADD COLUMN hold_waits TEXT NOT NULL DEFAULT '[]';
