-- From version 20: a lower priority comes first, and a priority may be negative (docs/api.md, "Its place in a
-- queue"). A priority kept by an earlier version counted the other way, so each is negated, and the queue's index
-- follows.

UPDATE items SET priority = -priority;
DROP INDEX items_by_queue;
CREATE INDEX items_by_queue ON items (queue_name, state, priority, position, id);
