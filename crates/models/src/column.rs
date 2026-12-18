use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;
use crate::update_field::reject_null;

#[derive(Debug, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Column {
    pub id: Uuid,
    pub name: String,
    pub position: i32,
    pub board_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateColumn {
    pub name: String,
    pub position: Option<i32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateColumn {
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub position: Option<i32>,
}

/// Puts a Task into a Column at a given Position. If `column_id` is the
/// Task's own Column, this only changes its Position (not a Move).
#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveTask {
    pub column_id: Uuid,
    /// The Task goes just above this Task, which must be in `column_id`.
    /// Left out, the Task goes to the bottom of the Column.
    pub before_task_id: Option<Uuid>,
}
