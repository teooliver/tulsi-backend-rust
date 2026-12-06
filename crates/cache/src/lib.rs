use std::future::Future;
use std::time::Duration;

use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use redis::{AsyncCommands, RedisResult};
use serde::{Deserialize, Serialize};
use tracing::warn;
use uuid::Uuid;

const DEFAULT_TTL_SECS: u64 = 60;

/// Longest a request waits on any one cache operation before treating it as a
/// failure (a miss for reads). Keeps a slow, down or reconnecting Redis from
/// stalling requests: they fall back to Postgres instead.
const OPERATION_TIMEOUT: Duration = Duration::from_millis(200);

/// Per TCP connection attempt, at startup and on reconnect.
const CONNECTION_TIMEOUT: Duration = Duration::from_millis(500);

/// Counter of cache lookups, labelled by `key` (the key pattern, with ids
/// replaced by `{id}`, e.g. `column:{id}:tasks`) and `result`
/// (`hit`, `miss` or `error`; a timeout counts as `error`).
pub const CACHE_LOOKUPS_TOTAL: &str = "cache_lookups_total";

#[derive(Clone)]
pub struct RedisCache {
    conn: ConnectionManager,
}

impl RedisCache {
    /// Connects to Redis at `url`, giving up within about two seconds if it's
    /// unreachable.
    ///
    /// The redis crate's defaults are unsafe here: no connection or response
    /// timeout, and in 0.27 its retry backoff adds up to about five minutes, during
    /// which startup blocks and, after a disconnect, every command waits. We
    /// allow one retry, capped at one second, and time out each attempt.
    pub async fn connect(url: &str) -> RedisResult<Self> {
        let client = redis::Client::open(url)?;
        let config = ConnectionManagerConfig::new()
            .set_connection_timeout(CONNECTION_TIMEOUT)
            .set_response_timeout(OPERATION_TIMEOUT)
            .set_number_of_retries(1)
            .set_max_delay(1_000);
        let conn = ConnectionManager::new_with_config(client, config).await?;
        Ok(Self { conn })
    }

    pub async fn get<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Option<T> {
        let mut conn = self.conn.clone();
        let (value, result) = match with_timeout(conn.get::<_, Option<String>>(key)).await {
            Ok(Some(data)) => match serde_json::from_str(&data) {
                Ok(val) => (Some(val), "hit"),
                Err(e) => {
                    warn!(key, error = %e, "Failed to deserialize cached value");
                    (None, "error")
                }
            },
            Ok(None) => (None, "miss"),
            Err(e) => {
                warn!(key, error = %e, "Redis GET failed");
                (None, "error")
            }
        };
        metrics::counter!(
            CACHE_LOOKUPS_TOTAL,
            "key" => key_pattern(key),
            "result" => result
        )
        .increment(1);
        value
    }

    pub async fn set<T: Serialize>(&self, key: &str, value: &T) {
        let mut conn = self.conn.clone();
        match serde_json::to_string(value) {
            Ok(data) => {
                if let Err(e) =
                    with_timeout(conn.set_ex::<_, _, ()>(key, &data, DEFAULT_TTL_SECS)).await
                {
                    warn!(key, error = %e, "Redis SET failed");
                }
            }
            Err(e) => {
                warn!(key, error = %e, "Failed to serialize value for cache");
            }
        }
    }

    /// Deletes all `keys` in a single `DEL`. If it fails, the keys stay stale
    /// until their TTL expires.
    pub async fn delete<K: AsRef<str>>(&self, keys: &[K]) {
        if keys.is_empty() {
            return;
        }
        let keys: Vec<&str> = keys.iter().map(AsRef::as_ref).collect();
        let mut conn = self.conn.clone();
        if let Err(e) = with_timeout(conn.del::<_, ()>(&keys)).await {
            warn!(?keys, error = %e, "Redis DEL failed");
        }
    }
}

/// Runs a Redis command, failing it after [`OPERATION_TIMEOUT`]. This covers
/// the wait for an in-progress reconnect, which the response timeout doesn't.
async fn with_timeout<T>(command: impl Future<Output = RedisResult<T>>) -> RedisResult<T> {
    tokio::time::timeout(OPERATION_TIMEOUT, command)
        .await
        .unwrap_or_else(|_| {
            Err(redis::RedisError::from((
                redis::ErrorKind::IoError,
                "cache operation timed out",
            )))
        })
}

/// Replaces every UUID segment of `key` with `{id}`, so metric labels stay
/// bounded: `column:6f1c…:tasks` becomes `column:{id}:tasks`.
fn key_pattern(key: &str) -> String {
    key.split(':')
        .map(|segment| {
            if Uuid::parse_str(segment).is_ok() {
                "{id}"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(test)]
mod tests {
    use super::key_pattern;

    #[test]
    fn key_pattern_replaces_ids() {
        assert_eq!(
            key_pattern("column:6f1c2b9e-1d2a-4c3b-9f8e-0a1b2c3d4e5f:tasks"),
            "column:{id}:tasks"
        );
        assert_eq!(key_pattern("tasks:all"), "tasks:all");
    }
}
