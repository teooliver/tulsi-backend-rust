use crate::update_field::{UpdateField, reject_null};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Task {
    pub id: Uuid,
    /// The Task Reference, e.g. `WEB-42`: the prefix of the Project the Task
    /// was created in plus `reference_number`. Never changes, even if the
    /// Task changes Project, and is never reused.
    #[schema(example = "WEB-42")]
    pub reference: String,
    /// The number part of `reference`, counting up per prefix.
    #[schema(example = 42)]
    pub reference_number: i32,
    pub title: String,
    pub description: String,
    pub project_id: Option<Uuid>,
    pub author: Option<Uuid>,
    pub assigned_to: Option<Uuid>,
    pub column_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A Task as listed on its Project (`GET /projects/{id}/tasks`): every Task
/// field, plus the name of the Column it is in and the id and name of that
/// Column's Board, so a client can show where the Task stands, and link to its
/// Board, without fetching every Board.
#[derive(Debug, Serialize, Deserialize, FromRow, ToSchema)]
pub struct ProjectTask {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub task: Task,
    /// `null` when the Task is in no Column.
    #[schema(example = "In progress")]
    pub column_name: Option<String>,
    /// The id of the Column's Board; `null` when the Task is in no Column.
    pub board_id: Option<Uuid>,
    /// The name of the Column's Board; `null` when the Task is in no Column.
    #[schema(example = "Roadmap")]
    pub board_name: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTask {
    pub title: String,
    pub description: Option<String>,
    /// Required. Its prefix starts the new Task's Task Reference.
    pub project_id: Uuid,
    pub assigned_to: Option<Uuid>,
    pub column_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTask {
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub project_id: Option<Uuid>,
    /// A User id sets the Assignee, `null` removes it, left out keeps it.
    #[serde(default)]
    #[schema(value_type = Option<Uuid>)]
    pub assigned_to: UpdateField<Uuid>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub column_id: Option<Uuid>,
}
