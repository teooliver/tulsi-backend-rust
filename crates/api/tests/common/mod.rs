use axum::Router;
use axum::http::{HeaderValue, header};
use axum_test::TestServer;
use metrics_exporter_prometheus::PrometheusHandle;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use uuid::Uuid;

// Used by http_*_test.rs and workflow_kanban_test.rs
// This is a common pattern for test helper modules — Rust's dead code analysis doesn't see cross-file usage within the `tests/` directory.
#[allow(dead_code)]
pub async fn setup_test_app() -> Router {
    test_app(setup_test_db().await, true)
}

/// The app on `pool`, without Redis. Registration is open in every other test
/// app; `registration_open: false` is what production runs unless
/// `REGISTRATION_ENABLED=true`.
#[allow(dead_code)]
pub fn test_app(pool: PgPool, registration_open: bool) -> Router {
    let auth_config = api::AuthConfig {
        jwt_secret: test_jwt_secret(),
        secure_cookies: true,
        registration_open,
    };
    api::build_app(
        pool,
        None,
        prometheus_handle(),
        auth_config,
        api::ExposedEndpoints::default(),
    )
}

/// Like `setup_test_app()`, but backed by a real Redis so the cache paths run.
/// Uses database 15 of `TEST_REDIS_URL` (default `redis://localhost:6379/15`,
/// the docker compose `redis` service), flushed before each test. The test DB
/// advisory lock taken by `setup_test_db()` also serializes Redis use.
#[allow(dead_code)]
pub async fn setup_cached_test_app() -> Router {
    setup_cached_test_app_via(&test_redis_url()).await
}

/// `TEST_REDIS_URL`, or the docker compose `redis` service's database 15.
#[allow(dead_code)]
pub fn test_redis_url() -> String {
    std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379/15".to_string())
}

/// Like `setup_cached_test_app()`, but the app connects to Redis through
/// `connect_url` (for example a proxy that a test can cut off). The test Redis
/// database is still flushed first.
#[allow(dead_code)]
pub async fn setup_cached_test_app_via(connect_url: &str) -> Router {
    let pool = setup_test_db().await;

    let mut conn = redis::Client::open(test_redis_url())
        .and_then(|client| client.get_connection())
        .expect("Failed to connect to test Redis (is `docker compose up -d redis` running?)");
    redis::cmd("FLUSHDB")
        .query::<()>(&mut conn)
        .expect("Failed to flush test Redis");

    let cache = cache::RedisCache::connect(connect_url)
        .await
        .expect("Failed to connect to Redis for the test app");

    let auth_config = api::AuthConfig {
        jwt_secret: test_jwt_secret(),
        secure_cookies: true,
        registration_open: true,
    };
    api::build_app(
        pool,
        Some(cache),
        prometheus_handle(),
        auth_config,
        api::ExposedEndpoints::default(),
    )
}

/// The global Prometheus recorder, installed once per test binary and shared by
/// every test app, so `/metrics` shows what the `metrics` macros recorded.
/// Counters accumulate across the tests in a binary.
pub fn prometheus_handle() -> PrometheusHandle {
    static HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();
    HANDLE
        .get_or_init(|| {
            observability::prometheus_builder()
                .install_recorder()
                .expect("failed to install Prometheus recorder")
        })
        .clone()
}

/// The secret `setup_test_app()` signs with; `mint_token()` must use the same one.
pub fn test_jwt_secret() -> String {
    std::env::var("JWT_SECRET").unwrap_or_else(|_| api::DEV_JWT_SECRET.to_string())
}

/// `TEST_DATABASE_URL`, else the docker compose test Postgres over TLS,
/// verified against the dev CA in .dev-certs/ like Neon in production.
pub fn test_database_url() -> String {
    std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| {
        concat!(
            "postgres://db_user_test:12345@localhost:5433/tulsi_test_db_test",
            "?sslmode=verify-full&sslrootcert=",
            env!("CARGO_MANIFEST_DIR"),
            "/../../.dev-certs/ca.crt"
        )
        .to_string()
    })
}

pub async fn setup_test_db() -> PgPool {
    let database_url = test_database_url();

    // Single-connection pool + session-level advisory lock serializes every
    // test across binaries. Lock releases when the pool/connection drops at
    // end of test, so a panicking test still frees the next one.
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(60))
        .connect(&database_url)
        .await
        .expect("Failed to connect to test database");

    sqlx::query("SELECT pg_advisory_lock(8723451276)")
        .execute(&pool)
        .await
        .expect("Failed to acquire test database lock");

    api::run_migrations(&pool)
        .await
        .expect("Failed to run migrations");

    // Clean data before each test (CASCADE handles dependent tables like saved_views, task_history, task_labels)
    sqlx::raw_sql(
        "TRUNCATE tasks, columns, projects, boards, users, saved_views, labels, refresh_tokens, task_reference_counters RESTART IDENTITY CASCADE",
    )
    .execute(&pool)
    .await
    .expect("Failed to clean up test database");

    pool
}

