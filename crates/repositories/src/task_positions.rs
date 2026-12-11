//! Task Positions: a Task's place in the top-to-bottom order of its Column
//! (TUL-002, `migrations/019_add_task_positions.sql`).
//!
//! The Positions in a Column are 0, 1, 2… with no gaps. Every write that adds
//! a Task to a Column, takes one out or reorders one goes through this module,
//! inside a transaction, and follows the same locking rule:
//!
//! 1. lock the Column rows whose order changes, in id order, then
//! 2. lock the Task rows.
//!
//! Locking the Column serializes writers of the same Column, so two of them
//! can't both pick the same Position. Taking the locks in the same order
//! everywhere means two writers can't each hold a lock the other is waiting
//! for (a deadlock).
//!
//! The deferred `UNIQUE (column_id, position)` is the safety net: if a bug
//! ever gave two Tasks the same Position, the transaction would fail at
//! COMMIT instead of saving it.

use sqlx::{FromRow, PgConnection, Row};
use uuid::Uuid;

use crate::cache_keys::{TASK_PLACEMENT_COLUMNS, TaskPlacement};

/// A live Task, row-locked, with its Column (and the target Column, if any)
/// locked as well.
pub(crate) struct LockedTask {
    pub placement: TaskPlacement,
    /// `Some` whenever `placement.column_id` is (`tasks_position_in_column`).
    pub position: Option<i32>,
    /// Whether the `target` Column passed to [`lock_task`] exists.
    pub target_exists: bool,
}

/// Locks the given Columns in id order and returns the ids that exist.
pub(crate) async fn lock_columns(
    conn: &mut PgConnection,
    ids: &[Option<Uuid>],
) -> Result<Vec<Uuid>, sqlx::Error> {
    let mut ids: Vec<Uuid> = ids.iter().flatten().copied().collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(ids);
    }

    // Postgres locks the rows after sorting them, so they're locked in id order.
    sqlx::query_scalar("SELECT id FROM columns WHERE id = ANY($1) ORDER BY id FOR UPDATE")
        .bind(&ids)
        .fetch_all(conn)
        .await
}

/// Locks a live Task's current Column, the `target` Column (if any), then the
/// Task. Returns `None` if the Task doesn't exist or is deleted.
///
/// The Task's Column has to be read before it's locked, so another writer may
/// move the Task in between. The loop then re-reads it and locks its new
/// Column too; extra locks are released at the end of the transaction anyway.
pub(crate) async fn lock_task(
    conn: &mut PgConnection,
    task_id: Uuid,
    target: Option<Uuid>,
) -> Result<Option<LockedTask>, sqlx::Error> {
    let mut column_id: Option<Uuid> = match sqlx::query_scalar(
        "SELECT column_id FROM tasks WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(task_id)
    .fetch_optional(&mut *conn)
    .await?
    {
        Some(column_id) => column_id,
        None => return Ok(None),
    };

    loop {
        let locked = lock_columns(conn, &[column_id, target]).await?;

        let Some(row) = sqlx::query(&format!(
            "SELECT {TASK_PLACEMENT_COLUMNS}, position FROM tasks
             WHERE id = $1 AND deleted_at IS NULL
             FOR UPDATE"
        ))
        .bind(task_id)
        .fetch_optional(&mut *conn)
        .await?
        else {
            return Ok(None);
        };

        let placement = TaskPlacement::from_row(&row)?;
        if placement.column_id == column_id {
            return Ok(Some(LockedTask {
                placement,
                position: row.try_get("position")?,
                target_exists: target.is_some_and(|t| locked.contains(&t)),
            }));
        }
        column_id = placement.column_id;
    }
}

/// The Position just below the last Task of a Column: where a Task added at
/// the bottom goes. The caller must hold the Column lock.
pub(crate) async fn bottom(conn: &mut PgConnection, column_id: Uuid) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM tasks
         WHERE column_id = $1 AND deleted_at IS NULL",
    )
    .bind(column_id)
    .fetch_one(conn)
    .await
}

/// The Position of a live Task in `column_id`, or `None` if it isn't there.
pub(crate) async fn position_in(
    conn: &mut PgConnection,
    column_id: Uuid,
    task_id: Uuid,
) -> Result<Option<i32>, sqlx::Error> {
    let position: Option<Option<i32>> = sqlx::query_scalar(
        "SELECT position FROM tasks WHERE id = $1 AND column_id = $2 AND deleted_at IS NULL",
    )
    .bind(task_id)
    .bind(column_id)
    .fetch_optional(conn)
    .await?;
    Ok(position.flatten())
}

/// Moves every Task below `position` up by one, closing the gap left by a
/// Task leaving that Position.
pub(crate) async fn close_gap(
    conn: &mut PgConnection,
    column_id: Uuid,
    position: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET position = position - 1
         WHERE column_id = $1 AND position > $2 AND deleted_at IS NULL",
    )
    .bind(column_id)
    .bind(position)
    .execute(conn)
    .await?;
    Ok(())
}

/// Moves every Task at or below `position` down by one, making room for a Task
/// entering that Position.
pub(crate) async fn open_gap(
    conn: &mut PgConnection,
    column_id: Uuid,
    position: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET position = position + 1
         WHERE column_id = $1 AND position >= $2 AND deleted_at IS NULL",
    )
    .bind(column_id)
    .bind(position)
    .execute(conn)
    .await?;
    Ok(())
}

/// Moves a Task from Position `from` to `to` within its Column. Only the
/// Tasks between the two Positions shift, by one, in a single statement.
pub(crate) async fn reorder(
    conn: &mut PgConnection,
    column_id: Uuid,
    task_id: Uuid,
    from: i32,
    to: i32,
) -> Result<(), sqlx::Error> {
    if from == to {
        return Ok(());
    }
    sqlx::query(
        "UPDATE tasks SET position = CASE
                WHEN id = $2 THEN $4
                WHEN $4 < $3 THEN position + 1
                ELSE position - 1
            END
         WHERE column_id = $1 AND deleted_at IS NULL
           AND position BETWEEN LEAST($3, $4) AND GREATEST($3, $4)",
    )
    .bind(column_id)
    .bind(task_id)
    .bind(from)
    .bind(to)
    .execute(conn)
    .await?;
    Ok(())
}
