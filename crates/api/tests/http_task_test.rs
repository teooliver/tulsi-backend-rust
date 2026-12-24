mod common;

use axum::http::StatusCode;
use axum_test::TestServer;
use serde_json::json;
use uuid::Uuid;

async fn setup() -> TestServer {
    common::authed_server().await
}

#[tokio::test]
async fn create_task_returns_201_with_body() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let response = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "My task"}))
        .await;

    response.assert_status(StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    assert_eq!(body["title"], "My task");
    assert_eq!(body["description"], "");
    assert!(body["id"].as_str().is_some());
    assert!(body["created_at"].as_str().is_some());
}

#[tokio::test]
async fn create_task_with_all_fields() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let response = server
        .post("/tasks")
        .json(&json!({"project_id": project_id,
            "title": "Full task",
            "description": "A detailed description"
        }))
        .await;

    response.assert_status(StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    assert_eq!(body["title"], "Full task");
    assert_eq!(body["description"], "A detailed description");
}

#[tokio::test]
async fn list_tasks_returns_200_with_empty_array() {
    let server = setup().await;

    let response = server.get("/tasks").await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert!(body.is_empty());
}

#[tokio::test]
async fn list_tasks_returns_created_tasks() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Task 1"}))
        .await;
    server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Task 2"}))
        .await;

    let response = server.get("/tasks").await;

    response.assert_status_ok();
    let body: Vec<serde_json::Value> = response.json();
    assert_eq!(body.len(), 2);
}

#[tokio::test]
async fn get_task_by_id_returns_200() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Find me"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server.get(&format!("/tasks/{id}")).await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["title"], "Find me");
    assert_eq!(body["id"], id);
}

#[tokio::test]
async fn get_task_not_found_returns_404() {
    let server = setup().await;
    let id = Uuid::new_v4();

    let response = server.get(&format!("/tasks/{id}")).await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_task_invalid_uuid_returns_400() {
    let server = setup().await;

    let response = server.get("/tasks/not-a-uuid").await;

    response.assert_status(StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn update_task_returns_200() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Original"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "Updated"}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["title"], "Updated");
}

#[tokio::test]
async fn update_task_partial_fields() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Original", "description": "Keep me"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "Changed"}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["title"], "Changed");
    assert_eq!(body["description"], "Keep me");
}

#[tokio::test]
async fn update_task_not_found_returns_404() {
    let server = setup().await;
    let id = Uuid::new_v4();

    let response = server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "Nope"}))
        .await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_task_returns_204() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Delete me"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server.delete(&format!("/tasks/{id}")).await;

    response.assert_status(StatusCode::NO_CONTENT);

    // Verify it's gone
    server
        .get(&format!("/tasks/{id}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_task_not_found_returns_404() {
    let server = setup().await;
    let id = Uuid::new_v4();

    let response = server.delete(&format!("/tasks/{id}")).await;

    response.assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn create_task_missing_title_returns_422() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let response = server
        .post("/tasks")
        .json(&json!({"project_id": project_id}))
        .await;

    response.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn create_task_invalid_json_returns_422() {
    let server = setup().await;

    let response = server
        .post("/tasks")
        .content_type("application/json")
        .bytes("not valid json".into())
        .await;

    // Axum returns 400 for malformed JSON
    response.assert_status(StatusCode::BAD_REQUEST);
}

async fn current_user_id(server: &TestServer) -> String {
    let me: serde_json::Value = server.get("/auth/me").await.json();
    me["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn create_task_sets_author_to_current_user() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;
    let me = current_user_id(&server).await;

    // A client-supplied author is ignored.
    let response = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "My task", "author": Uuid::new_v4()}))
        .await;

    response.assert_status(StatusCode::CREATED);
    let body: serde_json::Value = response.json();
    assert_eq!(body["author"], me);
}

#[tokio::test]
async fn update_task_cannot_change_author() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;
    let me = current_user_id(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "My task"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "Renamed", "author": Uuid::new_v4()}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["title"], "Renamed");
    assert_eq!(body["author"], me);
}

