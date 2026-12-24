mod common;

use axum::http::{HeaderValue, StatusCode};
use axum_test::TestServer;
use serde_json::json;
use uuid::Uuid;

async fn setup() -> TestServer {
    let app = common::setup_test_app().await;
    TestServer::new(app)
}

fn bearer(token: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("Bearer {token}")).unwrap()
}

// ── Auth helpers ──────────────────────────────────────────────────────────────

async fn register(server: &TestServer) -> (String, Uuid) {
    let email = format!("user_{}@example.com", Uuid::new_v4());
    let body: serde_json::Value = server
        .post("/auth/register")
        .json(&json!({
            "name": "Test User",
            "email": email,
            "password": "password123"
        }))
        .await
        .json();
    let token = body["token"].as_str().unwrap().to_string();
    let user_id = body["user"]["id"].as_str().unwrap().parse().unwrap();
    (token, user_id)
}

// ── CRUD ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn create_saved_view_returns_201_with_body() {
    let server = setup().await;
    let (token, _) = register(&server).await;

    let response = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({
            "name": "Sprint 1",
            "filters": {}
        }))
        .await;

    response.assert_status(StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    assert_eq!(body["name"], "Sprint 1");
    assert_eq!(body["description"], "");
    assert!(body["id"].as_str().is_some());
    assert!(body["filters"].is_object());
}

#[tokio::test]
async fn list_saved_views_returns_200_scoped_to_user() {
    let server = setup().await;
    let (token1, _) = register(&server).await;
    let (token2, _) = register(&server).await;

    // user1 creates two saved_views
    for name in ["View A", "View B"] {
        server
            .post("/saved-views")
            .add_header(axum::http::header::AUTHORIZATION, bearer(&token1))
            .json(&json!({"name": name, "filters": {}}))
            .await;
    }
    // user2 creates one saved_view
    server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token2))
        .json(&json!({"name": "View C", "filters": {}}))
        .await;

    let response = server
        .get("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token1))
        .await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert_eq!(body.len(), 2);
}

#[tokio::test]
async fn get_saved_view_returns_200() {
    let server = setup().await;
    let (token, _) = register(&server).await;

    let created: serde_json::Value = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "My Saved View", "filters": {}}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .get(&format!("/saved-views/{id}"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["id"], id);
    assert_eq!(body["name"], "My Saved View");
}

