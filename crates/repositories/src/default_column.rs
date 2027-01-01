//! A Board's Default Column (TUL-048,
//! `migrations/022_add_default_column_to_boards.sql`).
//!
//! A Board with Columns always has one. The previous release doesn't know
//! about it, though, and can leave `boards.default_column_id` empty on a Board
//! with Columns, during a deploy or after a rollback (ADR 0008). So:
//!
//! - **Reads** take an empty default to mean the leftmost Column
//!   (`BOARD_COLUMNS` in `row_columns.rs`).
//! - **Column writes** store that Column with [`store_if_empty`] before they
//!   change what "leftmost" means, so an empty default can't silently move.
//!
//! Every write that adds, changes or deletes a Column, or changes the default,
//! locks the Board's row first, then the Column rows, then the Task rows (see
//! `task_positions.rs`). Two requests at once then can't leave the wrong
//! default, and can't each hold a lock the other waits for.

use sqlx::PgConnection;
use uuid::Uuid;

/// Locks a Board. Returns whether it exists.
pub(crate) async fn lock_board(
    conn: &mut PgConnection,
    board_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let board: Option<Uuid> = sqlx::query_scalar("SELECT id FROM boards WHERE id = $1 FOR UPDATE")
        .bind(board_id)
        .fetch_optional(conn)
        .await?;
    Ok(board.is_some())
}

/// Locks the Board a Column is on and returns its id, or `None` if the Column
/// doesn't exist. The Column may be deleted while this waits for the lock, so
/// the caller still has to check for it.
pub(crate) async fn lock_board_of(
    conn: &mut PgConnection,
    column_id: Uuid,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT b.id FROM boards b JOIN columns c ON c.board_id = b.id
         WHERE c.id = $1
         FOR UPDATE OF b",
    )
    .bind(column_id)
    .fetch_optional(conn)
    .await
}

/// Makes the leftmost Column the default if the Board has none stored. Does
/// nothing on a Board without Columns. The caller must hold the Board lock.
pub(crate) async fn store_if_empty(
    conn: &mut PgConnection,
    board_id: Uuid,
) -> Result<(), sqlx::Error> {
    // The same order as in `BOARD_COLUMNS`.
    sqlx::query(
        "UPDATE boards SET default_column_id = (
             SELECT id FROM columns WHERE board_id = $1
             ORDER BY position, created_at, id LIMIT 1
         )
         WHERE id = $1 AND default_column_id IS NULL",
    )
    .bind(board_id)
    .execute(conn)
    .await?;
    Ok(())
}
