-- From version 19: an item's fourth text, what was found of the work before it was raised, which the work starts
-- from (docs/api.md, "Its texts"), and the words a rewrite takes out of it, kept with the background and goal.

ALTER TABLE items ADD COLUMN found TEXT;
ALTER TABLE rewrites ADD COLUMN found TEXT NOT NULL DEFAULT '';
