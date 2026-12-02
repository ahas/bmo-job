-- From version 13: what a step carries besides its words — the one repository its work changes, and whether the
-- supervisor examines the work as the step ends — stands on its task, and a work order says whether its plan is
-- finished with (docs/api.md, 「Work orders and tasks」). A step written as a plain line changes no repository of
-- its own and is examined as it ends, which is what its task is given here; the plan's steps are written whole
-- from now on, and its titles are what the work order answers.

ALTER TABLE work_orders ADD COLUMN open INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tasks ADD COLUMN repository TEXT;
ALTER TABLE tasks ADD COLUMN examined INTEGER NOT NULL DEFAULT 1;

UPDATE work_orders
   SET steps = COALESCE((
         SELECT json_group_array(
                  CASE
                    WHEN e.type = 'text' THEN
                      json('{"title":' || json_quote(e.value) || ',"repository":null,"examined":true}')
                    ELSE json(e.value)
                  END)
           FROM json_each(work_orders.steps) e
       ), '[]')
 WHERE EXISTS (SELECT 1 FROM json_each(work_orders.steps) e WHERE e.type = 'text');
