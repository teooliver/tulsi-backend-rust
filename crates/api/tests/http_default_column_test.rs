//! A Board's Default Column (TUL-048): which Column it is after each change,
//! and what happens when the previous release has written to the database
//! (ADR 0008).

mod common;

use std::borrow::Cow;

use axum::http::StatusCode;
use axum_test::TestServer;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

async fn setup() -> (TestServer, PgPool) {
    let pool = common::setup_test_db().await;
    (server_on(pool.clone()), pool)
}

fn server_on(pool: PgPool) -> TestServer {
    let mut server = TestServer::new(common::test_app(pool, true));
    let token = common::mint_token(Uuid::new_v4());
    server.add_header("authorization", format!("Bearer {token}"));
    server
}

fn id(resource: &Value) -> Uuid {
    resource["id"].as_str().unwrap().parse().unwrap()
}

async fn create_board(server: &TestServer) -> Uuid {
    let response = server.post("/boards").json(&json!({"name": "Board"})).await;
    response.assert_status(StatusCode::CREATED);
    let board: Value = response.json();
    assert_eq!(board["default_column_id"], Value::Null);
    id(&board)
}

async fn create_column(server: &TestServer, board: Uuid, position: i32) -> Uuid {
    let response = server
        .post(&format!("/boards/{board}/columns"))
        .json(&json!({"name": "Column", "position": position}))
        .await;
    response.assert_status(StatusCode::CREATED);
    id(&response.json())
}

async fn set_position(server: &TestServer, board: Uuid, column: Uuid, position: i32) {
    server
        .put(&format!("/boards/{board}/columns/{column}"))
        .json(&json!({"position": position}))
        .await
        .assert_status_ok();
}

