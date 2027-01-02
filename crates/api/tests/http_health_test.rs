//! `/livez` says the server process is up without touching the database, so
//! uptime monitors can call it often without keeping Neon awake (TUL-005).
//! `/health` also checks the database. `/version` names the release and commit
//! the server was built from, which the deploy workflows check (TUL-058).

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use axum_test::TestServer;
use sqlx::postgres::PgPoolOptions;

/// An app whose pool points at a database that doesn't exist. The pool is
/// lazy, so building the app works, and any handler that queries fails.
fn app_without_database() -> TestServer {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy("postgres://nobody:nothing@127.0.0.1:1/missing")
        .expect("lazy pool");
    let auth_config = api::AuthConfig {
        jwt_secret: common::test_jwt_secret(),
        secure_cookies: true,
        registration_open: true,
    };
    let app = api::build_app(
        pool,
        None,
        common::prometheus_handle(),
        auth_config,
        api::ExposedEndpoints::default(),
    );
    TestServer::new(app)
}

#[tokio::test]
async fn livez_answers_without_the_database() {
    let server = app_without_database();

    let response = server.get("/livez").await;

    response.assert_status_ok();
    response.assert_text("ok");
}

/// No Session and no database. Test builds aren't told what they
/// were built from; the Dockerfile passes it in for deploys.
#[tokio::test]
async fn version_answers_without_a_session_or_the_database() {
    let server = app_without_database();

    let response = server.get("/version").await;

    response.assert_status_ok();
    response.assert_json(&serde_json::json!({ "release": null, "commit": null }));
}

#[tokio::test]
async fn health_reports_an_unreachable_database() {
    let server = app_without_database();

    let response = server.get("/health").await;

    response.assert_status(StatusCode::SERVICE_UNAVAILABLE);
    response.assert_text("database unreachable");
}

#[tokio::test]
async fn health_and_livez_are_public() {
    let server = TestServer::new(common::setup_test_app().await);

    server.get("/health").await.assert_status_ok();
    server.get("/livez").await.assert_status_ok();
}
