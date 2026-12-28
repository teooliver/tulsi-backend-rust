use sqlx::PgPool;
use uuid::Uuid;

use cache::RedisCache;
use models::label::{CreateLabel, Label, UpdateLabel};

use crate::cache_keys as keys;
use crate::row_columns::{LABEL_COLUMNS, qualified};

pub struct LabelRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl LabelRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_all(&self) -> Result<Vec<Label>, sqlx::Error> {
        let key = keys::LABELS_ALL;

        if let Some(cache) = &self.cache
            && let Some(labels) = cache.get::<Vec<Label>>(key).await
        {
            return Ok(labels);
        }

        let labels = sqlx::query_as::<_, Label>(&format!(
            "SELECT {LABEL_COLUMNS} FROM labels ORDER BY name ASC"
        ))
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(key, &labels).await;
        }

        Ok(labels)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Label>, sqlx::Error> {
        let key = keys::label(id);

        if let Some(cache) = &self.cache
            && let Some(label) = cache.get::<Label>(&key).await
        {
            return Ok(Some(label));
        }

        let label = sqlx::query_as::<_, Label>(&format!(
            "SELECT {LABEL_COLUMNS} FROM labels WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        if let (Some(cache), Some(label)) = (&self.cache, &label) {
            cache.set(&key, label).await;
        }

        Ok(label)
    }

    pub async fn create(&self, input: CreateLabel) -> Result<Label, sqlx::Error> {
        let label = sqlx::query_as::<_, Label>(&format!(
            "INSERT INTO labels (name, color) VALUES ($1, $2) RETURNING {LABEL_COLUMNS}"
        ))
        .bind(&input.name)
        .bind(&input.color)
        .fetch_one(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.delete(&[keys::LABELS_ALL]).await;
        }

        Ok(label)
    }

    pub async fn update(&self, id: Uuid, input: UpdateLabel) -> Result<Option<Label>, sqlx::Error> {
        let label = sqlx::query_as::<_, Label>(&format!(
            "UPDATE labels SET
                name       = COALESCE($2, name),
                color      = CASE WHEN $3 THEN $4 ELSE color END,
                updated_at = NOW()
             WHERE id = $1
             RETURNING {LABEL_COLUMNS}"
        ))
        .bind(id)
        .bind(&input.name)
        .bind(input.color.is_change())
        .bind(input.color.new_value())
        .fetch_optional(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache
                .delete(&[keys::label(id).as_str(), keys::LABELS_ALL])
                .await;
        }

        Ok(label)
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, sqlx::Error> {
        let result = sqlx::query("DELETE FROM labels WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;

        if let Some(cache) = &self.cache {
            cache
                .delete(&[keys::label(id).as_str(), keys::LABELS_ALL])
                .await;
        }

        Ok(result.rows_affected() > 0)
    }

    pub async fn find_labels_for_task(&self, task_id: Uuid) -> Result<Vec<Label>, sqlx::Error> {
        sqlx::query_as::<_, Label>(&format!(
            "SELECT {}
             FROM labels l
             JOIN task_labels tl ON tl.label_id = l.id
             JOIN tasks t ON t.id = tl.task_id AND t.deleted_at IS NULL
             WHERE tl.task_id = $1
             ORDER BY l.name ASC",
            qualified("l", LABEL_COLUMNS)
        ))
        .bind(task_id)
        .fetch_all(&self.pool)
        .await
    }

    /// Returns `None` if the task doesn't exist or is deleted, otherwise whether
    /// the row was inserted (false if the pair already existed). A missing
    /// label surfaces as a foreign-key violation.
    pub async fn attach_to_task(
        &self,
        task_id: Uuid,
        label_id: Uuid,
    ) -> Result<Option<bool>, sqlx::Error> {
        let (task_exists, inserted): (bool, bool) = sqlx::query_as(
            "WITH live AS (SELECT id FROM tasks WHERE id = $1 AND deleted_at IS NULL),
                  ins AS (
                      INSERT INTO task_labels (task_id, label_id)
                      SELECT id, $2 FROM live
                      ON CONFLICT DO NOTHING
                      RETURNING 1
                  )
             SELECT EXISTS (SELECT 1 FROM live), EXISTS (SELECT 1 FROM ins)",
        )
        .bind(task_id)
        .bind(label_id)
        .fetch_one(&self.pool)
        .await?;

        Ok(task_exists.then_some(inserted))
    }

    pub async fn detach_from_task(
        &self,
        task_id: Uuid,
        label_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "DELETE FROM task_labels
             WHERE task_id = $1 AND label_id = $2
               AND EXISTS (SELECT 1 FROM tasks WHERE id = $1 AND deleted_at IS NULL)",
        )
        .bind(task_id)
        .bind(label_id)
        .execute(&self.pool)
        .await?;

        Ok(result.rows_affected() > 0)
    }
}
