//! Cache invalidation, run against a real Redis (see `setup_cached_test_app`).
//! Each test warms the cached reads, makes a write, and checks that the next
//! reads see it instead of a stale cached copy.

mod common;

use axum::http::{HeaderValue, StatusCode, header};
use axum_test::TestServer;
use serde_json::{Value, json};

async fn setup() -> TestServer {
    let mut server = TestServer::new(common::setup_cached_test_app().await);
    let token = common::auth_token(&server).await;
    server.add_header(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    server
}

async fn create(server: &TestServer, path: &str, body: Value) -> Value {
    let response = server.post(path).json(&body).await;
    response.assert_status(StatusCode::CREATED);
    response.json()
}

async fn get(server: &TestServer, path: &str) -> Value {
    let response = server.get(path).await;
    response.assert_status_ok();
    response.json()
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect()
}

struct Fixture {
    board: String,
    column_a: String,
    column_b: String,
    project_a: String,
    project_b: String,
    user_a: String,
    user_b: String,
}

async fn fixture(server: &TestServer) -> Fixture {
    let board = create(server, "/boards", json!({"name": "Board"})).await;
    let board = board["id"].as_str().unwrap().to_string();
    let columns = format!("/boards/{board}/columns");
    let column_a = create(server, &columns, json!({"name": "A", "position": 0})).await;
    let column_b = create(server, &columns, json!({"name": "B", "position": 1})).await;
    let project_a = create(server, "/projects", json!({"name": "PA"})).await;
    let project_b = create(server, "/projects", json!({"name": "PB"})).await;
    let user_a = common::register_user(server, "UA", "ua@example.com").await;
    let user_b = common::register_user(server, "UB", "ub@example.com").await;
    let id = |v: &Value| v["id"].as_str().unwrap().to_string();
    Fixture {
        column_a: id(&column_a),
        column_b: id(&column_b),
        project_a: id(&project_a),
        project_b: id(&project_b),
        user_a: id(&user_a),
        user_b: id(&user_b),
        board,
    }
}

impl Fixture {
    fn column_tasks(&self, column: &str) -> String {
        format!("/boards/{}/columns/{column}/tasks", self.board)
    }

    /// Reads every task list once so they are all cached.
    async fn warm(&self, server: &TestServer) {
        get(server, "/tasks").await;
        get(server, &self.column_tasks(&self.column_a)).await;
        get(server, &self.column_tasks(&self.column_b)).await;
        get(server, &format!("/projects/{}/tasks", self.project_a)).await;
        get(server, &format!("/projects/{}/tasks", self.project_b)).await;
        get(server, &format!("/users/{}/tasks", self.user_a)).await;
        get(server, &format!("/users/{}/tasks", self.user_b)).await;
    }

    async fn create_task(&self, server: &TestServer) -> String {
        let task = create(
            server,
            "/tasks",
            json!({
                "title": "Task",
                "column_id": self.column_a,
                "project_id": self.project_a,
                "assigned_to": self.user_a,
            }),
        )
        .await;
        task["id"].as_str().unwrap().to_string()
    }
}

#[tokio::test]
async fn created_task_appears_in_every_cached_list() {
    let server = setup().await;
    let f = fixture(&server).await;
    f.warm(&server).await;

    let task = f.create_task(&server).await;

    assert_eq!(ids(&get(&server, "/tasks").await), [task.as_str()]);
    assert_eq!(
        ids(&get(&server, &f.column_tasks(&f.column_a)).await),
        [task.as_str()]
    );
    let project_tasks = get(&server, &format!("/projects/{}/tasks", f.project_a)).await;
    assert_eq!(ids(&project_tasks), [task.as_str()]);
    let user_tasks = get(&server, &format!("/users/{}/tasks", f.user_a)).await;
    assert_eq!(ids(&user_tasks), [task.as_str()]);
}

#[tokio::test]
async fn updated_task_leaves_old_lists_and_joins_new_ones() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/tasks/{task}")).await;
    f.warm(&server).await;

    server
        .put(&format!("/tasks/{task}"))
        .json(&json!({
            "title": "Renamed",
            "column_id": f.column_b,
            "project_id": f.project_b,
            "assigned_to": f.user_b,
        }))
        .await
        .assert_status_ok();

    assert_eq!(
        get(&server, &format!("/tasks/{task}")).await["title"],
        "Renamed"
    );
    assert_eq!(get(&server, "/tasks").await[0]["title"], "Renamed");
    for (old, new) in [
        (f.column_tasks(&f.column_a), f.column_tasks(&f.column_b)),
        (
            format!("/projects/{}/tasks", f.project_a),
            format!("/projects/{}/tasks", f.project_b),
        ),
        (
            format!("/users/{}/tasks", f.user_a),
            format!("/users/{}/tasks", f.user_b),
        ),
    ] {
        assert!(ids(&get(&server, &old).await).is_empty(), "{old} is stale");
        let new_list = get(&server, &new).await;
        assert_eq!(ids(&new_list), [task.as_str()], "{new} is stale");
        assert_eq!(new_list[0]["title"], "Renamed", "{new} is stale");
    }
}

