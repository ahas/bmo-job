-- From version 16: the account whose person an item's work is for, of whom the account service holds it as
-- owned (docs/api.md, "Access"). An item standing here is the platform's own and names none.

ALTER TABLE items ADD COLUMN account INTEGER;
