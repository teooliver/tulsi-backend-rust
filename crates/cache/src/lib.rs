use redis::AsyncCommands;
use redis::aio::ConnectionManager;
use serde::{Deserialize, Serialize};
use tracing::warn;
use uuid::Uuid;

const DEFAULT_TTL_SECS: u64 = 60;

/// Counter of cache lookups, labelled by `key` (the key pattern, with ids
/// replaced by `{id}`, e.g. `column:{id}:tasks`) and `result`
/// (`hit`, `miss` or `error`).
pub const CACHE_LOOKUPS_TOTAL: &str = "cache_lookups_total";

#[derive(Clone)]
pub struct RedisCache {
    conn: ConnectionManager,
}

impl RedisCache {
    pub fn new(conn: ConnectionManager) -> Self {
        Self { conn }
    }

    pub async fn get<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Option<T> {
        let mut conn = self.conn.clone();
        let (value, result) = match conn.get::<_, Option<String>>(key).await {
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
                if let Err(e) = conn.set_ex::<_, _, ()>(key, &data, DEFAULT_TTL_SECS).await {
                    warn!(key, error = %e, "Redis SET failed");
                }
            }
            Err(e) => {
                warn!(key, error = %e, "Failed to serialize value for cache");
            }
        }
    }

    /// Deletes all `keys` in a single `DEL`.
    pub async fn delete<K: AsRef<str>>(&self, keys: &[K]) {
        if keys.is_empty() {
            return;
        }
        let keys: Vec<&str> = keys.iter().map(AsRef::as_ref).collect();
        let mut conn = self.conn.clone();
        if let Err(e) = conn.del::<_, ()>(&keys).await {
            warn!(?keys, error = %e, "Redis DEL failed");
        }
    }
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
