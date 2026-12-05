-- From version 15: the account whose person answers a question, as its asker named it (docs/api.md,
-- 「The addressee」). A question standing here names none.

ALTER TABLE questions ADD COLUMN addressee_account TEXT;
