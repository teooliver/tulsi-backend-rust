use sqlx::{FromRow, PgPool, Row};
use uuid::Uuid;

use cache::RedisCache;
use models::column::{Column, CreateColumn, UpdateColumn};
use models::task::Task;

use crate::cache_keys::{TASK_PLACEMENT_COLUMNS, TaskPlacement, task_keys};

pub struct ColumnRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl ColumnRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_by_board_id(&self, board_id: Uuid) -> Result<Vec<Column>, sqlx::Error> {
        let key = format!("board:{board_id}:columns");

        if let Some(cache) = &self.cache {
            if let Some(columns) = cache.get::<Vec<Column>>(&key).await {
                return Ok(columns);
            }
        }

        let columns = sqlx::query_as::<_, Column>(
            "SELECT * FROM columns WHERE board_id = $1 ORDER BY position ASC",
        )
        .bind(board_id)
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(&key, &columns).await;
        }

        Ok(columns)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Column>, sqlx::Error> {
        let key = format!("column:{id}");

        if let Some(cache) = &self.cache {
            if let Some(column) = cache.get::<Column>(&key).await {
                return Ok(Some(column));
            }
        }

        let column = sqlx::query_as::<_, Column>("SELECT * FROM columns WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        if let (Some(cache), Some(column)) = (&self.cache, &column) {
            cache.set(&key, column).await;
        }

        Ok(column)
    }

    pub async fn create(
        &self,
        board_id: Uuid,
        input: CreateColumn,
    ) -> Result<Column, sqlx::Error> {
        let column = sqlx::query_as::<_, Column>(
            "INSERT INTO columns (name, position, board_id) VALUES ($1, COALESCE($2, 0), $3) RETURNING *",
        )
        .bind(&input.name)
        .bind(input.position)
        .bind(board_id)
        .fetch_one(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            let board_key = format!("board:{board_id}:columns");
            cache.delete(&[&board_key]).await;
        }

        Ok(column)
    }

    pub async fn update(
        &self,
        id: Uuid,
        input: UpdateColumn,
    ) -> Result<Option<Column>, sqlx::Error> {
        let column = sqlx::query_as::<_, Column>(
            "UPDATE columns SET
                name = COALESCE($2, name),
                position = COALESCE($3, position),
                updated_at = NOW()
            WHERE id = $1
            RETURNING *",
        )
        .bind(id)
        .bind(&input.name)
        .bind(input.position)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            let key = format!("column:{id}");
            // Also invalidate board columns list if we have the column data
            let mut keys_to_delete = vec![key.clone()];
            if let Some(ref col) = column {
                keys_to_delete.push(format!("board:{}:columns", col.board_id));
            }
            let key_refs: Vec<&str> = keys_to_delete.iter().map(|s| s.as_str()).collect();
            cache.delete(&key_refs).await;
        }

        Ok(column)
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Lock the column so no task moves into it before the delete; its
        // tasks get `column_id = NULL` (ON DELETE SET NULL), so their cache
        // keys must go too.
        let column = sqlx::query_as::<_, Column>("SELECT * FROM columns WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;

        let Some(column) = column else {
            return Ok(false);
        };

        let tasks = sqlx::query_as::<_, TaskPlacement>(&format!(
            "SELECT {TASK_PLACEMENT_COLUMNS} FROM tasks WHERE column_id = $1 AND deleted_at IS NULL"
        ))
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM columns WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let mut keys = task_keys(&tasks);
            keys.push(format!("column:{id}"));
            keys.push(format!("column:{id}:tasks"));
            keys.push(format!("board:{}:columns", column.board_id));
            cache.delete(&keys).await;
        }

        Ok(true)
    }

    pub async fn find_tasks(&self, column_id: Uuid) -> Result<Vec<Task>, sqlx::Error> {
        let key = format!("column:{column_id}:tasks");

        if let Some(cache) = &self.cache {
            if let Some(tasks) = cache.get::<Vec<Task>>(&key).await {
                return Ok(tasks);
            }
        }

        let tasks = sqlx::query_as::<_, Task>(
            "SELECT * FROM tasks WHERE column_id = $1 AND deleted_at IS NULL ORDER BY created_at ASC",
        )
        .bind(column_id)
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(&key, &tasks).await;
        }

        Ok(tasks)
    }

    /// Moves a task to a new column. Returns `(old_column_id, updated_task)`.
    pub async fn move_task(
        &self,
        task_id: Uuid,
        column_id: Uuid,
    ) -> Result<Option<(Option<Uuid>, Task)>, sqlx::Error> {
        // `old` locks the row and captures its column before the update, for
        // cache invalidation and the history entry.
        let row = sqlx::query(
            "WITH old AS (
                SELECT id, column_id FROM tasks
                WHERE id = $1 AND deleted_at IS NULL
                FOR UPDATE
            )
            UPDATE tasks t SET column_id = $2, updated_at = NOW()
            FROM old
            WHERE t.id = old.id AND t.deleted_at IS NULL
            RETURNING t.*, old.column_id AS old_column_id",
        )
        .bind(task_id)
        .bind(column_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let task = Task::from_row(&row)?;
        let old_column_id: Option<Uuid> = row.try_get("old_column_id")?;

        if let Some(cache) = &self.cache {
            let new = TaskPlacement::from(&task);
            let old = TaskPlacement { column_id: old_column_id, ..new };
            cache.delete(&task_keys(&[old, new])).await;
        }

        Ok(Some((old_column_id, task)))
    }
}
