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
    pub title: Option<String>,
    pub description: Option<String>,
    pub project_id: Option<Uuid>,
    pub assigned_to: Option<Uuid>,
    pub column_id: Option<Uuid>,
}
