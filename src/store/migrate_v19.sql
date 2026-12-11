-- From version 19: an item that holds no account is the platform's own, and its owner relation, the platform's,
-- is still to be written to the account service (docs/api.md, "Access"). Every item standing without an account
-- waits in `owners_unwritten` for it.

INSERT OR IGNORE INTO owners_unwritten (item_id) SELECT id FROM items WHERE account IS NULL;