/// Creates a Task from `body` (in a new Project unless it names one) and
/// deletes it.
async fn create_and_delete_task(server: &TestServer, mut body: serde_json::Value) -> String {
    if body.get("project_id").is_none() {
        body["project_id"] = json!(common::create_project(server).await);
    }
    let created: serde_json::Value = server.post("/tasks").json(&body).await.json();
    let id = created["id"].as_str().unwrap().to_string();
    server
        .delete(&format!("/tasks/{id}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    id
}

#[tokio::test]
async fn deleted_task_is_not_found_and_cannot_change() {
    let server = setup().await;
    let id = create_and_delete_task(&server, json!({"title": "Gone"})).await;

    server
        .get(&format!("/tasks/{id}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "Back"}))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    server
        .delete(&format!("/tasks/{id}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);

    let tasks: Vec<serde_json::Value> = server.get("/tasks").await.json();
    assert!(tasks.is_empty());
}

#[tokio::test]
async fn deleted_task_disappears_from_every_list() {
    let server = setup().await;
    let me = current_user_id(&server).await;

    let board: serde_json::Value = server
        .post("/boards")
        .json(&json!({"name": "B"}))
        .await
        .json();
    let board_id = board["id"].as_str().unwrap();
    let column: serde_json::Value = server
        .post(&format!("/boards/{board_id}/columns"))
        .json(&json!({"name": "To do"}))
        .await
        .json();
    let column_id = column["id"].as_str().unwrap();
    let project: serde_json::Value = server
        .post("/projects")
        .json(&json!({"name": "P", "prefix": "PP"}))
        .await
        .json();
    let project_id = project["id"].as_str().unwrap();
    let view: serde_json::Value = server
        .post("/saved-views")
        .json(&json!({"name": "All", "filters": {}}))
        .await
        .json();
    let view_id = view["id"].as_str().unwrap();

    create_and_delete_task(
        &server,
        json!({
            "title": "Gone",
            "column_id": column_id,
            "project_id": project_id,
            "assigned_to": me,
        }),
    )
    .await;

    for path in [
        format!("/boards/{board_id}/columns/{column_id}/tasks"),
        format!("/users/{me}/tasks"),
        format!("/saved-views/{view_id}/tasks"),
    ] {
        let response = server.get(&path).await;
        response.assert_status_ok();
        let tasks: Vec<serde_json::Value> = response.json();
        assert!(tasks.is_empty(), "{path} still lists the deleted task");
    }

    let response = server.get(&format!("/projects/{project_id}/tasks")).await;
    response.assert_status_ok();
    let page: serde_json::Value = response.json();
    assert_eq!(page, json!({"tasks": [], "total": 0}));
}

#[tokio::test]
async fn deleted_task_cannot_be_moved() {
    let server = setup().await;

    let board: serde_json::Value = server
        .post("/boards")
        .json(&json!({"name": "B"}))
        .await
        .json();
    let board_id = board["id"].as_str().unwrap();
    let column: serde_json::Value = server
        .post(&format!("/boards/{board_id}/columns"))
        .json(&json!({"name": "Done"}))
        .await
        .json();
    let id = create_and_delete_task(&server, json!({"title": "Gone"})).await;

    server
        .put(&format!("/tasks/{id}/move"))
        .json(&json!({"column_id": column["id"]}))
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deleted_task_keeps_its_history() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Before"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();
    server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "After"}))
        .await
        .assert_status_ok();
    server
        .delete(&format!("/tasks/{id}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    let response = server.get(&format!("/tasks/{id}/history")).await;
    response.assert_status_ok();
    let history: Vec<serde_json::Value> = response.json();
    assert!(history.iter().any(|e| e["event_type"] == "TitleChanged"
        && e["old_value"] == "Before"
        && e["new_value"] == "After"));
}

#[tokio::test]
async fn deleted_task_labels_are_hidden_and_frozen() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let label: serde_json::Value = server
        .post("/labels")
        .json(&json!({"name": "urgent"}))
        .await
        .json();
    let label_id = label["id"].as_str().unwrap();
    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "T"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();
    server
        .post(&format!("/tasks/{id}/labels/{label_id}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    server
        .delete(&format!("/tasks/{id}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    // Same as for a task that never existed: an empty list, and 404 on changes.
    let labels: Vec<serde_json::Value> = server.get(&format!("/tasks/{id}/labels")).await.json();
    assert!(labels.is_empty());
    server
        .post(&format!("/tasks/{id}/labels/{label_id}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    server
        .delete(&format!("/tasks/{id}/labels/{label_id}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn creating_a_task_records_task_created() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;
    let me = current_user_id(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "New"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let history: Vec<serde_json::Value> = server.get(&format!("/tasks/{id}/history")).await.json();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["event_type"], "TaskCreated");
    assert_eq!(history[0]["user_id"], me);
    assert!(history[0]["old_value"].is_null());
    assert_eq!(history[0]["new_value"], "New");
}

#[tokio::test]
async fn deleting_a_task_records_task_deleted() {
    let server = setup().await;
    let me = current_user_id(&server).await;
    let id = create_and_delete_task(&server, json!({"title": "Doomed"})).await;

    let history: Vec<serde_json::Value> = server.get(&format!("/tasks/{id}/history")).await.json();
    let deleted: Vec<_> = history
        .iter()
        .filter(|e| e["event_type"] == "TaskDeleted")
        .collect();
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0]["user_id"], me);
    assert_eq!(deleted[0]["old_value"], "Doomed");
    assert!(deleted[0]["new_value"].is_null());
}

#[tokio::test]
async fn history_can_be_filtered_by_task_created() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Before"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();
    server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "After"}))
        .await
        .assert_status_ok();

    let response = server
        .get(&format!("/tasks/{id}/history?event_type=TaskCreated"))
        .await;
    response.assert_status_ok();
    let history: Vec<serde_json::Value> = response.json();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["event_type"], "TaskCreated");
}

// ── Task References ──────────────────────────────────────────────────────────

async fn project_with_prefix(server: &TestServer, prefix: &str) -> String {
    let project: serde_json::Value = server
        .post("/projects")
        .json(&json!({"name": prefix, "prefix": prefix}))
        .await
        .json();
    project["id"].as_str().unwrap().to_string()
}

async fn create_in(server: &TestServer, project_id: &str, title: &str) -> serde_json::Value {
    let response = server
        .post("/tasks")
        .json(&json!({"title": title, "project_id": project_id}))
        .await;
    response.assert_status(StatusCode::CREATED);
    response.json()
}

#[tokio::test]
async fn created_tasks_get_counting_references_per_project() {
    let server = setup().await;
    let web = project_with_prefix(&server, "WEB").await;
    let api = project_with_prefix(&server, "API").await;

    let first = create_in(&server, &web, "One").await;
    let second = create_in(&server, &web, "Two").await;
    let other = create_in(&server, &api, "Other").await;

    assert_eq!(first["reference"], "WEB-1");
    assert_eq!(first["reference_number"], 1);
    assert_eq!(second["reference"], "WEB-2");
    assert_eq!(other["reference"], "API-1");
}

#[tokio::test]
async fn get_task_by_reference_returns_200() {
    let server = setup().await;
    let web = project_with_prefix(&server, "WEB").await;
    let task = create_in(&server, &web, "Find me").await;

    for reference in ["WEB-1", "web-1"] {
        let response = server
            .get(&format!("/tasks/by-reference/{reference}"))
            .await;
        response.assert_status_ok();
        let body: serde_json::Value = response.json();
        assert_eq!(body["id"], task["id"]);
    }
}

#[tokio::test]
async fn get_task_by_unknown_reference_returns_404() {
    let server = setup().await;

    for reference in ["WEB-1", "nonsense"] {
        server
            .get(&format!("/tasks/by-reference/{reference}"))
            .await
            .assert_status(StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn deleted_task_reference_is_not_found_and_not_reused() {
    let server = setup().await;
    let web = project_with_prefix(&server, "WEB").await;
    let doomed = create_in(&server, &web, "Doomed").await;
    server
        .delete(&format!("/tasks/{}", doomed["id"].as_str().unwrap()))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    server
        .get("/tasks/by-reference/WEB-1")
        .await
        .assert_status(StatusCode::NOT_FOUND);
    let next = create_in(&server, &web, "Next").await;
    assert_eq!(next["reference"], "WEB-2");
}

#[tokio::test]
async fn reference_survives_project_change_and_move() {
    let server = setup().await;
    let web = project_with_prefix(&server, "WEB").await;
    let api = project_with_prefix(&server, "API").await;
    let board: serde_json::Value = server
        .post("/boards")
        .json(&json!({"name": "B"}))
        .await
        .json();
    let column: serde_json::Value = server
        .post(&format!(
            "/boards/{}/columns",
            board["id"].as_str().unwrap()
        ))
        .json(&json!({"name": "Doing"}))
        .await
        .json();
    let task = create_in(&server, &web, "Wanderer").await;
    let id = task["id"].as_str().unwrap();

    server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"project_id": api}))
        .await
        .assert_status_ok();
    let moved: serde_json::Value = server
        .put(&format!("/tasks/{id}/move"))
        .json(&json!({"column_id": column["id"]}))
        .await
        .json();

    assert_eq!(moved["project_id"], api.as_str());
    assert_eq!(moved["reference"], "WEB-1");
    let found: serde_json::Value = server.get("/tasks/by-reference/WEB-1").await.json();
    assert_eq!(found["id"], id);
}

// ── TUL-030: three-state update fields ───────────────────────────────────────

/// Creates a Task assigned to the logged-in User and returns (task id, user id).
async fn create_assigned_task(server: &TestServer) -> (String, String) {
    let project_id = common::create_project(server).await;
    let me = current_user_id(server).await;
    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Assigned", "assigned_to": me}))
        .await
        .json();
    assert_eq!(created["assigned_to"], me.as_str());
    (created["id"].as_str().unwrap().to_string(), me)
}

#[tokio::test]
async fn update_task_with_assigned_to_null_removes_the_assignee() {
    let server = setup().await;
    let (id, _) = create_assigned_task(&server).await;

    let response = server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"assigned_to": null}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert!(body["assigned_to"].is_null());
    let fetched: serde_json::Value = server.get(&format!("/tasks/{id}")).await.json();
    assert!(fetched["assigned_to"].is_null());
}

#[tokio::test]
async fn update_task_without_assigned_to_keeps_the_assignee() {
    let server = setup().await;
    let (id, me) = create_assigned_task(&server).await;

    let response = server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"title": "Renamed"}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["assigned_to"], me.as_str());
}

#[tokio::test]
async fn update_task_with_a_user_id_sets_the_assignee() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;
    let other = common::register_user(
        &server,
        "Other",
        &format!("o_{}@example.com", Uuid::new_v4()),
    )
    .await;
    let other_id = other["id"].as_str().unwrap();
    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "T"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    let response = server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"assigned_to": other_id}))
        .await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["assigned_to"], other_id);
}

