-- From version 16: the account whose person an item's work is for, of whom the account service holds it as
-- owned (docs/api.md, "Access"). An item standing here is the platform's own and names none.
--
-- An item kept before the column takes the account its record already names, judged in this order: its own
-- `account` label; else the nearest item up its `raised_by` line that carries one; else, up the same line from
-- the item itself, the account its scope or its requester stands for, where every labelled item of that scope,
-- or of that requester's name, names one and the same account; a requester named by a room's id, as its name or
-- its `requester_id` label, stands for the account that room's scope does. An item with no such trace keeps none: it is
-- nobody's, never the administrator's. Every item that takes an account waits in `owners_unwritten` until the
-- service has written its owner relation to the account service.

ALTER TABLE items ADD COLUMN account INTEGER;

UPDATE items
   SET account = CAST(json_extract(labels, '$.account') AS INTEGER)
 WHERE json_type(labels, '$.account') = 'text'
   AND json_extract(labels, '$.account') GLOB '[1-9]*'
   AND NOT json_extract(labels, '$.account') GLOB '*[^0-9]*'
   AND length(json_extract(labels, '$.account')) <= 15;

-- Each scope, and each requester's name, that the labelled items tie to exactly one account.
CREATE TEMP TABLE scope_accounts AS
SELECT scope, MIN(account) AS account
  FROM items
 WHERE account IS NOT NULL AND scope IS NOT NULL
 GROUP BY scope
HAVING COUNT(DISTINCT account) = 1;

CREATE TEMP TABLE requester_accounts AS
SELECT requester_name, MIN(account) AS account
  FROM items
 WHERE account IS NOT NULL AND requester_name IS NOT NULL
 GROUP BY requester_name
HAVING COUNT(DISTINCT account) = 1;

-- Every item with the items up its raised_by line, the item itself at depth 0. A line is followed no further
-- than 64 steps, so a loop in it ends.
CREATE TEMP TABLE lines AS
WITH RECURSIVE line(item, at, depth) AS (
  SELECT id, id, 0 FROM items
  UNION ALL
  SELECT line.item, items.raised_by, line.depth + 1
    FROM line JOIN items ON items.id = line.at
   WHERE items.raised_by IS NOT NULL AND line.depth < 64
)
SELECT line.item,
       line.depth,
       items.account AS labelled,
       COALESCE(scope_accounts.account, requester_accounts.account, requester_rooms.account,
                requester_ids.account) AS claimed
  FROM line
  JOIN items ON items.id = line.at
  LEFT JOIN scope_accounts ON scope_accounts.scope = items.scope
  LEFT JOIN requester_accounts ON requester_accounts.requester_name = items.requester_name
  LEFT JOIN scope_accounts AS requester_rooms ON requester_rooms.scope = items.requester_name
  LEFT JOIN scope_accounts AS requester_ids ON requester_ids.scope = json_extract(items.labels, '$.requester_id');

UPDATE items
   SET account = COALESCE(
         (SELECT labelled FROM lines WHERE lines.item = items.id AND labelled IS NOT NULL
           ORDER BY depth LIMIT 1),
         (SELECT claimed FROM lines WHERE lines.item = items.id AND claimed IS NOT NULL
           ORDER BY depth LIMIT 1))
 WHERE account IS NULL;

DROP TABLE lines;
DROP TABLE requester_accounts;
DROP TABLE scope_accounts;

CREATE TABLE owners_unwritten (
  item_id INTEGER PRIMARY KEY
);

INSERT INTO owners_unwritten (item_id) SELECT id FROM items WHERE account IS NOT NULL;
