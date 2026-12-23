use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use uuid::Uuid;

use models::project::{CreateProject, Project, UpdateProject, is_valid_prefix};
use models::task::{ProjectTaskMatch, ProjectTaskPage, ProjectTasksQueryParams};
use repositories::project_repository::{
    DeleteProjectOutcome, ProjectRepository, UpdateProjectOutcome,
};

/// A unique violation on `projects.prefix` means another Project has it.
fn map_prefix_error(e: sqlx::Error) -> StatusCode {
    match &e {
        sqlx::Error::Database(db) if db.is_unique_violation() => StatusCode::CONFLICT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[utoipa::path(
    get,
    path = "/projects",
    responses(
        (status = 200, description = "List all projects", body = Vec<Project>),
        (status = 500, description = "Internal server error")
    ),
    tag = "Projects"
)]
pub async fn list_projects(
    State(repo): State<Arc<ProjectRepository>>,
) -> Result<impl IntoResponse, StatusCode> {
    repo.find_all()
        .await
        .map(|projects| Json(projects))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[utoipa::path(
    get,
    path = "/projects/{id}",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 200, description = "Project found", body = Project),
        (status = 404, description = "Project not found"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Projects"
)]
pub async fn get_project(
    State(repo): State<Arc<ProjectRepository>>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, StatusCode> {
    match repo.find_by_id(id).await {
        Ok(Some(project)) => Ok(Json(project)),
        Ok(None) => Err(StatusCode::NOT_FOUND),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[utoipa::path(
    post,
    path = "/projects",
    request_body = CreateProject,
    responses(
        (status = 201, description = "Project created", body = Project),
        (status = 409, description = "Another Project already has this prefix"),
        (status = 422, description = "Invalid or reserved prefix"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Projects"
)]
pub async fn create_project(
    State(repo): State<Arc<ProjectRepository>>,
    Json(input): Json<CreateProject>,
) -> Result<impl IntoResponse, StatusCode> {
    if !is_valid_prefix(&input.prefix) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    repo.create(input)
        .await
        .map(|project| (StatusCode::CREATED, Json(project)))
        .map_err(map_prefix_error)
}

#[utoipa::path(
    put,
    path = "/projects/{id}",
    params(("id" = Uuid, Path, description = "Project ID")),
    request_body = UpdateProject,
    responses(
        (status = 200, description = "Project updated", body = Project),
        (status = 404, description = "Project not found"),
        (status = 409, description = "Prefix taken by another Project, or this Project already has Tasks"),
        (status = 422, description = "Invalid or reserved prefix, or `null` for a field that can't be empty"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Projects"
)]
pub async fn update_project(
    State(repo): State<Arc<ProjectRepository>>,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateProject>,
) -> Result<impl IntoResponse, StatusCode> {
    if input
        .prefix
        .as_deref()
        .is_some_and(|prefix| !is_valid_prefix(prefix))
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    match repo.update(id, input).await {
        Ok(UpdateProjectOutcome::Updated(project)) => Ok(Json(project)),
        Ok(UpdateProjectOutcome::NotFound) => Err(StatusCode::NOT_FOUND),
        Ok(UpdateProjectOutcome::HasTasks) => Err(StatusCode::CONFLICT),
        Err(e) => Err(map_prefix_error(e)),
    }
}

#[utoipa::path(
    delete,
    path = "/projects/{id}",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 204, description = "Project deleted"),
        (status = 404, description = "Project not found"),
        (status = 409, description = "Project still has Tasks; move or delete them first"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Projects"
)]
pub async fn delete_project(
    State(repo): State<Arc<ProjectRepository>>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, StatusCode> {
    match repo.delete(id).await {
        Ok(DeleteProjectOutcome::Deleted) => Ok(StatusCode::NO_CONTENT),
        Ok(DeleteProjectOutcome::NotFound) => Err(StatusCode::NOT_FOUND),
        Ok(DeleteProjectOutcome::HasTasks) => Err(StatusCode::CONFLICT),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[utoipa::path(
    get,
    path = "/projects/{id}/tasks",
    params(
        ("id" = Uuid, Path, description = "Project ID"),
        ProjectTasksQueryParams,
    ),
    responses(
        (status = 200, description = "One page of the Project's Tasks, or of those matching `q`, `board_id` and `column_id`, and how many there are in all, newest first and without Deleted Tasks, each with its Column's name and its Board's id and name (`null` when it is in no Column)", body = ProjectTaskPage),
        (status = 400, description = "`limit` is below 1, `offset` is negative, either is not a number, or `board_id` or `column_id` is not a UUID"),
        (status = 404, description = "Project not found"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Projects"
)]
pub async fn list_project_tasks(
    State(repo): State<Arc<ProjectRepository>>,
    Path(id): Path<Uuid>,
    Query(params): Query<ProjectTasksQueryParams>,
) -> Result<impl IntoResponse, StatusCode> {
    let limit = params.limit.unwrap_or(20).min(100);
    let offset = params.offset.unwrap_or(0);
    if limit < 1 || offset < 0 {
        return Err(StatusCode::BAD_REQUEST);
    }

    let matching = ProjectTaskMatch {
        search: params.q.as_deref().map(str::trim).filter(|q| !q.is_empty()),
        board_id: params.board_id,
        column_id: params.column_id,
    };

    match repo.find_by_id(id).await {
        Ok(Some(_)) => repo
            .find_tasks(id, matching, limit, offset)
            .await
            .map(|page| Json(page))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR),
        Ok(None) => Err(StatusCode::NOT_FOUND),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}