#[tokio::test]
async fn clearing_the_assignee_records_assignment_changed() {
    let server = setup().await;
    let (id, me) = create_assigned_task(&server).await;

    server
        .put(&format!("/tasks/{id}"))
        .json(&json!({"assigned_to": null}))
        .await
        .assert_status_ok();

    let history: Vec<serde_json::Value> = server
        .get(&format!("/tasks/{id}/history?event_type=AssignmentChanged"))
        .await
        .json();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["old_value"], me.as_str());
    assert!(history[0]["new_value"].is_null());
}

#[tokio::test]
async fn update_task_refuses_null_for_fields_that_cant_be_empty() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;
    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Keep"}))
        .await
        .json();
    let id = created["id"].as_str().unwrap();

    for field in ["title", "description", "project_id", "column_id"] {
        let response = server
            .put(&format!("/tasks/{id}"))
            .json(&json!({ field: null }))
            .await;

        response.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        let message = response.text();
        assert!(message.contains(field), "{field}: {message}");
    }

    let fetched: serde_json::Value = server.get(&format!("/tasks/{id}")).await.json();
    assert_eq!(fetched["title"], "Keep");
}

// ── TUL-024: estimates ───────────────────────────────────────────────────────

const INVALID_ESTIMATE: &str = "estimate must be a number, 0 or more";