#[tokio::test]
async fn get_saved_view_another_users_saved_view_returns_404() {
    let server = setup().await;
    let (token1, _) = register(&server).await;
    let (token2, _) = register(&server).await;

    let created: serde_json::Value = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token1))
        .json(&json!({"name": "Private Saved View", "filters": {}}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .get(&format!("/saved-views/{id}"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token2))
        .await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn update_saved_view_returns_200() {
    let server = setup().await;
    let (token, _) = register(&server).await;

    let created: serde_json::Value = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "Old Name", "filters": {}}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .put(&format!("/saved-views/{id}"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "New Name"}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["name"], "New Name");
}

#[tokio::test]
async fn delete_saved_view_returns_204() {
    let server = setup().await;
    let (token, _) = register(&server).await;

    let created: serde_json::Value = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "To Delete", "filters": {}}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    server
        .delete(&format!("/saved-views/{id}"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    // Verify it's gone
    server
        .get(&format!("/saved-views/{id}"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

// ── Filter execution ──────────────────────────────────────────────────────────

#[tokio::test]
async fn execute_saved_view_returns_matching_tasks() {
    let server = setup().await;
    let (token, user_id) = register(&server).await;
    let project: serde_json::Value = server
        .post("/projects")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "P", "prefix": "PP"}))
        .await
        .json();

    // Create a task authored by this user via the API (sets author from JWT)
    server
        .post("/tasks")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"title": "My task", "project_id": project["id"]}))
        .await
        .assert_status(StatusCode::CREATED);

    // Create a second task with no author (direct creation won't work through
    // a different user without a separate account, so just create another)
    server
        .post("/tasks")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"title": "Also mine", "project_id": project["id"]}))
        .await;

    // Saved View filtering by author = current user
    let saved_view: serde_json::Value = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({
            "name": "My tasks",
            "filters": {
                "author": [user_id]
            }
        }))
        .await
        .json();
    let saved_view_id = saved_view["id"].as_str().unwrap();

    let response = server
        .get(&format!("/saved-views/{saved_view_id}/tasks"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .await;

    response.assert_status_ok();
    let tasks: Vec<serde_json::Value> = response.json();
    assert_eq!(tasks.len(), 2);
    assert!(tasks.iter().all(|t| t["author"] == user_id.to_string()));
}

#[tokio::test]
async fn execute_saved_view_empty_filters_returns_all_tasks() {
    let server = setup().await;
    let (token, _) = register(&server).await;
    let project: serde_json::Value = server
        .post("/projects")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "P", "prefix": "PP"}))
        .await
        .json();

    for title in ["T1", "T2", "T3"] {
        server
            .post("/tasks")
            .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
            .json(&json!({"title": title, "project_id": project["id"]}))
            .await;
    }

    let saved_view: serde_json::Value = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "Everything", "filters": {}}))
        .await
        .json();
    let saved_view_id = saved_view["id"].as_str().unwrap();

    let tasks: Vec<serde_json::Value> = server
        .get(&format!("/saved-views/{saved_view_id}/tasks"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .await
        .json();

    assert_eq!(tasks.len(), 3);
}

// ── Auth enforcement ──────────────────────────────────────────────────────────

#[tokio::test]
async fn saved_views_endpoints_require_auth() {
    let server = setup().await;

    server
        .get("/saved-views")
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    server
        .post("/saved-views")
        .json(&json!({"name": "x", "filters": {}}))
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    let fake_id = Uuid::new_v4();
    server
        .get(&format!("/saved-views/{fake_id}"))
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    server
        .get(&format!("/saved-views/{fake_id}/tasks"))
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
}

// ── TUL-024: the estimate Filter ─────────────────────────────────────────────

/// Saves a View with this estimate Filter, Executes it and returns the titles
/// of the matching Tasks, sorted.
async fn titles_matching_estimate(
    server: &TestServer,
    token: &str,
    estimate: serde_json::Value,
) -> Vec<String> {
    let response = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(token))
        .json(&json!({"name": "By estimate", "filters": {"estimate": estimate}}))
        .await;
    response.assert_status(StatusCode::CREATED);
    let saved_view: serde_json::Value = response.json();
    assert_eq!(saved_view["filters"]["estimate"], estimate);

    let id = saved_view["id"].as_str().unwrap();
    let tasks: Vec<serde_json::Value> = server
        .get(&format!("/saved-views/{id}/tasks"))
        .add_header(axum::http::header::AUTHORIZATION, bearer(token))
        .await
        .json();
    let mut titles: Vec<String> = tasks
        .iter()
        .map(|task| task["title"].as_str().unwrap().to_string())
        .collect();
    titles.sort();
    titles
}

#[tokio::test]
async fn execute_saved_view_filters_by_estimate() {
    let server = setup().await;
    let (token, _) = register(&server).await;
    let project: serde_json::Value = server
        .post("/projects")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "Sizes", "prefix": "SIZE"}))
        .await
        .json();
    for (title, estimate) in [
        ("large", json!(13)),
        ("medium", json!(5)),
        ("small", json!(0.1)),
        ("unknown", json!(null)),
    ] {
        server
            .post("/tasks")
            .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
            .json(&json!({"project_id": project["id"], "title": title, "estimate": estimate}))
            .await
            .assert_status(StatusCode::CREATED);
    }

    for (estimate, expected) in [
        (json!([5]), vec!["medium"]),
        (json!([0.1, 13]), vec!["large", "small"]),
        (json!([8]), vec![]),
        (json!([null]), vec!["unknown"]),
        (json!([0.1, null]), vec!["small", "unknown"]),
        (json!([]), vec!["large", "medium", "small", "unknown"]),
        (json!(null), vec!["large", "medium", "small", "unknown"]),
    ] {
        let titles = titles_matching_estimate(&server, &token, estimate.clone()).await;
        assert_eq!(titles, expected, "{estimate}");
    }
}

#[tokio::test]
async fn a_saved_view_refuses_an_invalid_estimate() {
    let server = setup().await;
    let (token, _) = register(&server).await;
    let created: serde_json::Value = server
        .post("/saved-views")
        .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
        .json(&json!({"name": "V", "filters": {}}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();
    let body = json!({"name": "V", "filters": {"estimate": [3, -1]}});

    let responses = [
        server
            .post("/saved-views")
            .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
            .json(&body)
            .await,
        server
            .put(&format!("/saved-views/{id}"))
            .add_header(axum::http::header::AUTHORIZATION, bearer(&token))
            .json(&body)
            .await,
    ];

    for response in responses {
        response.assert_status(StatusCode::BAD_REQUEST);
        assert_eq!(
            response.json::<serde_json::Value>()["error"],
            "estimate must be a number, 0 or more"
        );
    }
}
