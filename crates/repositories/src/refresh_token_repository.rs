use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use models::refresh_token::RefreshToken;

use crate::row_columns::REFRESH_TOKEN_COLUMNS;

/// What happened when a refresh token was presented to [`RefreshTokenRepository::rotate`].
#[derive(Debug, PartialEq, Eq)]
pub enum RotateOutcome {
    /// The token was valid: it's now used, and the new token was stored.
    Rotated { user_id: Uuid },
    /// The token had already been used. Every token of the user was revoked,
    /// because reuse usually means the token was stolen.
    Reused { user_id: Uuid },
    /// Unknown, expired or revoked token. Nothing changed.
    Invalid,
}

pub struct RefreshTokenRepository {
    pool: PgPool,
}

impl RefreshTokenRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn create(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<RefreshToken, sqlx::Error> {
        sqlx::query_as::<_, RefreshToken>(&format!(
            "INSERT INTO refresh_tokens (user_id, token_hash, expires_at)
             VALUES ($1, $2, $3) RETURNING {REFRESH_TOKEN_COLUMNS}"
        ))
        .bind(user_id)
        .bind(token_hash)
        .bind(expires_at)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn find_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<RefreshToken>, sqlx::Error> {
        sqlx::query_as::<_, RefreshToken>(&format!(
            "SELECT {REFRESH_TOKEN_COLUMNS} FROM refresh_tokens WHERE token_hash = $1"
        ))
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await
    }

    /// Exchanges the token with hash `old_hash` for a new one with hash
    /// `new_hash`, in one transaction. The old row is locked, so two concurrent
    /// refreshes with the same token can't both succeed.
    pub async fn rotate(
        &self,
        old_hash: &str,
        new_hash: &str,
        new_expires_at: DateTime<Utc>,
    ) -> Result<RotateOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let token = sqlx::query_as::<_, RefreshToken>(&format!(
            "SELECT {REFRESH_TOKEN_COLUMNS} FROM refresh_tokens WHERE token_hash = $1 FOR UPDATE"
        ))
        .bind(old_hash)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(token) = token else {
            return Ok(RotateOutcome::Invalid);
        };

        if token.used_at.is_some() {
            sqlx::query(
                "UPDATE refresh_tokens SET revoked_at = NOW()
                 WHERE user_id = $1 AND revoked_at IS NULL",
            )
            .bind(token.user_id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(RotateOutcome::Reused {
                user_id: token.user_id,
            });
        }

        if token.revoked_at.is_some() || token.expires_at <= Utc::now() {
            return Ok(RotateOutcome::Invalid);
        }

        sqlx::query("UPDATE refresh_tokens SET used_at = NOW() WHERE id = $1")
            .bind(token.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO refresh_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, $3)",
        )
        .bind(token.user_id)
        .bind(new_hash)
        .bind(new_expires_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        Ok(RotateOutcome::Rotated {
            user_id: token.user_id,
        })
    }

    /// Revokes one token (logout). Returns whether an active token was revoked.
    pub async fn revoke(&self, token_hash: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE refresh_tokens SET revoked_at = NOW()
             WHERE token_hash = $1 AND revoked_at IS NULL",
        )
        .bind(token_hash)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Revokes every active token of a user (logout everywhere). Returns how
    /// many were revoked.
    pub async fn revoke_all_for_user(&self, user_id: Uuid) -> Result<u64, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE refresh_tokens SET revoked_at = NOW()
             WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }
}
