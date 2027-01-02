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
    let body: serde_json::Value = response.json();
    assert_eq!(body, json!({"tasks": [], "total": 0}));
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
    let body: serde_json::Value = response.json();
    assert_eq!(body["total"], 1);
    let tasks = body["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["title"], "Task in project");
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
    let body: serde_json::Value = response.json();
    assert_eq!(body["total"], 1);
    let tasks = body["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["title"], "On a Board");
    assert_eq!(tasks[0]["column_id"], column["id"]);
    assert_eq!(tasks[0]["column_name"], "In progress");
    assert_eq!(tasks[0]["board_id"], board["id"]);
    assert_eq!(tasks[0]["board_name"], "Roadmap");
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
    let body: serde_json::Value = response.json();
    assert_eq!(body["total"], 1);
    let tasks = body["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0]["column_id"].is_null());
    // Present and null, not left out, so clients can rely on the field.
    assert!(tasks[0].get("column_name").is_some_and(|v| v.is_null()));
    assert!(tasks[0].get("board_id").is_some_and(|v| v.is_null()));
    assert!(tasks[0].get("board_name").is_some_and(|v| v.is_null()));
}

// ── Paging through a Project's Tasks ─────────────────────────────────────────

/// Inserts `count` Tasks into the Project, all created at the same moment, so
/// only the tie-break decides their order.
async fn insert_simultaneous_tasks(pool: &sqlx::PgPool, project_id: Uuid, count: i32) {
    sqlx::query(
        "INSERT INTO tasks
            (title, description, project_id, reference_prefix, reference_number, created_at)
        SELECT 'Task ' || n, '', p.id, p.prefix, n, '2026-01-01T00:00:00Z'
        FROM projects p, generate_series(1, $2) AS n
        WHERE p.id = $1",
    )
    .bind(project_id)
    .bind(count)
    .execute(pool)
    .await
    .unwrap();
}

/// A server and a Project with `count` Tasks.
async fn project_with_tasks(count: i32) -> (TestServer, Uuid) {
    let pool = common::setup_test_db().await;
    let mut server = TestServer::new(common::test_app(pool.clone(), true));
    server.add_header(
        axum::http::header::AUTHORIZATION,
        format!("Bearer {}", common::mint_token(Uuid::new_v4())),
    );
    let project_id = common::make_project(&pool).await;
    insert_simultaneous_tasks(&pool, project_id, count).await;
    (server, project_id)
}

async fn task_page(server: &TestServer, project_id: Uuid, query: &str) -> (Vec<String>, i64) {
    let response = server
        .get(&format!("/projects/{project_id}/tasks{query}"))
        .await;
    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    let ids = body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["id"].as_str().unwrap().to_string())
        .collect();
    (ids, body["total"].as_i64().unwrap())
}

#[tokio::test]
async fn list_project_tasks_defaults_to_the_first_20_and_caps_limit_at_100() {
    let (server, project_id) = project_with_tasks(120).await;

    let (default_page, total) = task_page(&server, project_id, "").await;
    assert_eq!((default_page.len(), total), (20, 120));

    let (explicit_page, _) = task_page(&server, project_id, "?limit=20&offset=0").await;
    assert_eq!(default_page, explicit_page);

    let (capped_page, total) = task_page(&server, project_id, "?limit=1000").await;
    assert_eq!((capped_page.len(), total), (100, 120));
}

#[tokio::test]
async fn paging_through_project_tasks_misses_and_repeats_none() {
    let (server, project_id) = project_with_tasks(25).await;
    let (all, _) = task_page(&server, project_id, "?limit=100").await;

    let mut paged = Vec::new();
    for offset in [0, 10, 20] {
        let (page, total) =
            task_page(&server, project_id, &format!("?limit=10&offset={offset}")).await;
        assert_eq!(total, 25);
        paged.extend(page);
    }

    assert_eq!(paged, all);
    let distinct: std::collections::HashSet<_> = paged.iter().collect();
    assert_eq!(distinct.len(), 25);
}

#[tokio::test]
async fn list_project_tasks_past_the_end_is_empty_with_the_total() {
    let (server, project_id) = project_with_tasks(3).await;

    let (page, total) = task_page(&server, project_id, "?offset=50").await;

    assert_eq!((page.len(), total), (0, 3));
}

#[tokio::test]
async fn list_project_tasks_rejects_invalid_paging() {
    let (server, project_id) = project_with_tasks(1).await;

    for query in ["limit=0", "limit=-1", "offset=-1", "limit=ten", "offset=x"] {
        let response = server
            .get(&format!("/projects/{project_id}/tasks?{query}"))
            .await;
        assert_eq!(response.status_code(), StatusCode::BAD_REQUEST, "{query}");
    }
}

// ── Searching a Project's Tasks ──────────────────────────────────────────────

/// A server and a Project (prefix `FIND`) with a Task per title, plus another
/// Project whose Tasks have the same titles.
async fn project_with_titles(titles: &[&str]) -> (TestServer, String) {
    let server = common::authed_server().await;
    let mut project_ids = Vec::new();
    for prefix in ["FIND", "OTHER"] {
        let project: serde_json::Value = server
            .post("/projects")
            .json(&json!({"prefix": prefix, "name": prefix}))
            .await
            .json();
        let project_id = project["id"].as_str().unwrap().to_string();
        for title in titles {
            server
                .post("/tasks")
                .json(&json!({"title": title, "project_id": project_id}))
                .await
                .assert_status(StatusCode::CREATED);
        }
        project_ids.push(project_id);
    }
    (server, project_ids.remove(0))
}

/// The titles found by `q`, newest first, and the total.
async fn search(
    server: &TestServer,
    project_id: &str,
    q: &str,
    paging: &[(&str, &str)],
) -> (Vec<String>, i64) {
    let mut request = server
        .get(&format!("/projects/{project_id}/tasks"))
        .add_query_param("q", q);
    for (name, value) in paging {
        request = request.add_query_param(name, value);
    }
    let response = request.await;
    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    let titles = body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["title"].as_str().unwrap().to_string())
        .collect();
    (titles, body["total"].as_i64().unwrap())
}