async fn delete_column(server: &TestServer, board: Uuid, column: Uuid) {
    server
        .delete(&format!("/boards/{board}/columns/{column}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

/// The default in `GET /boards/{id}`, which must match the one in `GET /boards`.
async fn default_column(server: &TestServer, board: Uuid) -> Option<Uuid> {
    let one: Value = server.get(&format!("/boards/{board}")).await.json();
    let all: Vec<Value> = server.get("/boards").await.json();
    let listed = all.iter().find(|b| id(b) == board).unwrap();
    // Indexing gives `null` for a missing field too, so check it's there.
    assert!(one.as_object().unwrap().contains_key("default_column_id"));
    assert_eq!(listed["default_column_id"], one["default_column_id"]);
    one["default_column_id"]
        .as_str()
        .map(|s| s.parse().unwrap())
}

/// What the database holds, without the fallback that reads apply.
async fn stored_default(pool: &PgPool, board: Uuid) -> Option<Uuid> {
    sqlx::query_scalar("SELECT default_column_id FROM boards WHERE id = $1")
        .bind(board)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_first_column_becomes_the_default_and_later_ones_dont() {
    let (server, pool) = setup().await;
    let board = create_board(&server).await;

    let first = create_column(&server, board, 5).await;
    assert_eq!(default_column(&server, board).await, Some(first));
    assert_eq!(stored_default(&pool, board).await, Some(first));

    create_column(&server, board, 9).await;
    create_column(&server, board, 0).await;
    assert_eq!(default_column(&server, board).await, Some(first));
}

#[tokio::test]
async fn changing_positions_keeps_the_default() {
    let (server, _pool) = setup().await;
    let board = create_board(&server).await;
    let a = create_column(&server, board, 0).await;
    let b = create_column(&server, board, 1).await;

    set_position(&server, board, a, 1).await;
    set_position(&server, board, b, 0).await;

    assert_eq!(default_column(&server, board).await, Some(a));
}

#[tokio::test]
async fn updating_a_board_changes_the_default_only_when_asked() {
    let (server, _pool) = setup().await;
    let board = create_board(&server).await;
    create_column(&server, board, 0).await;
    let b = create_column(&server, board, 1).await;

    let response = server
        .put(&format!("/boards/{board}"))
        .json(&json!({"default_column_id": b}))
        .await;
    response.assert_status_ok();
    let updated: Value = response.json();
    assert_eq!(updated["default_column_id"], json!(b));
    assert_eq!(updated["name"], "Board");
    assert_eq!(default_column(&server, board).await, Some(b));

    let renamed: Value = server
        .put(&format!("/boards/{board}"))
        .json(&json!({"name": "Renamed"}))
        .await
        .json();
    assert_eq!(renamed["default_column_id"], json!(b));
}

#[tokio::test]
async fn an_invalid_default_is_refused_and_nothing_changes() {
    let (server, _pool) = setup().await;
    let board = create_board(&server).await;
    let column = create_column(&server, board, 0).await;
    let other_board = create_board(&server).await;
    let other_column = create_column(&server, other_board, 0).await;

    for invalid in [json!(other_column), json!(Uuid::new_v4()), Value::Null] {
        server
            .put(&format!("/boards/{board}"))
            .json(&json!({"name": "Renamed", "default_column_id": invalid}))
            .await
            .assert_status(StatusCode::UNPROCESSABLE_ENTITY);

        let unchanged: Value = server.get(&format!("/boards/{board}")).await.json();
        assert_eq!(unchanged["name"], "Board", "after {invalid}");
        assert_eq!(unchanged["default_column_id"], json!(column));
    }
}

#[tokio::test]
async fn setting_the_default_of_an_unknown_board_returns_404() {
    let (server, _pool) = setup().await;

    server
        .put(&format!("/boards/{}", Uuid::new_v4()))
        .json(&json!({"default_column_id": Uuid::new_v4()}))
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deleting_the_default_makes_the_leftmost_column_the_default() {
    let (server, pool) = setup().await;
    let board = create_board(&server).await;
    let default = create_column(&server, board, 0).await;
    let right = create_column(&server, board, 7).await;
    let left = create_column(&server, board, 3).await;
    // Shares its Position with `left`, but is newer.
    let tied = create_column(&server, board, 3).await;

    delete_column(&server, board, default).await;
    assert_eq!(default_column(&server, board).await, Some(left));
    assert_eq!(stored_default(&pool, board).await, Some(left));

    // Not the default, so nothing changes.
    delete_column(&server, board, tied).await;
    assert_eq!(default_column(&server, board).await, Some(left));

    delete_column(&server, board, left).await;
    assert_eq!(default_column(&server, board).await, Some(right));

    delete_column(&server, board, right).await;
    assert_eq!(default_column(&server, board).await, None);

    // The Board starts over with its next Column.
    let next = create_column(&server, board, 0).await;
    assert_eq!(default_column(&server, board).await, Some(next));
}

#[tokio::test]
async fn a_board_with_a_default_can_be_deleted() {
    let (server, _pool) = setup().await;
    let board = create_board(&server).await;
    create_column(&server, board, 0).await;

    server
        .delete(&format!("/boards/{board}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn the_database_refuses_a_default_from_another_board() {
    let (server, pool) = setup().await;
    let board = create_board(&server).await;
    let other_board = create_board(&server).await;
    let other_column = create_column(&server, other_board, 0).await;

    let error = sqlx::query("UPDATE boards SET default_column_id = $1 WHERE id = $2")
        .bind(other_column)
        .bind(board)
        .execute(&pool)
        .await
        .unwrap_err();

    assert!(
        error
            .as_database_error()
            .is_some_and(|e| e.is_foreign_key_violation()),
        "{error}"
    );
}

/// Needs more than the one connection the other tests share, or the requests
/// would simply queue for it.
#[tokio::test]
async fn columns_added_and_deleted_at_once_leave_a_stored_default() {
    let (_server, lock) = setup().await;
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&common::test_database_url())
        .await
        .unwrap();
    let server = server_on(pool);

    for _ in 0..10 {
        let board = create_board(&server).await;
        let old = create_column(&server, board, 0).await;
        let (_, a, b, c) = tokio::join!(
            delete_column(&server, board, old),
            create_column(&server, board, 1),
            create_column(&server, board, 2),
            create_column(&server, board, 3),
        );

        let stored = stored_default(&lock, board).await;
        assert!(
            stored.is_some_and(|id| [a, b, c].contains(&id)),
            "{stored:?} isn't one of the Columns left"
        );
        assert_eq!(default_column(&server, board).await, stored);
    }
}

// ---- After the previous release has written to the database ----

/// How the previous release (v2026.12.28) adds a Column: it leaves the Board
/// as it is.
async fn previous_release_adds_column(pool: &PgPool, board: Uuid, position: i32) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO columns (name, position, board_id)
         VALUES ('Column', COALESCE($1, 0), $2) RETURNING id",
    )
    .bind(position)
    .bind(board)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn previous_release_deletes_column(pool: &PgPool, column: Uuid) {
    sqlx::query("DELETE FROM columns WHERE id = $1")
        .bind(column)
        .execute(pool)
        .await
        .expect("the previous release must still be able to delete a Default Column");
}

/// A Board as the previous release leaves it: two Columns, no default stored.
/// Returns the Board, its leftmost Column and the other one.
async fn board_without_a_default(server: &TestServer, pool: &PgPool) -> (Uuid, Uuid, Uuid) {
    let board = create_board(server).await;
    let left = previous_release_adds_column(pool, board, 1).await;
    let right = previous_release_adds_column(pool, board, 2).await;
    assert_eq!(stored_default(pool, board).await, None);
    assert_eq!(default_column(server, board).await, Some(left));
    (board, left, right)
}

#[tokio::test]
async fn an_empty_default_stays_put_when_positions_change() {
    let (server, pool) = setup().await;
    let (board, left, right) = board_without_a_default(&server, &pool).await;

    set_position(&server, board, right, 0).await;

    assert_eq!(default_column(&server, board).await, Some(left));
}

#[tokio::test]
async fn an_empty_default_stays_put_when_a_column_is_added_to_its_left() {
    let (server, pool) = setup().await;
    let (board, left, _) = board_without_a_default(&server, &pool).await;

    create_column(&server, board, 0).await;

    assert_eq!(default_column(&server, board).await, Some(left));
}

#[tokio::test]
async fn an_empty_default_survives_deletes() {
    let (server, pool) = setup().await;

    let (board, left, right) = board_without_a_default(&server, &pool).await;
    delete_column(&server, board, right).await;
    assert_eq!(default_column(&server, board).await, Some(left));

    let (board, left, right) = board_without_a_default(&server, &pool).await;
    delete_column(&server, board, left).await;
    assert_eq!(default_column(&server, board).await, Some(right));
}

#[tokio::test]
async fn updating_a_board_with_an_empty_default() {
    let (server, pool) = setup().await;
    let (board, left, right) = board_without_a_default(&server, &pool).await;

    for (body, default) in [
        (json!({"name": "Renamed"}), left),
        (json!({"default_column_id": right}), right),
    ] {
        let response = server.put(&format!("/boards/{board}")).json(&body).await;
        response.assert_status_ok();
        let updated: Value = response.json();
        assert_eq!(updated["default_column_id"], json!(default));
    }
}

#[tokio::test]
async fn the_previous_release_can_delete_a_default_column() {
    let (server, pool) = setup().await;
    let board = create_board(&server).await;
    let a = create_column(&server, board, 0).await;
    let b = create_column(&server, board, 1).await;

    previous_release_deletes_column(&pool, a).await;
    assert_eq!(default_column(&server, board).await, Some(b));

    previous_release_deletes_column(&pool, b).await;
    assert_eq!(default_column(&server, board).await, None);
}

// ---- The migration ----

#[tokio::test]
async fn the_migration_gives_existing_boards_their_leftmost_column() {
    const DATABASE: &str = "tulsi_default_column_test";
    // Holds the lock that serializes the tests.
    let lock = common::setup_test_db().await;
    for sql in [
        format!("DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE)"),
        format!("CREATE DATABASE {DATABASE}"),
    ] {
        sqlx::raw_sql(&sql).execute(&lock).await.unwrap();
    }
    let options: sqlx::postgres::PgConnectOptions = common::test_database_url().parse().unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.database(DATABASE))
        .await
        .unwrap();

    let mut before = sqlx::migrate!("../../migrations");
    before.migrations = Cow::Owned(
        before
            .migrations
            .iter()
            .filter(|migration| migration.version < 22)
            .cloned()
            .collect(),
    );
    before.run(&pool).await.unwrap();

    let [ordered, tied, empty] = [1, 2, 3].map(Uuid::from_u128);
    let [right, left, newer, older, same_age] = [11, 12, 13, 15, 14].map(Uuid::from_u128);
    for board in [ordered, tied, empty] {
        sqlx::query("INSERT INTO boards (id, name) VALUES ($1, 'Board')")
            .bind(board)
            .execute(&pool)
            .await
            .unwrap();
    }
    for (column, board, position, created_at) in [
        (right, ordered, 2, "2026-01-01"),
        (left, ordered, 1, "2026-01-02"),
        (newer, tied, 0, "2026-01-02"),
        (older, tied, 0, "2026-01-01"),
        // Lower id than `older`, so it wins the last tie-break.
        (same_age, tied, 0, "2026-01-01"),
    ] {
        sqlx::query(
            "INSERT INTO columns (id, name, board_id, position, created_at)
             VALUES ($1, 'Column', $2, $3, $4::timestamptz)",
        )
        .bind(column)
        .bind(board)
        .bind(position)
        .bind(created_at)
        .execute(&pool)
        .await
        .unwrap();
    }

    api::run_migrations(&pool).await.unwrap();

    assert_eq!(stored_default(&pool, ordered).await, Some(left));
    assert_eq!(stored_default(&pool, tied).await, Some(same_age));
    assert_eq!(stored_default(&pool, empty).await, None);
    pool.close().await;
    sqlx::raw_sql(&format!("DROP DATABASE {DATABASE} WITH (FORCE)"))
        .execute(&lock)
        .await
        .unwrap();
}
