-- Default Column (TUL-048): the Column of a Board that is picked at first when
-- a Task is created on that Board or put on it from another.
--
-- * The foreign key includes the Board's own id, so a Board can't have another
--   Board's Column as its default. It needs the UNIQUE constraint on columns,
--   which every row already satisfies because `id` is the primary key.
-- * ON DELETE SET NULL names the column to clear; without that, Postgres would
--   also try to clear the Board's `id`.
-- * NULL on a Board that has Columns means "the leftmost one". This release
--   doesn't leave it that way, but the previous one can, during the deploy or
--   after a rollback (ADR 0008): by adding a Board's first Column, or deleting
--   its default. See crates/repositories/src/default_column.rs.

ALTER TABLE columns
    ADD CONSTRAINT columns_id_board_id_unique UNIQUE (id, board_id);

ALTER TABLE boards
    ADD COLUMN default_column_id UUID,
    ADD CONSTRAINT boards_default_column_fkey
        FOREIGN KEY (default_column_id, id) REFERENCES columns (id, board_id)
        ON DELETE SET NULL (default_column_id);

-- Existing Boards start with their leftmost Column.
UPDATE boards b SET default_column_id = leftmost.id
FROM (
    SELECT DISTINCT ON (board_id) board_id, id
    FROM columns
    ORDER BY board_id, position, created_at, id
) leftmost
WHERE leftmost.board_id = b.id;