fn found(titles: &[&str]) -> (Vec<String>, i64) {
    (
        titles.iter().map(|title| title.to_string()).collect(),
        titles.len() as i64,
    )
}

#[tokio::test]
async fn search_matches_titles_ignoring_case_and_surrounding_spaces() {
    let (server, id) = project_with_titles(&["Fix Login page", "Write docs", "login again"]).await;

    for q in ["login", "LOGIN", "  login  "] {
        assert_eq!(
            search(&server, &id, q, &[]).await,
            found(&["login again", "Fix Login page"]),
            "{q:?}"
        );
    }
}

#[tokio::test]
async fn search_matches_task_references() {
    let (server, id) = project_with_titles(&["One", "Two", "Three"]).await;

    assert_eq!(search(&server, &id, "find-2", &[]).await, found(&["Two"]));
    assert_eq!(search(&server, &id, "OTHER-2", &[]).await, found(&[]));
}

#[tokio::test]
async fn blank_search_returns_every_task() {
    let (server, id) = project_with_titles(&["One", "Two"]).await;

    for q in ["", "   "] {
        assert_eq!(
            search(&server, &id, q, &[]).await,
            found(&["Two", "One"]),
            "{q:?}"
        );
    }
}

#[tokio::test]
async fn search_without_matches_is_empty() {
    let (server, id) = project_with_titles(&["One"]).await;

    assert_eq!(search(&server, &id, "nothing", &[]).await, found(&[]));
}

