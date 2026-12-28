//! The server's migration step (`api::run_migrations`) against databases a
//! rollback or a changed file would leave behind, and a server that is already
//! running when a newer release migrates the database (ADR 0008).

mod common;

use std::str::FromStr;

use axum::http::StatusCode;
use axum_test::{TestResponse, TestServer};
use serde_json::{Value, json};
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
    // One connection, so a query runs again on the connection that prepared it.
    let pool = PgPoolOptions::new()
        .max_connections(1)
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
        .json(&json!({
            "title": "Written by the older release",
            "description": "",
            "project_id": project_id,
        }))
        .await
        .assert_status(StatusCode::CREATED);
    let tasks: Vec<Value> = server.get("/tasks").await.json();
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

/// Every table whose rows the API returns.
const TABLES: [&str; 9] = [
    "boards",
    "columns",
    "labels",
    "projects",
    "refresh_tokens",
    "saved_views",
    "task_history",
    "tasks",
    "users",
];

/// The new version migrates while the old one still serves. Postgres refuses to
/// run a prepared `SELECT *` once its table has a new column.
#[tokio::test]
async fn a_running_server_keeps_working_when_columns_are_added() {
    let (_lock, pool) = empty_database().await;
    api::run_migrations(&pool).await.unwrap();
    let server = TestServer::new(common::test_app(pool.clone(), true));

    use_every_resource(&server).await;
    for table in TABLES {
        sqlx::raw_sql(&format!(
            "ALTER TABLE {table} ADD COLUMN from_newer_release TEXT"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }

    use_every_resource(&server).await;
}

fn body(response: TestResponse) -> Value {
    assert!(
        response.status_code().is_success(),
        "{:?} {:?} answered {}",
        response.request_method(),
        response.request_url().path(),
        response.status_code()
    );
    // `DELETE` and the like answer without a body.
    serde_json::from_slice(response.as_bytes()).unwrap_or(Value::Null)
}

/// Creates, reads, updates and deletes one of each resource, as a new User.
/// Fails on the first response that isn't a success.
async fn use_every_resource(server: &TestServer) {
    let email = format!("{}@example.com", uuid::Uuid::new_v4());
    let credentials = json!({"name": "Alice", "email": email, "password": "test_password_123"});
    body(server.post("/auth/register").json(&credentials).await);
    let login = server.post("/auth/login").json(&credentials).await;
    let cookie = login.cookie("refresh_token");
    let refreshed = body(server.post("/auth/refresh").add_cookie(cookie).await);
    let token = refreshed["token"].as_str().unwrap().to_string();

    let get = async |path: String| body(server.get(&path).authorization_bearer(&token).await);
    let post = async |path: String, json: Value| {
        body(
            server
                .post(&path)
                .authorization_bearer(&token)
                .json(&json)
                .await,
        )
    };
    let put = async |path: String, json: Value| {
        body(
            server
                .put(&path)
                .authorization_bearer(&token)
                .json(&json)
                .await,
        )
    };
    let delete = async |path: String| body(server.delete(&path).authorization_bearer(&token).await);
    let id = |resource: &Value| resource["id"].as_str().unwrap().to_string();

    let user = id(&get("/auth/me".into()).await);
    get("/users".into()).await;
    get(format!("/users/{user}")).await;
    put(format!("/users/{user}"), json!({"name": "Alicia"})).await;

    let project = id(&post(
        "/projects".into(),
        json!({"name": "Website", "prefix": common::unique_prefix()}),
    )
    .await);
    get("/projects".into()).await;
    get(format!("/projects/{project}")).await;
    put(format!("/projects/{project}"), json!({"name": "Site"})).await;

    let board = id(&post("/boards".into(), json!({"name": "Roadmap"})).await);
    get("/boards".into()).await;
    get(format!("/boards/{board}")).await;
    put(format!("/boards/{board}"), json!({"name": "Plan"})).await;

    let columns = format!("/boards/{board}/columns");
    let todo = id(&post(columns.clone(), json!({"name": "To do"})).await);
    let done = id(&post(columns.clone(), json!({"name": "Done", "position": 1})).await);
    get(columns.clone()).await;
    get(format!("{columns}/{todo}")).await;
    put(format!("{columns}/{todo}"), json!({"name": "Next"})).await;

    let created = post(
        "/tasks".into(),
        json!({"title": "Write", "project_id": project, "column_id": todo, "assigned_to": user}),
    )
    .await;
    let task = id(&created);
    let reference = created["reference"].as_str().unwrap();
    get("/tasks".into()).await;
    get(format!("/tasks/{task}")).await;
    get(format!("/tasks/by-reference/{reference}")).await;
    put(format!("/tasks/{task}"), json!({"title": "Rewrite"})).await;
    // To its own Column (a new Position), then to another one (a Move).
    for column in [&todo, &done] {
        put(format!("/tasks/{task}/move"), json!({"column_id": column})).await;
    }
    get(format!("{columns}/{done}/tasks")).await;
    get(format!("/projects/{project}/tasks")).await;
    get(format!("/users/{user}/tasks")).await;
    get(format!("/tasks/{task}/history")).await;
    get(format!("/tasks/{task}/history?event_type=TaskCreated")).await;

    let name = format!("bug {}", uuid::Uuid::new_v4());
    let label = id(&post("/labels".into(), json!({"name": name})).await);
    get("/labels".into()).await;
    get(format!("/labels/{label}")).await;
    put(format!("/labels/{label}"), json!({"color": "#ff0000"})).await;
    post(format!("/tasks/{task}/labels/{label}"), Value::Null).await;
    get(format!("/tasks/{task}/labels")).await;

    let view = id(&post(
        "/saved-views".into(),
        json!({"name": "Mine", "filters": {"assigned_to": [user]}}),
    )
    .await);
    get("/saved-views".into()).await;
    get(format!("/saved-views/{view}")).await;
    put(format!("/saved-views/{view}"), json!({"name": "Ours"})).await;
    get(format!("/saved-views/{view}/tasks")).await;

    delete(format!("/saved-views/{view}")).await;
    delete(format!("/labels/{label}")).await;
    delete(format!("/tasks/{task}")).await;
    delete(format!("{columns}/{done}")).await;
    delete(format!("/boards/{board}")).await;
    delete(format!("/projects/{project}")).await;
    delete(format!("/users/{user}")).await;
}
