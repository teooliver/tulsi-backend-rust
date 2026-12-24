-- Estimates (TUL-024): a Task's optional size in story points, from a fixed
-- scale. NULL means no estimate, which is what every existing Task starts
-- with. The scale is mirrored in crates/models/src/estimate.rs.
ALTER TABLE tasks
    ADD COLUMN estimate SMALLINT,
    ADD CONSTRAINT tasks_estimate_on_scale CHECK (estimate IN (1, 2, 3, 5, 8, 13));

ALTER TYPE task_event_type ADD VALUE IF NOT EXISTS 'estimate_changed';