/// Creates a Task with this estimate (`null` for none) and returns its id.
async fn create_estimated_task(server: &TestServer, estimate: serde_json::Value) -> String {
    let project_id = common::create_project(server).await;
    let response = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "Sized", "estimate": estimate}))
        .await;
    response.assert_status(StatusCode::CREATED);
    let created: serde_json::Value = response.json();
    assert_eq!(created["estimate"], estimate);
    created["id"].as_str().unwrap().to_string()
}

/// The (old, new) values of the Task's `EstimateChanged` events, newest first.
async fn estimate_changes(
    server: &TestServer,
    id: &str,
) -> Vec<(serde_json::Value, serde_json::Value)> {
    let history: Vec<serde_json::Value> = server
        .get(&format!("/tasks/{id}/history?event_type=EstimateChanged"))
        .await
        .json();
    history
        .into_iter()
        .map(|event| (event["old_value"].clone(), event["new_value"].clone()))
        .collect()
}

#[tokio::test]
async fn create_task_accepts_any_number_from_0() {
    let server = setup().await;

    for points in [
        json!(0),
        json!(0.1),
        json!(0.25),
        json!(1.5),
        json!(4),
        json!(250),
    ] {
        let id = create_estimated_task(&server, points.clone()).await;
        let fetched: serde_json::Value = server.get(&format!("/tasks/{id}")).await.json();
        assert_eq!(fetched["estimate"], points);
    }
}

