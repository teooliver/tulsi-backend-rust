use chrono::{DateTime, Utc};
use sqlx::FromRow;
use uuid::Uuid;

/// A stored refresh token. Only the SHA-256 hash of the token is kept; the
/// token itself lives in the client's `refresh_token` cookie.
#[derive(Debug, Clone, FromRow)]
pub struct RefreshToken {
    pub id: Uuid,
    pub user_id: Uuid,
    pub token_hash: String,
    pub expires_at: DateTime<Utc>,
    /// Set when the token was exchanged at `/auth/refresh`.
    pub used_at: Option<DateTime<Utc>>,
    /// Set by logout, logout-all, or reuse detection.
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}