#[tokio::test]
async fn moved_task_updates_column_and_other_lists() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/tasks/{task}")).await;
    f.warm(&server).await;

    server
        .put(&format!("/tasks/{task}/move"))
        .json(&json!({"column_id": f.column_b}))
        .await
        .assert_status_ok();

    assert!(ids(&get(&server, &f.column_tasks(&f.column_a)).await).is_empty());
    assert_eq!(
        ids(&get(&server, &f.column_tasks(&f.column_b)).await),
        [task.as_str()]
    );
    // Lists keyed by something else still embed the task's column_id.
    let project_tasks = get(&server, &format!("/projects/{}/tasks", f.project_a)).await;
    assert_eq!(project_tasks[0]["column_id"], f.column_b.as_str());
    let user_tasks = get(&server, &format!("/users/{}/tasks", f.user_a)).await;
    assert_eq!(user_tasks[0]["column_id"], f.column_b.as_str());
    assert_eq!(
        get(&server, &format!("/tasks/{task}")).await["column_id"],
        f.column_b.as_str()
    );
}

#[tokio::test]
async fn deleted_task_disappears_from_cached_lists() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/tasks/{task}")).await;
    f.warm(&server).await;

    server
        .delete(&format!("/tasks/{task}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    server
        .get(&format!("/tasks/{task}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    assert!(ids(&get(&server, "/tasks").await).is_empty());
    assert!(ids(&get(&server, &f.column_tasks(&f.column_a)).await).is_empty());
    assert!(ids(&get(&server, &format!("/projects/{}/tasks", f.project_a)).await).is_empty());
    assert!(ids(&get(&server, &format!("/users/{}/tasks", f.user_a)).await).is_empty());
}

#[tokio::test]
async fn deleting_a_column_clears_it_from_cached_tasks() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/tasks/{task}")).await;
    get(&server, &format!("/boards/{}/columns", f.board)).await;
    f.warm(&server).await;

    server
        .delete(&format!("/boards/{}/columns/{}", f.board, f.column_a))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    assert!(get(&server, &format!("/tasks/{task}")).await["column_id"].is_null());
    assert!(get(&server, "/tasks").await[0]["column_id"].is_null());
    let project_tasks = get(&server, &format!("/projects/{}/tasks", f.project_a)).await;
    assert!(project_tasks[0]["column_id"].is_null());
    let columns = get(&server, &format!("/boards/{}/columns", f.board)).await;
    assert_eq!(ids(&columns), [f.column_b.as_str()]);
}

#[tokio::test]
async fn deleting_a_board_clears_its_columns_and_their_tasks() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/tasks/{task}")).await;
    get(&server, &format!("/boards/{}", f.board)).await;
    get(
        &server,
        &format!("/boards/{}/columns/{}", f.board, f.column_a),
    )
    .await;
    f.warm(&server).await;

    server
        .delete(&format!("/boards/{}", f.board))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    server
        .get(&format!("/boards/{}", f.board))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    server
        .get(&format!("/boards/{}/columns/{}", f.board, f.column_a))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    assert!(get(&server, &format!("/tasks/{task}")).await["column_id"].is_null());
    let user_tasks = get(&server, &format!("/users/{}/tasks", f.user_a)).await;
    assert!(user_tasks[0]["column_id"].is_null());
}

#[tokio::test]
async fn deleting_a_project_clears_it_from_cached_tasks() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/tasks/{task}")).await;
    f.warm(&server).await;

    server
        .delete(&format!("/projects/{}", f.project_a))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    assert!(get(&server, &format!("/tasks/{task}")).await["project_id"].is_null());
    assert!(get(&server, "/tasks").await[0]["project_id"].is_null());
    let column_tasks = get(&server, &f.column_tasks(&f.column_a)).await;
    assert!(column_tasks[0]["project_id"].is_null());
}

#[tokio::test]
async fn deleting_a_user_clears_them_from_cached_tasks() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/tasks/{task}")).await;
    f.warm(&server).await;

    server
        .delete(&format!("/users/{}", f.user_a))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    assert!(get(&server, &format!("/tasks/{task}")).await["assigned_to"].is_null());
    assert!(get(&server, "/tasks").await[0]["assigned_to"].is_null());
    let column_tasks = get(&server, &f.column_tasks(&f.column_a)).await;
    assert!(column_tasks[0]["assigned_to"].is_null());
}

#[tokio::test]
async fn cache_hits_are_counted() {
    let server = setup().await;
    get(&server, "/boards").await;
    get(&server, "/boards").await;

    let metrics = server.get("/metrics").await.text();
    assert!(
        metrics
            .lines()
            .any(|l| l.starts_with("cache_lookups_total{")
                && l.contains(r#"key="boards:all""#)
                && l.contains(r#"result="hit""#)),
        "no cache hit recorded:\n{metrics}"
    );
}
