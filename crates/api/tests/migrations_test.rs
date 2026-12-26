//! The server's migration step (`api::run_migrations`) against databases a
//! rollback or a changed file would leave behind (ADR 0008).

mod common;

use std::str::FromStr;

use axum::http::StatusCode;
use axum_test::TestServer;
use sqlx::PgPool;
use sqlx::migrate::MigrateError;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

const DATABASE: &str = "tulsi_migrations_test";

/// An empty database of its own, because these tests leave the migrations table
/// in a state the other tests must not see. Dropped at the start of the next
/// test, so a failing test can't leave more than one behind.
///
/// Keep the first pool alive: it holds the lock that serializes the tests.
async fn empty_database() -> (PgPool, PgPool) {
    let lock = common::setup_test_db().await;
    for sql in [
        format!("DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE)"),
        format!("CREATE DATABASE {DATABASE}"),
    ] {
        sqlx::raw_sql(&sql).execute(&lock).await.unwrap();
    }

    let options = PgConnectOptions::from_str(&common::test_database_url())
        .unwrap()
        .database(DATABASE);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap();
    (lock, pool)
}

/// What a newer release leaves behind: a schema change, recorded under a
/// version this build has no file for.
async fn apply_migration_from_a_newer_release(pool: &PgPool) {
    sqlx::raw_sql(
        "ALTER TABLE tasks ADD COLUMN from_newer_release TEXT;
         INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (999999, 'from newer release', TRUE, '\\x00', 0);",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn an_older_server_runs_on_a_newer_database() {
    let (_lock, pool) = empty_database().await;
    api::run_migrations(&pool).await.unwrap();
    apply_migration_from_a_newer_release(&pool).await;

    api::run_migrations(&pool)
        .await
        .expect("a migration from a newer release should not stop the server");

    let mut server = TestServer::new(common::test_app(pool, true));
    let token = common::auth_token(&server).await;
    server.add_header("authorization", format!("Bearer {token}"));
    let project_id = common::create_project(&server).await;
    server
        .post("/tasks")
        .json(&serde_json::json!({
            "title": "Written by the older release",
            "description": "",
            "project_id": project_id,
        }))
        .await
        .assert_status(StatusCode::CREATED);
    let tasks: Vec<serde_json::Value> = server.get("/tasks").await.json();
    assert_eq!(tasks.len(), 1);
}

#[tokio::test]
async fn a_changed_migration_still_stops_the_server() {
    let (_lock, pool) = empty_database().await;
    api::run_migrations(&pool).await.unwrap();
    sqlx::query("UPDATE _sqlx_migrations SET checksum = '\\x00' WHERE version = 1")
        .execute(&pool)
        .await
        .unwrap();

    let result = api::run_migrations(&pool).await;

    assert!(
        matches!(result, Err(MigrateError::VersionMismatch(1))),
        "expected migration 1 to fail its checksum, got: {result:?}"
    );
}
