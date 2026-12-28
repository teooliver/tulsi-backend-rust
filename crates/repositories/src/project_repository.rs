use sqlx::PgPool;
use uuid::Uuid;

use cache::RedisCache;
use models::project::{CreateProject, Project, UpdateProject};
use models::task::{ProjectTask, ProjectTaskMatch, ProjectTaskPage};

use crate::cache_keys as keys;
use crate::row_columns::{PROJECT_COLUMNS, TASK_COLUMNS, qualified};

/// The outcome of [`ProjectRepository::update`].
#[derive(Debug)]
pub enum UpdateProjectOutcome {
    Updated(Project),
    NotFound,
    /// A new prefix was asked for, but the Project already has Tasks.
    HasTasks,
}

/// The outcome of [`ProjectRepository::delete`].
#[derive(Debug, PartialEq, Eq)]
pub enum DeleteProjectOutcome {
    Deleted,
    NotFound,
    /// The Project still has Tasks; every Task needs a Project, so they must
    /// be moved to another Project or deleted first.
    HasTasks,
}

/// An `ILIKE` pattern for text containing `search`. `%`, `_` and `\` in it are
/// escaped, so they match themselves.
fn contains_pattern(search: &str) -> String {
    let escaped = search
        .replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_");
    format!("%{escaped}%")
}

pub struct ProjectRepository {
    pool: PgPool,
    cache: Option<RedisCache>,
}

impl ProjectRepository {
    pub fn new(pool: PgPool, cache: Option<RedisCache>) -> Self {
        Self { pool, cache }
    }

