use sqlx::{FromRow, PgPool, Row};
use uuid::Uuid;

use cache::RedisCache;
use models::task::{CreateTask, Task, UpdateTask};

use crate::cache_keys::{self as keys, TaskPlacement, task_keys};
use crate::row_columns::{TASK_COLUMNS, qualified};
use crate::task_positions as positions;

pub struct TaskRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl TaskRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_all(&self) -> Result<Vec<Task>, sqlx::Error> {
        if let Some(cache) = &self.cache
            && let Some(tasks) = cache.get::<Vec<Task>>(keys::TASKS_ALL).await
        {
            return Ok(tasks);
        }

        let tasks = sqlx::query_as::<_, Task>(&format!(
            "SELECT {TASK_COLUMNS} FROM tasks WHERE deleted_at IS NULL ORDER BY created_at DESC"
        ))
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(keys::TASKS_ALL, &tasks).await;
        }

        Ok(tasks)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Task>, sqlx::Error> {
        let key = keys::task(id);

        if let Some(cache) = &self.cache
            && let Some(task) = cache.get::<Task>(&key).await
        {
            return Ok(Some(task));
        }

        let task = sqlx::query_as::<_, Task>(&format!(
            "SELECT {TASK_COLUMNS} FROM tasks WHERE id = $1 AND deleted_at IS NULL"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        if let (Some(cache), Some(task)) = (&self.cache, &task) {
            cache.set(&key, task).await;
        }

        Ok(task)
    }

    /// Looks a Task up by its Task Reference (`WEB-42`). Not cached: the
    /// result would be one more copy of the Task to invalidate on every write.
    pub async fn find_by_reference(&self, reference: &str) -> Result<Option<Task>, sqlx::Error> {
        sqlx::query_as::<_, Task>(&format!(
            "SELECT {TASK_COLUMNS} FROM tasks WHERE reference = $1 AND deleted_at IS NULL"
        ))
        .bind(reference)
        .fetch_optional(&self.pool)
        .await
    }

    /// Creates a Task with the next Task Reference of its Project's prefix.
    /// Returns `None` if the Project doesn't exist.
    ///
    /// One statement: the counter upsert row-locks the prefix's counter, so
    /// concurrent creates get distinct numbers, and `FOR KEY SHARE` keeps the
    /// Project from being deleted meanwhile. A rolled-back insert leaves a gap.
    ///
    /// A Task created in a Column goes to the bottom of it.
    pub async fn create(
        &self,
        author: Uuid,
        input: CreateTask,
    ) -> Result<Option<Task>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let position = match input.column_id {
            Some(column_id) => {
                positions::lock_columns(&mut tx, &[Some(column_id)]).await?;
                Some(positions::bottom(&mut tx, column_id).await?)
            }
            None => None,
        };

        let task = sqlx::query_as::<_, Task>(&format!(
            "WITH project AS (
                SELECT prefix FROM projects WHERE id = $3 FOR KEY SHARE
            ), counter AS (
                INSERT INTO task_reference_counters (prefix, last_number)
                SELECT prefix, 1 FROM project
                ON CONFLICT (prefix) DO UPDATE
                    SET last_number = task_reference_counters.last_number + 1
                RETURNING prefix, last_number
            )
            INSERT INTO tasks (title, description, project_id, author, assigned_to, column_id,
                               position, estimate, reference_prefix, reference_number)
            SELECT $1, $2, $3, $4, $5, $6, $7, $8, counter.prefix, counter.last_number FROM counter
            RETURNING {TASK_COLUMNS}"
        ))
        .bind(&input.title)
        .bind(input.description.unwrap_or_default())
        .bind(input.project_id)
        .bind(author)
        .bind(input.assigned_to)
        .bind(input.column_id)
        .bind(position)
        .bind(input.estimate)
        .fetch_optional(&mut *tx)
        .await?;

        tx.commit().await?;

        if let (Some(cache), Some(task)) = (&self.cache, &task) {
            cache.delete(&TaskPlacement::from(task).keys()).await;
        }

        Ok(task)
    }

    /// Updates a Task. A Task given a different Column goes to the bottom of
    /// it, and the Tasks left behind close the gap.
    pub async fn update(&self, id: Uuid, input: UpdateTask) -> Result<Option<Task>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // The new Position, if the Task changes Column.
        let mut position = None;
        if let Some(column_id) = input.column_id {
            let Some(locked) = positions::lock_task(&mut tx, id, Some(column_id)).await? else {
                return Ok(None);
            };
            if locked.placement.column_id != Some(column_id) {
                if let (Some(old), Some(from)) = (locked.placement.column_id, locked.position) {
                    positions::close_gap(&mut tx, old, from).await?;
                }
                position = Some(positions::bottom(&mut tx, column_id).await?);
            }
        }

        // `old` locks the row and captures its placement before the update, so
        // the cache keys of both the old and the new placement can be deleted.
        let row = sqlx::query(&format!(
            "WITH old AS (
                SELECT id, column_id, assigned_to FROM tasks
                WHERE id = $1 AND deleted_at IS NULL
                FOR UPDATE
            )
            UPDATE tasks t SET
                title = COALESCE($2, t.title),
                description = COALESCE($3, t.description),
                project_id = CASE WHEN $4 THEN $5 ELSE t.project_id END,
                assigned_to = CASE WHEN $6 THEN $7 ELSE t.assigned_to END,
                column_id = CASE WHEN $8 THEN $9 ELSE t.column_id END,
                position = CASE WHEN $10 THEN $11 ELSE t.position END,
                estimate = CASE WHEN $12 THEN $13 ELSE t.estimate END,
                updated_at = NOW()
            FROM old
            WHERE t.id = old.id AND t.deleted_at IS NULL
            RETURNING {},
                old.column_id AS old_column_id,
                old.assigned_to AS old_assigned_to",
            qualified("t", TASK_COLUMNS)
        ))
        .bind(id)
        .bind(&input.title)
        .bind(&input.description)
        .bind(input.project_id.is_some())
        .bind(input.project_id)
        .bind(input.assigned_to.is_change())
        .bind(input.assigned_to.new_value())
        .bind(input.column_id.is_some())
        .bind(input.column_id)
        .bind(position.is_some())
        .bind(position)
        .bind(input.estimate.is_change())
        .bind(input.estimate.new_value())
        .fetch_optional(&mut *tx)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        tx.commit().await?;
        let task = Task::from_row(&row)?;
        let old = TaskPlacement {
            id,
            column_id: row.try_get("old_column_id")?,
            assigned_to: row.try_get("old_assigned_to")?,
        };

        if let Some(cache) = &self.cache {
            cache
                .delete(&task_keys(&[old, TaskPlacement::from(&task)]))
                .await;
        }

        Ok(Some(task))
    }

    /// Marks the task as deleted; the row and its history are kept (see
    /// docs/adr/0001-deleted-tasks-are-kept.md). Returns the deleted task, or
    /// `None` if it doesn't exist or is already deleted.
    ///
    /// The Tasks below it in its Column close the gap; a Deleted Task has no
    /// Position.
    pub async fn delete(&self, id: Uuid) -> Result<Option<Task>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let Some(locked) = positions::lock_task(&mut tx, id, None).await? else {
            return Ok(None);
        };
        if let (Some(column_id), Some(position)) = (locked.placement.column_id, locked.position) {
            positions::close_gap(&mut tx, column_id, position).await?;
        }

        let task = sqlx::query_as::<_, Task>(&format!(
            "UPDATE tasks SET deleted_at = NOW(), updated_at = NOW(), position = NULL
             WHERE id = $1
             RETURNING {TASK_COLUMNS}"
        ))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            cache.delete(&TaskPlacement::from(&task).keys()).await;
        }

        Ok(Some(task))
    }
}