#[tokio::test]
async fn create_task_without_an_estimate_has_none() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;

    let created: serde_json::Value = server
        .post("/tasks")
        .json(&json!({"project_id": project_id, "title": "T"}))
        .await
        .json();

    assert!(created["estimate"].is_null());
}

#[tokio::test]
async fn creating_a_task_with_an_estimate_records_only_task_created() {
    let server = setup().await;
    let id = create_estimated_task(&server, json!(5)).await;

    let history: Vec<serde_json::Value> = server.get(&format!("/tasks/{id}/history")).await.json();

    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["event_type"], "TaskCreated");
}

#[tokio::test]
async fn update_task_sets_changes_and_clears_the_estimate_and_records_each() {
    let server = setup().await;
    let id = create_estimated_task(&server, json!(null)).await;

    for estimate in [json!(3), json!(0.5), json!(null)] {
        let response = server
            .put(&format!("/tasks/{id}"))
            .json(&json!({"estimate": estimate}))
            .await;
        response.assert_status_ok();
        assert_eq!(response.json::<serde_json::Value>()["estimate"], estimate);
    }

    assert_eq!(
        estimate_changes(&server, &id).await,
        [
            (json!("0.5"), json!(null)),
            (json!("3"), json!("0.5")),
            (json!(null), json!("3")),
        ]
    );
}

#[tokio::test]
async fn update_task_without_an_estimate_or_with_the_same_one_records_nothing() {
    let server = setup().await;
    let id = create_estimated_task(&server, json!(8)).await;

    for body in [json!({"title": "Renamed"}), json!({"estimate": 8})] {
        let response = server.put(&format!("/tasks/{id}")).json(&body).await;
        response.assert_status_ok();
        assert_eq!(response.json::<serde_json::Value>()["estimate"], 8);
    }

    assert!(estimate_changes(&server, &id).await.is_empty());
}

#[tokio::test]
async fn an_invalid_estimate_is_refused_and_says_what_is_allowed() {
    let server = setup().await;
    let project_id = common::create_project(&server).await;
    let id = create_estimated_task(&server, json!(2)).await;

    for estimate in [json!(-1), json!(-0.1), json!("3")] {
        let created = server
            .post("/tasks")
            .json(&json!({"project_id": project_id, "title": "T", "estimate": estimate}))
            .await;
        let updated = server
            .put(&format!("/tasks/{id}"))
            .json(&json!({"title": "Changed", "estimate": estimate}))
            .await;

        for response in [created, updated] {
            assert_eq!(
                response.status_code(),
                StatusCode::BAD_REQUEST,
                "{estimate}"
            );
            let body: serde_json::Value = response.json();
            assert_eq!(body["error"], INVALID_ESTIMATE, "{estimate}");
        }
    }

    let fetched: serde_json::Value = server.get(&format!("/tasks/{id}")).await.json();
    assert_eq!(fetched["estimate"], 2);
    assert_eq!(fetched["title"], "Sized");
}
