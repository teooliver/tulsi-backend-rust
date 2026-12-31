use crate::update_field::reject_null;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Board {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    /// The Column picked at first when a Task is created on this Board or put
    /// on it from another. `null` only when the Board has no Columns.
    // `deserialize_with` makes a missing field an error instead of `None`, so
    // a Board the previous release cached without it counts as a cache miss.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub default_column_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateBoard {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateBoard {
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub description: Option<String>,
    /// Must be one of this Board's Columns.
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub default_column_id: Option<Uuid>,
}
