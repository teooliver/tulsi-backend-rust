mod common;

use axum::http::StatusCode;
use axum_test::TestServer;
use serde_json::json;
use uuid::Uuid;

async fn setup() -> TestServer {
    common::fake_authed_server().await
}

#[tokio::test]
async fn create_project_returns_201_with_body() {
    let server = setup().await;

    let response = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "My Project"}))
        .await;

    response.assert_status(StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    assert_eq!(body["name"], "My Project");
    assert_eq!(body["description"], "");
    assert!(body["id"].as_str().is_some());
}

#[tokio::test]
async fn create_project_with_description() {
    let server = setup().await;

    let response = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Project", "description": "Details here"}))
        .await;

    response.assert_status(StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    assert_eq!(body["description"], "Details here");
}

#[tokio::test]
async fn list_projects_returns_200_with_empty_array() {
    let server = setup().await;

    let response = server.get("/projects").await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert!(body.is_empty());
}

#[tokio::test]
async fn list_projects_returns_created_projects() {
    let server = setup().await;

    server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Project 1"}))
        .await;
    server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Project 2"}))
        .await;

    let response = server.get("/projects").await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert_eq!(body.len(), 2);
}

#[tokio::test]
async fn get_project_by_id_returns_200() {
    let server = setup().await;

    let created: serde_json::Value = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Find me"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server.get(&format!("/projects/{id}")).await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["name"], "Find me");
}

#[tokio::test]
async fn get_project_not_found_returns_404() {
    let server = setup().await;
    let id = Uuid::new_v4();

    let response = server.get(&format!("/projects/{id}")).await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_project_invalid_uuid_returns_400() {
    let server = setup().await;

    let response = server.get("/projects/not-a-uuid").await;

    response.assert_status(StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn update_project_returns_200() {
    let server = setup().await;

    let created: serde_json::Value = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Original"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .put(&format!("/projects/{id}"))
        .json(&json!({"name": "Updated"}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["name"], "Updated");
}

#[tokio::test]
async fn update_project_partial_fields() {
    let server = setup().await;

    let created: serde_json::Value = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Project", "description": "Keep me"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .put(&format!("/projects/{id}"))
        .json(&json!({"name": "New Name"}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["name"], "New Name");
    assert_eq!(body["description"], "Keep me");
}

#[tokio::test]
async fn update_project_not_found_returns_404() {
    let server = setup().await;
    let id = Uuid::new_v4();

    let response = server
        .put(&format!("/projects/{id}"))
        .json(&json!({"name": "Nope"}))
        .await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_project_returns_204() {
    let server = setup().await;

    let created: serde_json::Value = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Delete me"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server.delete(&format!("/projects/{id}")).await;

    response.assert_status(StatusCode::NO_CONTENT);

    server
        .get(&format!("/projects/{id}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_project_not_found_returns_404() {
    let server = setup().await;
    let id = Uuid::new_v4();

    let response = server.delete(&format!("/projects/{id}")).await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn create_project_missing_name_returns_422() {
    let server = setup().await;

    let response = server.post("/projects").json(&json!({})).await;

    response.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn list_project_tasks_returns_empty_for_new_project() {
    let server = setup().await;

    let project: serde_json::Value = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Project"}))
        .await
        .json();
    let project_id = project["id"].as_str().unwrap();

    let response = server.get(&format!("/projects/{project_id}/tasks")).await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert!(body.is_empty());
}

#[tokio::test]
async fn list_project_tasks_not_found_returns_404() {
    let server = setup().await;
    let id = Uuid::new_v4();

    let response = server.get(&format!("/projects/{id}/tasks")).await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn list_project_tasks_returns_assigned_tasks() {
    // Creating tasks needs a real user: the Author is a foreign key to users.
    let server = common::authed_server().await;

    let project: serde_json::Value = server
        .post("/projects")
        .json(&json!({"prefix": common::unique_prefix(), "name": "Project"}))
        .await
        .json();
    let project_id = project["id"].as_str().unwrap();

    server
        .post("/tasks")
        .json(&json!({"title": "Task in project", "project_id": project_id}))
        .await;
    // Create a task in another project
    let other_project_id = common::create_project(&server).await;
    server
        .post("/tasks")
        .json(&json!({"title": "Unrelated task", "project_id": other_project_id}))
        .await;

    let response = server.get(&format!("/projects/{project_id}/tasks")).await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert_eq!(body.len(), 1);
    assert_eq!(body[0]["title"], "Task in project");
}

#[tokio::test]
async fn list_project_tasks_gives_each_tasks_column_and_board() {
    let server = common::authed_server().await;
    let project_id = common::create_project(&server).await;
    let board: serde_json::Value = server
        .post("/boards")
        .json(&json!({"name": "Roadmap"}))
        .await
        .json();
    let board_id = board["id"].as_str().unwrap();
    let column: serde_json::Value = server
        .post(&format!("/boards/{board_id}/columns"))
        .json(&json!({"name": "In progress", "position": 0}))
        .await
        .json();
    server
        .post("/tasks")
        .json(&json!({
            "title": "On a Board",
            "project_id": project_id,
            "column_id": column["id"],
        }))
        .await
        .assert_status(StatusCode::CREATED);

    let response = server.get(&format!("/projects/{project_id}/tasks")).await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert_eq!(body.len(), 1);
    assert_eq!(body[0]["title"], "On a Board");
    assert_eq!(body[0]["column_id"], column["id"]);
    assert_eq!(body[0]["column_name"], "In progress");
    assert_eq!(body[0]["board_id"], board["id"]);
    assert_eq!(body[0]["board_name"], "Roadmap");
}

#[tokio::test]
async fn list_project_tasks_gives_null_column_and_board_for_a_task_in_no_column() {
    let server = common::authed_server().await;
    let project_id = common::create_project(&server).await;
    server
        .post("/tasks")
        .json(&json!({"title": "Not on a Board", "project_id": project_id}))
        .await
        .assert_status(StatusCode::CREATED);

    let response = server.get(&format!("/projects/{project_id}/tasks")).await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert_eq!(body.len(), 1);
    assert!(body[0]["column_id"].is_null());
    // Present and null, not left out, so clients can rely on the field.
    assert!(body[0].get("column_name").is_some_and(|v| v.is_null()));
    assert!(body[0].get("board_id").is_some_and(|v| v.is_null()));
    assert!(body[0].get("board_name").is_some_and(|v| v.is_null()));
}

// ── Prefixes ─────────────────────────────────────────────────────────────────

#[tokio::test]
async fn create_project_returns_prefix() {
    let server = setup().await;

    let response = server
        .post("/projects")
        .json(&json!({"name": "Website", "prefix": "WEB"}))
        .await;

    response.assert_status(StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    assert_eq!(body["prefix"], "WEB");
}

#[tokio::test]
async fn create_project_without_prefix_returns_422() {
    let server = setup().await;

    let response = server
        .post("/projects")
        .json(&json!({"name": "Website"}))
        .await;

    response.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn create_project_with_invalid_prefix_returns_422() {
    let server = setup().await;

    for prefix in ["W", "web", "TOOLONG", "1AB", "W-B", "TUL"] {
        let response = server
            .post("/projects")
            .json(&json!({"name": "Website", "prefix": prefix}))
            .await;
        response.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[tokio::test]
async fn create_project_with_taken_prefix_returns_409() {
    let server = setup().await;
    server
        .post("/projects")
        .json(&json!({"name": "Website", "prefix": "WEB"}))
        .await
        .assert_status(StatusCode::CREATED);

    let response = server
        .post("/projects")
        .json(&json!({"name": "Web app", "prefix": "WEB"}))
        .await;

    response.assert_status(StatusCode::CONFLICT);
}

async fn website(server: &TestServer) -> String {
    let project: serde_json::Value = server
        .post("/projects")
        .json(&json!({"name": "Website", "prefix": "WEBS"}))
        .await
        .json();
    project["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn update_project_prefix_while_it_has_no_tasks() {
    let server = setup().await;
    let id = website(&server).await;

    let response = server
        .put(&format!("/projects/{id}"))
        .json(&json!({"name": "Site", "prefix": "WEB"}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["name"], "Site");
    assert_eq!(body["prefix"], "WEB");
}

#[tokio::test]
async fn update_project_prefix_with_tasks_returns_409() {
    // Creating a Task needs a real user (the Author).
    let server = common::authed_server().await;
    let id = website(&server).await;
    server
        .post("/tasks")
        .json(&json!({"title": "First", "project_id": id}))
        .await
        .assert_status(StatusCode::CREATED);

    let response = server
        .put(&format!("/projects/{id}"))
        .json(&json!({"prefix": "WEB"}))
        .await;

    response.assert_status(StatusCode::CONFLICT);
    let project: serde_json::Value = server.get(&format!("/projects/{id}")).await.json();
    assert_eq!(project["prefix"], "WEBS");
}

#[tokio::test]
async fn update_project_with_invalid_prefix_returns_422() {
    let server = setup().await;
    let id = website(&server).await;

    for prefix in ["w", "TUL", "TOOLONG"] {
        server
            .put(&format!("/projects/{id}"))
            .json(&json!({"prefix": prefix}))
            .await
            .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[tokio::test]
async fn update_project_with_taken_prefix_returns_409() {
    let server = setup().await;
    let id = website(&server).await;
    server
        .post("/projects")
        .json(&json!({"name": "Web app", "prefix": "WEB"}))
        .await
        .assert_status(StatusCode::CREATED);

    let response = server
        .put(&format!("/projects/{id}"))
        .json(&json!({"prefix": "WEB"}))
        .await;

    response.assert_status(StatusCode::CONFLICT);
}
