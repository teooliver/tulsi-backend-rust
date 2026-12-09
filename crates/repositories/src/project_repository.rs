use sqlx::PgPool;
use uuid::Uuid;

use cache::RedisCache;
use models::project::{CreateProject, Project, UpdateProject};
use models::task::Task;

use crate::cache_keys::{self as keys, TASK_PLACEMENT_COLUMNS, TaskPlacement, task_keys};

pub struct ProjectRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl ProjectRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_all(&self) -> Result<Vec<Project>, sqlx::Error> {
        if let Some(cache) = &self.cache {
            if let Some(projects) = cache.get::<Vec<Project>>(keys::PROJECTS_ALL).await {
                return Ok(projects);
            }
        }

        let projects =
            sqlx::query_as::<_, Project>("SELECT * FROM projects ORDER BY created_at DESC")
                .fetch_all(&self.pool)
                .await?;

        if let Some(cache) = &self.cache {
            cache.set(keys::PROJECTS_ALL, &projects).await;
        }

        Ok(projects)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Project>, sqlx::Error> {
        let key = keys::project(id);

        if let Some(cache) = &self.cache {
            if let Some(project) = cache.get::<Project>(&key).await {
                return Ok(Some(project));
            }
        }

        let project = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        if let (Some(cache), Some(project)) = (&self.cache, &project) {
            cache.set(&key, project).await;
        }

        Ok(project)
    }

    pub async fn create(&self, input: CreateProject) -> Result<Project, sqlx::Error> {
        let project = sqlx::query_as::<_, Project>(
            "INSERT INTO projects (name, description) VALUES ($1, $2) RETURNING *",
        )
        .bind(&input.name)
        .bind(input.description.unwrap_or_default())
        .fetch_one(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.delete(&[keys::PROJECTS_ALL]).await;
        }

        Ok(project)
    }

    pub async fn update(
        &self,
        id: Uuid,
        input: UpdateProject,
    ) -> Result<Option<Project>, sqlx::Error> {
        let project = sqlx::query_as::<_, Project>(
            "UPDATE projects SET
                name = COALESCE($2, name),
                description = COALESCE($3, description),
                updated_at = NOW()
            WHERE id = $1
            RETURNING *",
        )
        .bind(id)
        .bind(&input.name)
        .bind(&input.description)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            let key = keys::project(id);
            cache.delete(&[key.as_str(), keys::PROJECTS_ALL]).await;
        }

        Ok(project)
    }

    pub async fn delete(&self, id: Uuid) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Its tasks get `project_id = NULL` (ON DELETE SET NULL). Lock the
        // project so no task joins it meanwhile, and collect their cache keys.
        let project_exists: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM projects WHERE id = $1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if project_exists.is_none() {
            return Ok(false);
        }

        let tasks = sqlx::query_as::<_, TaskPlacement>(&format!(
            "SELECT {TASK_PLACEMENT_COLUMNS} FROM tasks WHERE project_id = $1 AND deleted_at IS NULL"
        ))
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM projects WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let mut stale_keys = task_keys(&tasks);
            stale_keys.push(keys::project(id));
            stale_keys.push(keys::PROJECTS_ALL.to_string());
            stale_keys.push(keys::project_tasks(id));
            cache.delete(&stale_keys).await;
        }

        Ok(true)
    }

    pub async fn find_tasks(&self, project_id: Uuid) -> Result<Vec<Task>, sqlx::Error> {
        let key = keys::project_tasks(project_id);

        if let Some(cache) = &self.cache {
            if let Some(tasks) = cache.get::<Vec<Task>>(&key).await {
                return Ok(tasks);
            }
        }

        let tasks = sqlx::query_as::<_, Task>(
            "SELECT * FROM tasks WHERE project_id = $1 AND deleted_at IS NULL ORDER BY created_at DESC",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(&key, &tasks).await;
        }

        Ok(tasks)
    }
}
