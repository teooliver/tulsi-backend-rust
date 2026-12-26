use sqlx::PgPool;
use sqlx::migrate::{MigrateError, Migrator};

/// Applies the migrations in `migrations/` that the database doesn't have yet.
/// The server runs this at startup.
///
/// A database that also has migrations this build doesn't know is fine: that is
/// what a rollback looks like, older code on a newer schema. By default sqlx
/// refuses to start on one. Every migration has to keep the previous release
/// working for this to be safe (ADR 0008).
///
/// A migration this build does know but whose file was changed after it ran is
/// still an error.
pub async fn run_migrations(pool: &PgPool) -> Result<(), MigrateError> {
    let mut migrator: Migrator = sqlx::migrate!("../../migrations");
    migrator.set_ignore_missing(true);
    migrator.run(pool).await
}
