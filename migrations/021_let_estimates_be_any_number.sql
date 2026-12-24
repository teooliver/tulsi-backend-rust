-- Estimates are any number of story points, 0 or more, instead of a fixed
-- scale (TUL-024): teams size Tasks as 0.1, 0.5, 1.5 and so on. The upper
-- bound only keeps out Infinity and NaN, which Postgres sorts above every
-- number. Mirrored in crates/models/src/estimate.rs.
ALTER TABLE tasks DROP CONSTRAINT tasks_estimate_on_scale;

ALTER TABLE tasks ALTER COLUMN estimate TYPE DOUBLE PRECISION;

ALTER TABLE tasks ADD CONSTRAINT tasks_estimate_not_negative
    CHECK (estimate >= 0 AND estimate < 'Infinity');
