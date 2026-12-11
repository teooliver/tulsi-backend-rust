-- Task Positions (TUL-002): every Task in a Column has a Position, its place
-- in the top-to-bottom order of that Column, which Users control.
--
-- * tasks.position: 0, 1, 2… with no gaps within a Column. NULL for a Task
--   that isn't in a Column and for a Deleted Task. A Task whose Column is
--   deleted through its Board (ON DELETE SET NULL on column_id) may keep a
--   stale value; it means nothing without a Column and is replaced when the
--   Task enters a Column again.
-- * The UNIQUE constraint is DEFERRABLE INITIALLY DEFERRED: a reorder shifts
--   several Tasks by one in a single UPDATE, which briefly puts two Tasks in
--   the same Position. Postgres checks the constraint at COMMIT instead of
--   after every row. NULLs never collide, so Tasks without a Position are fine.
-- * Writers lock the Column row (SELECT … FOR UPDATE) before changing the
--   Positions in it, so concurrent reorders queue up instead of colliding.

ALTER TABLE tasks ADD COLUMN position INTEGER;

-- Existing Tasks keep today's order: oldest first.
UPDATE tasks t SET position = numbered.n
FROM (
    SELECT id,
           row_number() OVER (PARTITION BY column_id ORDER BY created_at, id) - 1 AS n
    FROM tasks
    WHERE column_id IS NOT NULL AND deleted_at IS NULL
) numbered
WHERE t.id = numbered.id;

ALTER TABLE tasks
    ADD CONSTRAINT tasks_position_unique UNIQUE (column_id, position)
        DEFERRABLE INITIALLY DEFERRED,
    ADD CONSTRAINT tasks_position_not_negative CHECK (position >= 0),
    ADD CONSTRAINT tasks_position_in_column
        CHECK (column_id IS NULL OR deleted_at IS NOT NULL OR position IS NOT NULL);
