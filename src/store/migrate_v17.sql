-- From version 17: every item standing in the queue carries its waiting reason (docs/api.md, "Its waiting
-- reason"). An item standing here without one is put on with the queue's own reason: it waits in the queue,
-- and no event of its own names a more particular one.

UPDATE items
SET labels = json_set(labels, '$."wait-reason"', 'queued')
WHERE state = 'open' AND json_valid(labels)
  AND (json_extract(labels, '$."wait-reason"') IS NULL OR trim(json_extract(labels, '$."wait-reason"')) = '');