/// Inserts a user directly and returns their id. Use it wherever a task needs
/// an Author, since `tasks.author` is a foreign key to `users`.
#[allow(dead_code)]
pub async fn make_user(pool: &PgPool) -> Uuid {
    let email = format!("author_{}@example.com", Uuid::new_v4());
    let row: (Uuid,) =
        sqlx::query_as("INSERT INTO users (name, email) VALUES ('Test Author', $1) RETURNING id")
            .bind(email)
            .fetch_one(pool)
            .await
            .expect("Failed to create test user");
    row.0
}

/// A Project prefix that no other call in this test binary returns: `P0000`,
/// `P0001` and so on. Other binaries count from `P0000` too, which is fine: the
/// database is emptied before each test and used by one test at a time. Don't
/// write a prefix of this form in a test by hand.
#[allow(dead_code)]
pub fn unique_prefix() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(
        n <= 9999,
        "unique_prefix() ran out of five-character prefixes"
    );
    format!("P{n:04}")
}

/// Inserts a Project directly and returns its id. Every Task needs a Project
/// (its prefix starts the Task Reference), so use it wherever a test creates
/// a Task through a repository.
#[allow(dead_code)]
pub async fn make_project(pool: &PgPool) -> Uuid {
    let row: (Uuid,) = sqlx::query_as(
        "INSERT INTO projects (name, prefix) VALUES ('Test Project', $1) RETURNING id",
    )
    .bind(unique_prefix())
    .fetch_one(pool)
    .await
    .expect("Failed to create test project");
    row.0
}

/// Creates a Project through `POST /projects` and returns its id. Use it in
/// HTTP tests before `POST /tasks`, which requires a `project_id`.
#[allow(dead_code)]
pub async fn create_project(server: &TestServer) -> String {
    let response = server
        .post("/projects")
        .json(&serde_json::json!({"name": "Test Project", "prefix": unique_prefix()}))
        .await;
    response.assert_status(axum::http::StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    body["id"].as_str().unwrap().to_string()
}

/// Registers a new user and returns their JWT token. Each call uses a unique email.
#[allow(dead_code)]
pub async fn auth_token(server: &TestServer) -> String {
    let email = format!("test_{}@example.com", Uuid::new_v4());
    let response = server
        .post("/auth/register")
        .json(&serde_json::json!({
            "name": "Test User",
            "email": email,
            "password": "test_password_123"
        }))
        .await;
    let body: serde_json::Value = response.json();
    body["token"].as_str().unwrap().to_string()
}

/// Registers a user through `/auth/register` (the only way to create a user)
/// and returns the `user` object from the response.
#[allow(dead_code)]
pub async fn register_user(server: &TestServer, name: &str, email: &str) -> serde_json::Value {
    let response = server
        .post("/auth/register")
        .json(&serde_json::json!({
            "name": name,
            "email": email,
            "password": "test_password_123"
        }))
        .await;
    response.assert_status(axum::http::StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    body["user"].clone()
}

/// Mints a JWT for an arbitrary user_id without touching the database.
/// Use this for tests on handlers that don't store the auth user via FK.
#[allow(dead_code)]
pub fn mint_token(user_id: Uuid) -> String {
    auth::create_token(&test_jwt_secret(), user_id, "test@example.com")
        .expect("Failed to mint test JWT")
}

/// Sets up a TestServer with a default Authorization header backed by a real
/// registered user. Use for tests touching handlers that record FK references
/// to the auth user (task_history, saved_views).
#[allow(dead_code)]
pub async fn authed_server() -> TestServer {
    let mut server = TestServer::new(setup_test_app().await);
    let token = auth_token(&server).await;
    server.add_header(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    server
}

/// Sets up a TestServer with a default Authorization header backed by a minted
/// token (random user_id, no DB row). Use when the handler under test does
/// not need the caller to exist in `users`.
#[allow(dead_code)]
pub async fn fake_authed_server() -> TestServer {
    let mut server = TestServer::new(setup_test_app().await);
    let token = mint_token(Uuid::new_v4());
    server.add_header(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    server
}
