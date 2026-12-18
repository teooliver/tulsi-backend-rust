use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;
use crate::update_field::{UpdateField, reject_null};

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Label {
    pub id: Uuid,
    pub name: String,
    pub color: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateLabel {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateLabel {
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    /// A colour sets it, `null` removes it, left out keeps it.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub color: UpdateField<String>,
}
