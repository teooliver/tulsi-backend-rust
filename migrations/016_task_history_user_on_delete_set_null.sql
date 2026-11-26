-- Deleting a user used to fail (500) when they had task history, because
-- task_history.user_id referenced users with no ON DELETE rule. Keep the
-- history and clear the user instead, like tasks.author and tasks.assigned_to.
ALTER TABLE task_history ALTER COLUMN user_id DROP NOT NULL;

ALTER TABLE task_history DROP CONSTRAINT IF EXISTS task_history_user_id_fkey;

ALTER TABLE task_history
    ADD CONSTRAINT task_history_user_id_fkey
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL;
