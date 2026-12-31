use sqlx::PgPool;
use uuid::Uuid;

use cache::RedisCache;
use models::column::{Column, CreateColumn, UpdateColumn};
use models::task::Task;

use crate::cache_keys::{self as keys, TASK_PLACEMENT_COLUMNS, TaskPlacement, task_keys};
use crate::default_column;
use crate::row_columns::{COLUMN_COLUMNS, TASK_COLUMNS};
use crate::task_positions as positions;

pub struct ColumnRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl ColumnRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_by_board_id(&self, board_id: Uuid) -> Result<Vec<Column>, sqlx::Error> {
        let key = keys::board_columns(board_id);

        if let Some(cache) = &self.cache
            && let Some(columns) = cache.get::<Vec<Column>>(&key).await
        {
            return Ok(columns);
        }

        let columns = sqlx::query_as::<_, Column>(&format!(
            "SELECT {COLUMN_COLUMNS} FROM columns WHERE board_id = $1
             ORDER BY position, created_at, id"
        ))
        .bind(board_id)
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(&key, &columns).await;
        }

        Ok(columns)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Column>, sqlx::Error> {
        let key = keys::column(id);

        if let Some(cache) = &self.cache
            && let Some(column) = cache.get::<Column>(&key).await
        {
            return Ok(Some(column));
        }

        let column = sqlx::query_as::<_, Column>(&format!(
            "SELECT {COLUMN_COLUMNS} FROM columns WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        if let (Some(cache), Some(column)) = (&self.cache, &column) {
            cache.set(&key, column).await;
        }

        Ok(column)
    }

    pub async fn create(&self, board_id: Uuid, input: CreateColumn) -> Result<Column, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Before the insert, so that a new Column further left doesn't take
        // over from an empty default. If the Board doesn't exist, the insert
        // fails on its foreign key.
        default_column::lock_board(&mut tx, board_id).await?;
        default_column::store_if_empty(&mut tx, board_id).await?;

        let column = sqlx::query_as::<_, Column>(&format!(
            "INSERT INTO columns (name, position, board_id)
             VALUES ($1, COALESCE($2, 0), $3)
             RETURNING {COLUMN_COLUMNS}"
        ))
        .bind(&input.name)
        .bind(input.position)
        .bind(board_id)
        .fetch_one(&mut *tx)
        .await?;

        // The Board's first Column becomes its default.
        default_column::store_if_empty(&mut tx, board_id).await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            cache
                .delete(&[
                    keys::board_columns(board_id),
                    keys::board(board_id),
                    keys::BOARDS_ALL.to_string(),
                ])
                .await;
        }

        Ok(column)
    }

    pub async fn update(
        &self,
        id: Uuid,
        input: UpdateColumn,
    ) -> Result<Option<Column>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Before the update, so that a new Position doesn't move an empty
        // default to another Column. The Board's default stays the same, so
        // its cache keys can stay too.
        let Some(board_id) = default_column::lock_board_of(&mut tx, id).await? else {
            return Ok(None);
        };
        default_column::store_if_empty(&mut tx, board_id).await?;

        let column = sqlx::query_as::<_, Column>(&format!(
            "UPDATE columns SET
                name = COALESCE($2, name),
                position = COALESCE($3, position),
                updated_at = NOW()
            WHERE id = $1
            RETURNING {COLUMN_COLUMNS}"
        ))
        .bind(id)
        .bind(&input.name)
        .bind(input.position)
        .fetch_optional(&mut *tx)
        .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let key = keys::column(id);
            // Also invalidate board columns list if we have the column data
            let mut keys_to_delete = vec![key.clone()];
            if let Some(ref col) = column {
                keys_to_delete.push(keys::board_columns(col.board_id));
            }
            let key_refs: Vec<&str> = keys_to_delete.iter().map(|s| s.as_str()).collect();
            cache.delete(&key_refs).await;
        }

        Ok(column)
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let Some(board_id) = default_column::lock_board_of(&mut tx, id).await? else {
            return Ok(false);
        };

        // Lock the column so no task moves into it before the delete; its
        // tasks get `column_id = NULL` (ON DELETE SET NULL), so their cache
        // keys must go too.
        if positions::lock_columns(&mut tx, &[Some(id)])
            .await?
            .is_empty()
        {
            return Ok(false);
        }

        let tasks = sqlx::query_as::<_, TaskPlacement>(&format!(
            "SELECT {TASK_PLACEMENT_COLUMNS} FROM tasks WHERE column_id = $1 AND deleted_at IS NULL"
        ))
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;

        // Take the Tasks out explicitly so their Positions go too; the
        // foreign key's ON DELETE SET NULL would only clear `column_id`.
        sqlx::query("UPDATE tasks SET column_id = NULL, position = NULL WHERE column_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        // If it's the Default Column, the foreign key empties the default and
        // the leftmost remaining Column takes over.
        sqlx::query("DELETE FROM columns WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        default_column::store_if_empty(&mut tx, board_id).await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let mut stale_keys = task_keys(&tasks);
            stale_keys.push(keys::column(id));
            stale_keys.push(keys::column_tasks(id));
            stale_keys.push(keys::board_columns(board_id));
            stale_keys.push(keys::board(board_id));
            stale_keys.push(keys::BOARDS_ALL.to_string());
            cache.delete(&stale_keys).await;
        }

        Ok(true)
    }

    pub async fn find_tasks(&self, column_id: Uuid) -> Result<Vec<Task>, sqlx::Error> {
        let key = keys::column_tasks(column_id);

        if let Some(cache) = &self.cache
            && let Some(tasks) = cache.get::<Vec<Task>>(&key).await
        {
            return Ok(tasks);
        }

        let tasks = sqlx::query_as::<_, Task>(&format!(
            "SELECT {TASK_COLUMNS} FROM tasks
             WHERE column_id = $1 AND deleted_at IS NULL
             ORDER BY position ASC"
        ))
        .bind(column_id)
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(&key, &tasks).await;
        }

        Ok(tasks)
    }

    /// Puts a Task into `column_id`, just above `before_task_id`, or at the
    /// bottom when that's `None`.
    ///
    /// If `column_id` is the Task's own Column this only changes its
    /// Position: it isn't a Move, so `updated_at` stays as it is. Otherwise
    /// it's a Move, and the Tasks left behind close the gap.
    pub async fn move_task(
        &self,
        task_id: Uuid,
        column_id: Uuid,
        before_task_id: Option<Uuid>,
    ) -> Result<MoveTaskOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let Some(locked) = positions::lock_task(&mut tx, task_id, Some(column_id)).await? else {
            return Ok(MoveTaskOutcome::TaskNotFound);
        };
        if !locked.target_exists {
            return Ok(MoveTaskOutcome::ColumnNotFound);
        }
        let old_column_id = locked.placement.column_id;

        // The Position of `before_task_id` in the target Column, if given.
        let before = match before_task_id {
            Some(before_id) => match positions::position_in(&mut tx, column_id, before_id).await? {
                Some(position) => Some(position),
                None => return Ok(MoveTaskOutcome::BeforeTaskNotInColumn),
            },
            None => None,
        };

        let task = match (old_column_id, locked.position) {
            (Some(old), Some(from)) if old == column_id => {
                // Positions are counted with the Task still in place, so a
                // Task further down moves up into the spot this one leaves.
                let to = match before {
                    Some(b) if b < from => b,
                    Some(b) => b - 1,
                    None => positions::bottom(&mut tx, column_id).await? - 1,
                };
                positions::reorder(&mut tx, column_id, task_id, from, to).await?;
                sqlx::query_as::<_, Task>(&format!(
                    "SELECT {TASK_COLUMNS} FROM tasks WHERE id = $1"
                ))
                .bind(task_id)
                .fetch_one(&mut *tx)
                .await?
            }
            (old, from) => {
                let to = match before {
                    Some(b) => b,
                    None => positions::bottom(&mut tx, column_id).await?,
                };
                if let (Some(old), Some(from)) = (old, from) {
                    positions::close_gap(&mut tx, old, from).await?;
                }
                positions::open_gap(&mut tx, column_id, to).await?;
                sqlx::query_as::<_, Task>(&format!(
                    "UPDATE tasks SET column_id = $2, position = $3, updated_at = NOW()
                     WHERE id = $1
                     RETURNING {TASK_COLUMNS}"
                ))
                .bind(task_id)
                .bind(column_id)
                .bind(to)
                .fetch_one(&mut *tx)
                .await?
            }
        };

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            // A Position isn't part of a Task's JSON, so only the Column lists
            // change for the Tasks that shifted.
            let new = TaskPlacement::from(&task);
            let old = TaskPlacement {
                column_id: old_column_id,
                ..new
            };
            cache.delete(&task_keys(&[old, new])).await;
        }

        Ok(MoveTaskOutcome::Moved {
            old_column_id,
            task,
        })
    }
}

/// The outcome of [`ColumnRepository::move_task`].
// Returned once per request and never stored in bulk, so the size difference
// between `Moved` and the empty variants doesn't matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum MoveTaskOutcome {
    Moved {
        old_column_id: Option<Uuid>,
        task: Task,
    },
    TaskNotFound,
    ColumnNotFound,
    /// `before_task_id` isn't a Task in the target Column (any more): the
    /// caller's view of the Column is out of date.
    BeforeTaskNotInColumn,
}
