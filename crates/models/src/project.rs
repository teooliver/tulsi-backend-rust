use crate::update_field::reject_null;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    /// Starts the Task Reference of every Task created in this Project
    /// (`WEB` in `WEB-42`). Fixed once the Project has Tasks.
    pub prefix: String,
    pub description: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateProject {
    pub name: String,
    /// 2-5 uppercase letters or digits, starting with a letter, unique across
    /// Projects. `TUL` is reserved. Can be changed until the Project has Tasks.
    #[schema(example = "WEB")]
    pub prefix: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProject {
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub description: Option<String>,
    /// A new prefix, same rules as on create. Only allowed while the Project
    /// has no Tasks (Deleted ones included), since their Task References use
    /// the current prefix.
    #[schema(example = "WEB")]
    #[serde(default, deserialize_with = "reject_null")]
    #[schema(nullable = false)]
    pub prefix: Option<String>,
}

/// Prefixes no Project may take: `TUL` names Tickets (development work on
/// Tulsi), so a Task Reference `TUL-42` would be ambiguous.
pub const RESERVED_PREFIXES: &[&str] = &["TUL"];

/// Whether `prefix` is a valid Project prefix: 2-5 ASCII uppercase letters or
/// digits, starting with a letter, and not reserved. Mirrors the
/// `projects_prefix_*` checks in the database.
pub fn is_valid_prefix(prefix: &str) -> bool {
    let bytes = prefix.as_bytes();
    (2..=5).contains(&bytes.len())
        && bytes[0].is_ascii_uppercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && !RESERVED_PREFIXES.contains(&prefix)
}

#[cfg(test)]
mod tests {
    use super::is_valid_prefix;

    #[test]
    fn accepts_valid_prefixes() {
        for prefix in ["WE", "WEB", "WEB2", "ABCDE", "A1"] {
            assert!(is_valid_prefix(prefix), "{prefix}");
        }
    }

    #[test]
    fn rejects_invalid_prefixes() {
        for prefix in ["", "W", "ABCDEF", "web", "1AB", "WE-B", "WÉB", "TUL"] {
            assert!(!is_valid_prefix(prefix), "{prefix}");
        }
    }
}