#[tokio::test]
async fn search_takes_wildcards_literally() {
    let (server, id) = project_with_titles(&["100% done", "snake_case", r"back\slash", "x"]).await;

    assert_eq!(search(&server, &id, "%", &[]).await, found(&["100% done"]));
    assert_eq!(search(&server, &id, "_", &[]).await, found(&["snake_case"]));
    assert_eq!(
        search(&server, &id, r"\", &[]).await,
        found(&[r"back\slash"])
    );
}

#[tokio::test]
async fn search_pages_through_matches_and_leaves_out_deleted_tasks() {
    let (server, id) = project_with_titles(&["bug 1", "other", "bug 2", "bug 3", "bug gone"]).await;
    let gone: serde_json::Value = server.get("/tasks/by-reference/FIND-5").await.json();
    server
        .delete(&format!("/tasks/{}", gone["id"].as_str().unwrap()))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    let page = |titles: &[&str]| (found(titles).0, 3);
    assert_eq!(
        search(&server, &id, "bug", &[("limit", "2")]).await,
        page(&["bug 3", "bug 2"])
    );
    assert_eq!(
        search(&server, &id, "bug", &[("limit", "2"), ("offset", "2")]).await,
        page(&["bug 1"])
    );
}

// ── Narrowing a Project's Tasks by Board and Column ──────────────────────────

/// A Project whose Tasks sit on two Boards that both have a "Done" Column.
struct ProjectOnTwoBoards {
    server: TestServer,
    project_id: String,
    roadmap: String,
    bugs: String,
    roadmap_to_do: String,
    roadmap_done: String,
    bugs_done: String,
}

async fn created_id(server: &TestServer, path: &str, body: serde_json::Value) -> String {
    let response = server.post(path).json(&body).await;
    response.assert_status(StatusCode::CREATED);
    let created: serde_json::Value = response.json();
    created["id"].as_str().unwrap().to_string()
}

/// Its Tasks, oldest first: "plan login" and "plan docs" in Roadmap's To do,
/// "ship login" in Roadmap's Done, "fix login" in Bugs' Done, and "loose login"
/// in no Column. Another Project has a Task in Roadmap's To do.
async fn project_on_two_boards() -> ProjectOnTwoBoards {
    let server = common::authed_server().await;
    let project_id = common::create_project(&server).await;
    let other_project_id = common::create_project(&server).await;
    let roadmap = created_id(&server, "/boards", json!({"name": "Roadmap"})).await;
    let bugs = created_id(&server, "/boards", json!({"name": "Bugs"})).await;
    let roadmap_columns = format!("/boards/{roadmap}/columns");
    let bugs_columns = format!("/boards/{bugs}/columns");
    let to_do = json!({"name": "To do", "position": 0});
    let done = json!({"name": "Done", "position": 1});
    let roadmap_to_do = created_id(&server, &roadmap_columns, to_do).await;
    let roadmap_done = created_id(&server, &roadmap_columns, done.clone()).await;
    let bugs_done = created_id(&server, &bugs_columns, done).await;

    for (title, project, column) in [
        ("plan login", &project_id, Some(&roadmap_to_do)),
        ("plan docs", &project_id, Some(&roadmap_to_do)),
        ("ship login", &project_id, Some(&roadmap_done)),
        ("fix login", &project_id, Some(&bugs_done)),
        ("loose login", &project_id, None),
        ("not ours login", &other_project_id, Some(&roadmap_to_do)),
    ] {
        let task = json!({"title": title, "project_id": project, "column_id": column});
        created_id(&server, "/tasks", task).await;
    }

    ProjectOnTwoBoards {
        server,
        project_id,
        roadmap,
        bugs,
        roadmap_to_do,
        roadmap_done,
        bugs_done,
    }
}

impl ProjectOnTwoBoards {
    /// The titles of the Tasks matching the query, newest first, and the total.
    async fn matching(&self, query: &[(&str, &str)]) -> (Vec<String>, i64) {
        // A blank `q` is the same as none.
        search(&self.server, &self.project_id, "", query).await
    }
}

#[tokio::test]
async fn board_id_keeps_only_tasks_on_that_board() {
    let on = project_on_two_boards().await;

    assert_eq!(
        on.matching(&[("board_id", &on.roadmap)]).await,
        found(&["ship login", "plan docs", "plan login"])
    );
    assert_eq!(
        on.matching(&[("board_id", &on.bugs)]).await,
        found(&["fix login"])
    );
}

#[tokio::test]
async fn column_id_keeps_only_tasks_in_that_column() {
    let on = project_on_two_boards().await;

    assert_eq!(
        on.matching(&[("column_id", &on.roadmap_to_do)]).await,
        found(&["plan docs", "plan login"])
    );
    // Not the "Done" Column of the other Board.
    assert_eq!(
        on.matching(&[("column_id", &on.bugs_done)]).await,
        found(&["fix login"])
    );
}

#[tokio::test]
async fn board_id_and_column_id_must_both_match() {
    let on = project_on_two_boards().await;

    assert_eq!(
        on.matching(&[("board_id", &on.roadmap), ("column_id", &on.roadmap_done)])
            .await,
        found(&["ship login"])
    );
    assert_eq!(
        on.matching(&[("board_id", &on.roadmap), ("column_id", &on.bugs_done)])
            .await,
        found(&[])
    );
}

#[tokio::test]
async fn board_id_and_column_id_combine_with_the_search() {
    let on = project_on_two_boards().await;
    let login =
        async |query: &[(&str, &str)]| search(&on.server, &on.project_id, "login", query).await;

    assert_eq!(
        login(&[("board_id", &on.roadmap)]).await,
        found(&["ship login", "plan login"])
    );
    assert_eq!(
        login(&[("column_id", &on.roadmap_to_do)]).await,
        found(&["plan login"])
    );
    assert_eq!(
        login(&[("board_id", &on.roadmap), ("column_id", &on.roadmap_done)]).await,
        found(&["ship login"])
    );
}

#[tokio::test]
async fn paging_goes_through_the_tasks_on_a_board_without_deleted_ones() {
    let on = project_on_two_boards().await;
    let gone = json!({
        "title": "gone",
        "project_id": on.project_id,
        "column_id": on.roadmap_done,
    });
    let gone_id = created_id(&on.server, "/tasks", gone).await;
    on.server
        .delete(&format!("/tasks/{gone_id}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    let page = |titles: &[&str]| (found(titles).0, 3);
    let board = ("board_id", on.roadmap.as_str());
    assert_eq!(
        on.matching(&[board, ("limit", "2")]).await,
        page(&["ship login", "plan docs"])
    );
    assert_eq!(
        on.matching(&[board, ("limit", "2"), ("offset", "2")]).await,
        page(&["plan login"])
    );
}

#[tokio::test]
async fn an_unknown_board_or_column_matches_no_tasks() {
    let on = project_on_two_boards().await;
    let unknown = Uuid::new_v4().to_string();

    for name in ["board_id", "column_id"] {
        assert_eq!(on.matching(&[(name, &unknown)]).await, found(&[]), "{name}");
    }
}

#[tokio::test]
async fn a_malformed_board_or_column_id_is_a_bad_request() {
    let (server, project_id) = project_with_tasks(1).await;

    for query in ["board_id=roadmap", "column_id=1", "board_id=", "column_id="] {
        let response = server
            .get(&format!("/projects/{project_id}/tasks?{query}"))
            .await;
        assert_eq!(response.status_code(), StatusCode::BAD_REQUEST, "{query}");
    }
}

#[tokio::test]
async fn without_board_id_and_column_id_tasks_in_no_column_are_listed() {
    let on = project_on_two_boards().await;

    assert_eq!(
        on.matching(&[]).await,
        found(&[
            "loose login",
            "fix login",
            "ship login",
            "plan docs",
            "plan login"
        ])
    );
}

// ── Prefixes ─────────────────────────────────────────────────────────────────

/// Random test prefixes used to clash now and then, which failed a release
/// (TUL-060).
#[test]
fn unique_prefix_returns_valid_prefixes_without_repeats() {
    let prefixes: Vec<String> = (0..1000).map(|_| common::unique_prefix()).collect();

    for prefix in &prefixes {
        assert!(models::project::is_valid_prefix(prefix), "{prefix}");
    }
    let distinct: std::collections::HashSet<&String> = prefixes.iter().collect();
    assert_eq!(distinct.len(), prefixes.len());
}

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
