//! Task Positions within a Column (TUL-002): `GET …/columns/{id}/tasks`
//! returns Tasks in Position order, and `PUT /tasks/{id}/move` with an
//! optional `before_task_id` reorders a Column or Moves a Task to a Position.

mod common;

use axum::http::StatusCode;
use axum_test::{TestResponse, TestServer};
use serde_json::{Value, json};
use uuid::Uuid;

struct Board {
    server: TestServer,
    id: String,
    project: String,
    todo: String,
    done: String,
}

async fn setup() -> Board {
    let server = common::authed_server().await;
    let project = common::create_project(&server).await;
    let board: Value = server
        .post("/boards")
        .json(&json!({"name": "B"}))
        .await
        .json();
    let id = board["id"].as_str().unwrap().to_string();
    let mut columns = Vec::new();
    for (position, name) in ["To Do", "Done"].iter().enumerate() {
        let column: Value = server
            .post(&format!("/boards/{id}/columns"))
            .json(&json!({"name": name, "position": position}))
            .await
            .json();
        columns.push(column["id"].as_str().unwrap().to_string());
    }
    let [todo, done] = columns.try_into().unwrap();
    Board {
        server,
        id,
        project,
        todo,
        done,
    }
}

impl Board {
    /// Creates a Task in `column` and returns its id.
    async fn add(&self, column: &str, title: &str) -> String {
        let response = self
            .server
            .post("/tasks")
            .json(&json!({"project_id": self.project, "title": title, "column_id": column}))
            .await;
        response.assert_status(StatusCode::CREATED);
        response.json::<Value>()["id"].as_str().unwrap().to_string()
    }

    /// Titles of the Tasks in `column`, top to bottom.
    async fn titles(&self, column: &str) -> Vec<String> {
        let tasks: Vec<Value> = self
            .server
            .get(&format!("/boards/{}/columns/{column}/tasks", self.id))
            .await
            .json();
        tasks
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_string())
            .collect()
    }

    async fn move_task(&self, task: &str, column: &str, before: Option<&str>) -> TestResponse {
        let mut body = json!({"column_id": column});
        if let Some(before) = before {
            body["before_task_id"] = json!(before);
        }
        self.server
            .put(&format!("/tasks/{task}/move"))
            .json(&body)
            .await
    }

    async fn history_len(&self, task: &str) -> usize {
        let history: Vec<Value> = self
            .server
            .get(&format!("/tasks/{task}/history"))
            .await
            .json();
        history.len()
    }
}

#[tokio::test]
async fn new_tasks_go_to_the_bottom() {
    let b = setup().await;
    for title in ["A", "B", "C"] {
        b.add(&b.todo, title).await;
    }
    assert_eq!(b.titles(&b.todo).await, ["A", "B", "C"]);
}

#[tokio::test]
async fn reorder_up_within_a_column() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    b.add(&b.todo, "B").await;
    b.add(&b.todo, "C").await;
    let d = b.add(&b.todo, "D").await;

    b.move_task(&d, &b.todo, Some(&a)).await.assert_status_ok();

    assert_eq!(b.titles(&b.todo).await, ["D", "A", "B", "C"]);
}

#[tokio::test]
async fn reorder_down_within_a_column() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    b.add(&b.todo, "B").await;
    let c = b.add(&b.todo, "C").await;
    b.add(&b.todo, "D").await;

    // Just above C: A drops below B.
    b.move_task(&a, &b.todo, Some(&c)).await.assert_status_ok();
    assert_eq!(b.titles(&b.todo).await, ["B", "A", "C", "D"]);

    // No `before_task_id`: to the bottom.
    b.move_task(&a, &b.todo, None).await.assert_status_ok();
    assert_eq!(b.titles(&b.todo).await, ["B", "C", "D", "A"]);
}

#[tokio::test]
async fn reorder_is_not_a_move_and_is_not_recorded() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    let z = b.add(&b.todo, "Z").await;
    let before: Value = b.server.get(&format!("/tasks/{z}")).await.json();
    let history_before = b.history_len(&z).await;

    let response = b.move_task(&z, &b.todo, Some(&a)).await;

    response.assert_status_ok();
    let task: Value = response.json();
    assert_eq!(task["column_id"], b.todo.as_str());
    assert_eq!(task["updated_at"], before["updated_at"]);
    assert_eq!(b.history_len(&z).await, history_before);
}

