use sqlx::{FromRow, PgPool, Row};
use uuid::Uuid;

use cache::RedisCache;
use models::task::{CreateTask, Task, UpdateTask};

use crate::cache_keys::{self as keys, TaskPlacement, task_keys};

pub struct TaskRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl TaskRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_all(&self) -> Result<Vec<Task>, sqlx::Error> {
        if let Some(cache) = &self.cache {
            if let Some(tasks) = cache.get::<Vec<Task>>(keys::TASKS_ALL).await {
                return Ok(tasks);
            }
        }

        let tasks =
            sqlx::query_as::<_, Task>("SELECT * FROM tasks WHERE deleted_at IS NULL ORDER BY created_at DESC")
                .fetch_all(&self.pool)
                .await?;

        if let Some(cache) = &self.cache {
            cache.set(keys::TASKS_ALL, &tasks).await;
        }

        Ok(tasks)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Task>, sqlx::Error> {
        let key = keys::task(id);

        if let Some(cache) = &self.cache {
            if let Some(task) = cache.get::<Task>(&key).await {
                return Ok(Some(task));
            }
        }

        let task = sqlx::query_as::<_, Task>("SELECT * FROM tasks WHERE id = $1 AND deleted_at IS NULL")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        if let (Some(cache), Some(task)) = (&self.cache, &task) {
            cache.set(&key, task).await;
        }

        Ok(task)
    }

    pub async fn create(&self, author: Uuid, input: CreateTask) -> Result<Task, sqlx::Error> {
        let task = sqlx::query_as::<_, Task>(
            "INSERT INTO tasks (title, description, project_id, author, assigned_to, column_id) VALUES ($1, $2, $3, $4, $5, $6) RETURNING *",
        )
        .bind(&input.title)
        .bind(input.description.unwrap_or_default())
        .bind(input.project_id)
        .bind(author)
        .bind(input.assigned_to)
        .bind(input.column_id)
        .fetch_one(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.delete(&TaskPlacement::from(&task).keys()).await;
        }

        Ok(task)
    }

    pub async fn update(&self, id: Uuid, input: UpdateTask) -> Result<Option<Task>, sqlx::Error> {
        // `old` locks the row and captures its placement before the update, so
        // the cache keys of both the old and the new placement can be deleted.
        let row = sqlx::query(
            "WITH old AS (
                SELECT id, column_id, project_id, assigned_to FROM tasks
                WHERE id = $1 AND deleted_at IS NULL
                FOR UPDATE
            )
            UPDATE tasks t SET
                title = COALESCE($2, t.title),
                description = COALESCE($3, t.description),
                project_id = CASE WHEN $4 THEN $5 ELSE t.project_id END,
                assigned_to = CASE WHEN $6 THEN $7 ELSE t.assigned_to END,
                column_id = CASE WHEN $8 THEN $9 ELSE t.column_id END,
                updated_at = NOW()
            FROM old
            WHERE t.id = old.id AND t.deleted_at IS NULL
            RETURNING t.*,
                old.column_id AS old_column_id,
                old.project_id AS old_project_id,
                old.assigned_to AS old_assigned_to",
        )
        .bind(id)
        .bind(&input.title)
        .bind(&input.description)
        .bind(input.project_id.is_some())
        .bind(input.project_id)
        .bind(input.assigned_to.is_some())
        .bind(input.assigned_to)
        .bind(input.column_id.is_some())
        .bind(input.column_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let task = Task::from_row(&row)?;
        let old = TaskPlacement {
            id,
            column_id: row.try_get("old_column_id")?,
            project_id: row.try_get("old_project_id")?,
            assigned_to: row.try_get("old_assigned_to")?,
        };

        if let Some(cache) = &self.cache {
            cache.delete(&task_keys(&[old, TaskPlacement::from(&task)])).await;
        }

        Ok(Some(task))
    }

    /// Marks the task as deleted; the row and its history are kept (see
    /// docs/adr/0001-deleted-tasks-are-kept.md). Returns the deleted task, or
    /// `None` if it doesn't exist or is already deleted.
    pub async fn delete(&self, id: Uuid) -> Result<Option<Task>, sqlx::Error> {
        let task = sqlx::query_as::<_, Task>(
            "UPDATE tasks SET deleted_at = NOW(), updated_at = NOW()
             WHERE id = $1 AND deleted_at IS NULL
             RETURNING *",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        if let (Some(cache), Some(task)) = (&self.cache, &task) {
            cache.delete(&TaskPlacement::from(task).keys()).await;
        }

        Ok(task)
    }
}