    pub async fn find_all(&self) -> Result<Vec<Project>, sqlx::Error> {
        if let Some(cache) = &self.cache
            && let Some(projects) = cache.get::<Vec<Project>>(keys::PROJECTS_ALL).await
        {
            return Ok(projects);
        }

        let projects = sqlx::query_as::<_, Project>(&format!(
            "SELECT {PROJECT_COLUMNS} FROM projects ORDER BY created_at DESC"
        ))
        .fetch_all(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.set(keys::PROJECTS_ALL, &projects).await;
        }

        Ok(projects)
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Project>, sqlx::Error> {
        let key = keys::project(id);

        if let Some(cache) = &self.cache
            && let Some(project) = cache.get::<Project>(&key).await
        {
            return Ok(Some(project));
        }

        let project = sqlx::query_as::<_, Project>(&format!(
            "SELECT {PROJECT_COLUMNS} FROM projects WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        if let (Some(cache), Some(project)) = (&self.cache, &project) {
            cache.set(&key, project).await;
        }

        Ok(project)
    }

    pub async fn create(&self, input: CreateProject) -> Result<Project, sqlx::Error> {
        let project = sqlx::query_as::<_, Project>(&format!(
            "INSERT INTO projects (name, prefix, description)
             VALUES ($1, $2, $3)
             RETURNING {PROJECT_COLUMNS}"
        ))
        .bind(&input.name)
        .bind(&input.prefix)
        .bind(input.description.unwrap_or_default())
        .fetch_one(&self.pool)
        .await?;

        if let Some(cache) = &self.cache {
            cache.delete(&[keys::PROJECTS_ALL]).await;
        }

        Ok(project)
    }

    /// Updates a Project. A new prefix is only accepted while the Project has
    /// no Tasks, Deleted ones included: their Task References use the current
    /// prefix. Sending the current prefix again is not a change.
    pub async fn update(
        &self,
        id: Uuid,
        input: UpdateProject,
    ) -> Result<UpdateProjectOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Lock the project: a Task being created in it waits (its insert reads
        // the prefix with FOR KEY SHARE) and then sees the new prefix.
        let current: Option<(String,)> =
            sqlx::query_as("SELECT prefix FROM projects WHERE id = $1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some((current_prefix,)) = current else {
            return Ok(UpdateProjectOutcome::NotFound);
        };

        if input
            .prefix
            .as_ref()
            .is_some_and(|prefix| *prefix != current_prefix)
        {
            let (has_tasks,): (bool,) =
                sqlx::query_as("SELECT EXISTS (SELECT 1 FROM tasks WHERE project_id = $1)")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
            if has_tasks {
                return Ok(UpdateProjectOutcome::HasTasks);
            }
        }

        let project = sqlx::query_as::<_, Project>(&format!(
            "UPDATE projects SET
                name = COALESCE($2, name),
                description = COALESCE($3, description),
                prefix = COALESCE($4, prefix),
                updated_at = NOW()
            WHERE id = $1
            RETURNING {PROJECT_COLUMNS}"
        ))
        .bind(id)
        .bind(&input.name)
        .bind(&input.description)
        .bind(&input.prefix)
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        if let Some(cache) = &self.cache {
            let key = keys::project(id);
            cache.delete(&[key.as_str(), keys::PROJECTS_ALL]).await;
        }

        Ok(UpdateProjectOutcome::Updated(project))
    }

    /// Deletes a Project that has no Tasks left. Its Deleted Tasks lose their
    /// `project_id` (ON DELETE SET NULL) but keep their Task Reference.
    pub async fn delete(&self, id: Uuid) -> Result<DeleteProjectOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Lock the project so no task joins it between the check and the delete.
        let project_exists: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM projects WHERE id = $1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if project_exists.is_none() {
            return Ok(DeleteProjectOutcome::NotFound);
        }

        let (has_tasks,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM tasks WHERE project_id = $1 AND deleted_at IS NULL)",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if has_tasks {
            return Ok(DeleteProjectOutcome::HasTasks);
        }

        sqlx::query("DELETE FROM projects WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;

        // No live task was in the project, so no cached task changed.
        if let Some(cache) = &self.cache {
            let key = keys::project(id);
            cache.delete(&[key.as_str(), keys::PROJECTS_ALL]).await;
        }

        Ok(DeleteProjectOutcome::Deleted)
    }

    /// One page of the Project's Tasks, newest first and without Deleted Tasks,
    /// each with its Column's name and its Board's id and name, plus how many
    /// Tasks there are in all. Only Tasks that match `matching` are returned and
    /// counted. Tasks created at the same moment are ordered by id, so paging
    /// never repeats or misses one. Not cached: the names belong to other rows,
    /// and a rename of a Column or Board would have to find every Project with
    /// a Task in it to clear the list.
    pub async fn find_tasks(
        &self,
        project_id: Uuid,
        matching: ProjectTaskMatch<'_>,
        limit: i64,
        offset: i64,
    ) -> Result<ProjectTaskPage, sqlx::Error> {
        let pattern = matching.search.map(contains_pattern);

        // Counted on its own: a window count would be lost with the rows when
        // `offset` is past the end. Its conditions must stay the same as those of
        // the page below.
        let (total,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*)
            FROM tasks t
            LEFT JOIN columns c ON c.id = t.column_id
            WHERE t.project_id = $1 AND t.deleted_at IS NULL
                AND ($2::text IS NULL OR t.title ILIKE $2 OR t.reference ILIKE $2)
                AND ($3::uuid IS NULL OR c.board_id = $3)
                AND ($4::uuid IS NULL OR t.column_id = $4)",
        )
        .bind(project_id)
        .bind(&pattern)
        .bind(matching.board_id)
        .bind(matching.column_id)
        .fetch_one(&self.pool)
        .await?;

        let tasks = sqlx::query_as::<_, ProjectTask>(&format!(
            "SELECT {}, c.name AS column_name, b.id AS board_id, b.name AS board_name
            FROM tasks t
            LEFT JOIN columns c ON c.id = t.column_id
            LEFT JOIN boards b ON b.id = c.board_id
            WHERE t.project_id = $1 AND t.deleted_at IS NULL
                AND ($2::text IS NULL OR t.title ILIKE $2 OR t.reference ILIKE $2)
                AND ($3::uuid IS NULL OR c.board_id = $3)
                AND ($4::uuid IS NULL OR t.column_id = $4)
            ORDER BY t.created_at DESC, t.id DESC
            LIMIT $5 OFFSET $6",
            qualified("t", TASK_COLUMNS)
        ))
        .bind(project_id)
        .bind(&pattern)
        .bind(matching.board_id)
        .bind(matching.column_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        Ok(ProjectTaskPage { tasks, total })
    }
}