#[tokio::test]
async fn move_to_another_column_at_a_position() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    b.add(&b.todo, "B").await;
    let x = b.add(&b.done, "X").await;
    b.add(&b.done, "Y").await;
    let history_before = b.history_len(&a).await;

    b.move_task(&a, &b.done, Some(&x)).await.assert_status_ok();

    assert_eq!(b.titles(&b.done).await, ["A", "X", "Y"]);
    assert_eq!(b.titles(&b.todo).await, ["B"]);
    assert_eq!(b.history_len(&a).await, history_before + 1);
}

#[tokio::test]
async fn move_to_another_column_without_a_position_goes_to_the_bottom() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    b.add(&b.todo, "B").await;
    b.add(&b.done, "X").await;

    b.move_task(&a, &b.done, None).await.assert_status_ok();

    assert_eq!(b.titles(&b.done).await, ["X", "A"]);
    // B closed the gap, so a Task added after it still lands below it.
    b.add(&b.todo, "C").await;
    assert_eq!(b.titles(&b.todo).await, ["B", "C"]);
}

#[tokio::test]
async fn deleting_a_task_keeps_the_others_in_order() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    let b_task = b.add(&b.todo, "B").await;
    b.add(&b.todo, "C").await;
    let d = b.add(&b.todo, "D").await;
    b.move_task(&d, &b.todo, Some(&a)).await.assert_status_ok();

    b.server
        .delete(&format!("/tasks/{b_task}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    assert_eq!(b.titles(&b.todo).await, ["D", "A", "C"]);
    // Reorders and adds still work around the removed Task.
    b.add(&b.todo, "E").await;
    b.move_task(&a, &b.todo, None).await.assert_status_ok();
    assert_eq!(b.titles(&b.todo).await, ["D", "C", "E", "A"]);
}

#[tokio::test]
async fn changing_column_through_task_update_goes_to_the_bottom() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    b.add(&b.todo, "B").await;
    b.add(&b.done, "X").await;

    b.server
        .put(&format!("/tasks/{a}"))
        .json(&json!({"column_id": b.done}))
        .await
        .assert_status_ok();

    assert_eq!(b.titles(&b.done).await, ["X", "A"]);
    assert_eq!(b.titles(&b.todo).await, ["B"]);
}

#[tokio::test]
async fn tasks_of_a_deleted_column_can_be_placed_again() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    b.add(&b.done, "X").await;

    b.server
        .delete(&format!("/boards/{}/columns/{}", b.id, b.todo))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    b.move_task(&a, &b.done, None).await.assert_status_ok();
    assert_eq!(b.titles(&b.done).await, ["X", "A"]);
}

#[tokio::test]
async fn before_task_in_another_column_is_a_conflict() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    b.add(&b.todo, "B").await;
    let x = b.add(&b.done, "X").await;

    b.move_task(&a, &b.todo, Some(&x))
        .await
        .assert_status(StatusCode::CONFLICT);
    assert_eq!(b.titles(&b.todo).await, ["A", "B"]);
}

#[tokio::test]
async fn deleted_before_task_is_a_conflict() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;
    let gone = b.add(&b.todo, "Gone").await;
    b.server.delete(&format!("/tasks/{gone}")).await;

    b.move_task(&a, &b.todo, Some(&gone))
        .await
        .assert_status(StatusCode::CONFLICT);
}

#[tokio::test]
async fn before_task_cannot_be_the_moved_task() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;

    b.move_task(&a, &b.todo, Some(&a))
        .await
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn move_to_unknown_column_is_not_found() {
    let b = setup().await;
    let a = b.add(&b.todo, "A").await;

    b.move_task(&a, &Uuid::new_v4().to_string(), None)
        .await
        .assert_status(StatusCode::NOT_FOUND);
    assert_eq!(b.titles(&b.todo).await, ["A"]);
}
