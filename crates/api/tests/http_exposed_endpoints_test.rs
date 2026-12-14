//! `/metrics` and the API docs (`/swagger-ui`, `/api-docs/openapi.json`) are on
//! by default, for local development and the local Prometheus, and can be
//! turned off in production (`METRICS_ENABLED=false`, `API_DOCS_ENABLED=false`).
//! Turned off, they answer exactly like a path the server doesn't have: 401
//! without a token (unknown paths fall through to the `require_auth` group)
//! and 404 with one.

mod common;

use std::time::Duration;

use axum::http::{StatusCode, header};
use axum_test::TestServer;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

/// None of these routes touch the database, so the pool points nowhere.
fn app_exposing(exposed: api::ExposedEndpoints) -> TestServer {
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
        exposed,
    );
    TestServer::new(app)
}

/// `path` answers like `/no-such-path`, with and without a token.
async fn assert_absent(server: &TestServer, path: &str) {
    let unknown = server.get("/no-such-path").await.status_code();
    assert_eq!(
        server.get(path).await.status_code(),
        unknown,
        "{path} without a token"
    );
    assert_eq!(unknown, StatusCode::UNAUTHORIZED);

    let bearer = format!("Bearer {}", common::mint_token(Uuid::new_v4()));
    server
        .get(path)
        .add_header(header::AUTHORIZATION, bearer)
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn metrics_and_api_docs_are_exposed_by_default() {
    let server = app_exposing(api::ExposedEndpoints::default());

    server.get("/metrics").await.assert_status_ok();
    server
        .get("/api-docs/openapi.json")
        .await
        .assert_status_ok();
    server.get("/swagger-ui/").await.assert_status_ok();
}

#[tokio::test]
async fn metrics_can_be_turned_off() {
    let server = app_exposing(api::ExposedEndpoints {
        metrics: false,
        ..Default::default()
    });

    assert_absent(&server, "/metrics").await;
    server
        .get("/api-docs/openapi.json")
        .await
        .assert_status_ok();
}

#[tokio::test]
async fn api_docs_can_be_turned_off() {
    let server = app_exposing(api::ExposedEndpoints {
        api_docs: false,
        ..Default::default()
    });

    assert_absent(&server, "/swagger-ui/").await;
    assert_absent(&server, "/swagger-ui").await;
    assert_absent(&server, "/api-docs/openapi.json").await;
    server.get("/metrics").await.assert_status_ok();
}

#[tokio::test]
async fn livez_stays_up_with_everything_turned_off() {
    let server = app_exposing(api::ExposedEndpoints {
        metrics: false,
        api_docs: false,
    });

    server.get("/livez").await.assert_status_ok();
}
