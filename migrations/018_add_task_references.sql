-- Task References (TUL-003): every Task gets a short, readable reference such
-- as `WEB-42`, made of its Project's prefix and a number.
--
-- * projects.prefix: 2-5 uppercase letters/digits, starting with a letter,
--   unique, changeable only while the Project has no Tasks (enforced by the
--   API). `TUL` is reserved (it prefixes Tickets).
-- * tasks.reference_prefix / reference_number: copied from the Project when
--   the Task is created and never changed, so a change of Project or a Move
--   keeps the Reference. tasks.reference is the prefixed form, for lookups.
-- * task_reference_counters: the last number given out per prefix. Rows are
--   never deleted, so a number is never reused, even for a Deleted Task or
--   after its Project is deleted and the prefix taken again.
-- * Every Task needs a Project. Only a Deleted Task may lose it (when its
--   Project is deleted, ON DELETE SET NULL); the API refuses to delete a
--   Project that still has Tasks.

-- 1. Prefixes for existing Projects, derived from the name: up to its first
--    4 letters, uppercased, with a digit suffix on collision.
ALTER TABLE projects ADD COLUMN prefix VARCHAR(5);

DO $$
DECLARE
    p RECORD;
    base TEXT;
    candidate TEXT;
    n INTEGER;
BEGIN
    FOR p IN SELECT id, name FROM projects ORDER BY created_at, id LOOP
        base := left(regexp_replace(upper(p.name), '[^A-Z]', '', 'g'), 4);
        IF length(base) < 2 THEN
            base := 'PRJ';
        END IF;
        candidate := base;
        n := 2;
        WHILE candidate IN ('TUL', 'INBOX')
              OR EXISTS (SELECT 1 FROM projects WHERE prefix = candidate) LOOP
            candidate := left(base, 5 - length(n::text)) || n::text;
            n := n + 1;
        END LOOP;
        UPDATE projects SET prefix = candidate WHERE id = p.id;
    END LOOP;
END $$;

-- 2. Tasks without a Project move into a new "Inbox" Project.
INSERT INTO projects (name, description, prefix)
SELECT 'Inbox', 'Tasks that had no Project when Task References were introduced.', 'INBOX'
WHERE EXISTS (SELECT 1 FROM tasks WHERE project_id IS NULL);

UPDATE tasks SET project_id = (SELECT id FROM projects WHERE prefix = 'INBOX')
WHERE project_id IS NULL;

ALTER TABLE projects
    ALTER COLUMN prefix SET NOT NULL,
    ADD CONSTRAINT projects_prefix_unique UNIQUE (prefix),
    ADD CONSTRAINT projects_prefix_format CHECK (prefix ~ '^[A-Z][A-Z0-9]{1,4}$'),
    ADD CONSTRAINT projects_prefix_not_reserved CHECK (prefix <> 'TUL');

-- 3. Number existing Tasks per prefix in created_at order. Deleted Tasks are
--    numbered too, so their numbers are taken.
ALTER TABLE tasks
    ADD COLUMN reference_prefix VARCHAR(5),
    ADD COLUMN reference_number INTEGER;

UPDATE tasks t SET
    reference_prefix = numbered.prefix,
    reference_number = numbered.n
FROM (
    SELECT t.id, p.prefix,
           row_number() OVER (PARTITION BY p.prefix ORDER BY t.created_at, t.id) AS n
    FROM tasks t JOIN projects p ON p.id = t.project_id
) numbered
WHERE t.id = numbered.id;

ALTER TABLE tasks
    ALTER COLUMN reference_prefix SET NOT NULL,
    ALTER COLUMN reference_number SET NOT NULL,
    ADD COLUMN reference TEXT
        GENERATED ALWAYS AS (reference_prefix || '-' || reference_number::text) STORED,
    ADD CONSTRAINT tasks_reference_unique UNIQUE (reference),
    ADD CONSTRAINT tasks_project_required CHECK (project_id IS NOT NULL OR deleted_at IS NOT NULL);

-- 4. Counters continue from the highest number given out so far.
CREATE TABLE task_reference_counters (
    prefix VARCHAR(5) PRIMARY KEY,
    last_number INTEGER NOT NULL
);

INSERT INTO task_reference_counters (prefix, last_number)
SELECT reference_prefix, max(reference_number) FROM tasks GROUP BY reference_prefix;
