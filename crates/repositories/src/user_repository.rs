use sqlx::PgPool;
use uuid::Uuid;

use cache::RedisCache;
use models::task::Task;
use models::user::{UpdateUser, User};

use crate::cache_keys::{self as keys, TASK_PLACEMENT_COLUMNS, TaskPlacement, task_keys};
use crate::row_columns::{TASK_COLUMNS, USER_COLUMNS};

pub struct UserRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl UserRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_all(&self) -> Result<Vec<User>, sqlx::Error> {
        if let Some(cache) = &self.cache
            && let Some(users) = cache.get::<Vec<User>>(keys::USERS_ALL).await
        {
            return Ok(users);
        }

        let users = sqlx::query_as::<_, User>(&format!(
            "SELECT {USER_COLUMNS} FROM users ORDER BY created_at DESC"
        ))
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(keys::USERS_ALL, &users).await;
        }

        Ok(users)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<User>, sqlx::Error> {
        let key = keys::user(id);

        if let Some(cache) = &self.cache
            && let Some(user) = cache.get::<User>(&key).await
        {
            return Ok(Some(user));
        }

        let user =
            sqlx::query_as::<_, User>(&format!("SELECT {USER_COLUMNS} FROM users WHERE id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;

        if let (Some(cache), Some(user)) = (&self.cache, &user) {
            cache.set(&key, user).await;
        }

        Ok(user)
    }

    pub async fn find_by_email(&self, email: &str) -> Result<Option<User>, sqlx::Error> {
        sqlx::query_as::<_, User>(&format!(
            "SELECT {USER_COLUMNS} FROM users WHERE email = $1"
        ))
        .bind(email)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn create(
        &self,
        name: &str,
        email: &str,
        password_hash: &str,
    ) -> Result<User, sqlx::Error> {
        let user = sqlx::query_as::<_, User>(&format!(
            "INSERT INTO users (name, email, password_hash)
             VALUES ($1, $2, $3)
             RETURNING {USER_COLUMNS}"
        ))
        .bind(name)
        .bind(email)
        .bind(password_hash)
        .fetch_one(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.delete(&[keys::USERS_ALL]).await;
        }

        Ok(user)
    }

    pub async fn update(&self, id: Uuid, input: UpdateUser) -> Result<Option<User>, sqlx::Error> {
        let user = sqlx::query_as::<_, User>(&format!(
            "UPDATE users SET
                name = COALESCE($2, name),
                email = COALESCE($3, email),
                updated_at = NOW()
            WHERE id = $1
            RETURNING {USER_COLUMNS}"
        ))
        .bind(id)
        .bind(&input.name)
        .bind(&input.email)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            let key = keys::user(id);
            cache.delete(&[key.as_str(), keys::USERS_ALL]).await;
        }

        Ok(user)
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Tasks they wrote or are assigned to get `author` / `assigned_to` set
        // to NULL, and their saved views are deleted (cascade). Lock the user
        // so nothing new references them meanwhile, and collect cache keys.
        let user_exists: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM users WHERE id = $1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if user_exists.is_none() {
            return Ok(false);
        }

        let tasks = sqlx::query_as::<_, TaskPlacement>(&format!(
            "SELECT {TASK_PLACEMENT_COLUMNS} FROM tasks
             WHERE (author = $1 OR assigned_to = $1) AND deleted_at IS NULL"
        ))
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;

        let saved_view_ids: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM saved_views WHERE owner_id = $1")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let mut stale_keys = task_keys(&tasks);
            stale_keys.push(keys::user(id));
            stale_keys.push(keys::USERS_ALL.to_string());
            stale_keys.push(keys::user_tasks(id));
            stale_keys.push(keys::owner_saved_views(id));
            stale_keys.extend(saved_view_ids.iter().map(|v| keys::saved_view(*v)));
            cache.delete(&stale_keys).await;
        }

        Ok(true)
    }

    pub async fn find_tasks(&self, user_id: Uuid) -> Result<Vec<Task>, sqlx::Error> {
        let key = keys::user_tasks(user_id);

        if let Some(cache) = &self.cache
            && let Some(tasks) = cache.get::<Vec<Task>>(&key).await
        {
            return Ok(tasks);
        }

        let tasks = sqlx::query_as::<_, Task>(&format!(
            "SELECT {TASK_COLUMNS} FROM tasks
             WHERE assigned_to = $1 AND deleted_at IS NULL
             ORDER BY created_at DESC"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(&key, &tasks).await;
        }

        Ok(tasks)
    }
}
