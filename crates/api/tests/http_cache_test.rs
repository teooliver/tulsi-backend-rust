//! Cache invalidation, run against a real Redis (see `setup_cached_test_app`).
//! Each test warms the cached reads, makes a write, and checks that the next
//! reads see it instead of a stale cached copy.

mod common;

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::Router;
use axum::http::{HeaderValue, StatusCode, header};
use axum_test::TestServer;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

async fn setup() -> TestServer {
    authed(common::setup_cached_test_app().await).await
}

async fn authed(app: Router) -> TestServer {
    let mut server = TestServer::new(app);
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

/// The first page of a Project's Tasks, without the total.
async fn project_tasks(server: &TestServer, project: &str) -> Value {
    get(server, &format!("/projects/{project}/tasks")).await["tasks"].take()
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
    let project_a = create(server, "/projects", json!({"name": "PA", "prefix": "PA"})).await;
    let project_b = create(server, "/projects", json!({"name": "PB", "prefix": "PB"})).await;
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
        project_tasks(server, &self.project_a).await;
        project_tasks(server, &self.project_b).await;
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
    let listed = project_tasks(&server, &f.project_a).await;
    assert_eq!(ids(&listed), [task.as_str()]);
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
            format!("/users/{}/tasks", f.user_a),
            format!("/users/{}/tasks", f.user_b),
        ),
    ] {
        assert!(ids(&get(&server, &old).await).is_empty(), "{old} is stale");
        let new_list = get(&server, &new).await;
        assert_eq!(ids(&new_list), [task.as_str()], "{new} is stale");
        assert_eq!(new_list[0]["title"], "Renamed", "{new} is stale");
    }
    assert!(ids(&project_tasks(&server, &f.project_a).await).is_empty());
    let listed = project_tasks(&server, &f.project_b).await;
    assert_eq!(ids(&listed), [task.as_str()]);
    assert_eq!(listed[0]["title"], "Renamed");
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
    let listed = project_tasks(&server, &f.project_a).await;
    assert_eq!(listed[0]["column_id"], f.column_b.as_str());
    let user_tasks = get(&server, &format!("/users/{}/tasks", f.user_a)).await;
    assert_eq!(user_tasks[0]["column_id"], f.column_b.as_str());
    assert_eq!(
        get(&server, &format!("/tasks/{task}")).await["column_id"],
        f.column_b.as_str()
    );
}

#[tokio::test]
async fn renaming_a_column_or_board_shows_in_project_tasks() {
    let server = setup().await;
    let f = fixture(&server).await;
    f.create_task(&server).await;
    let listed = project_tasks(&server, &f.project_a).await;
    assert_eq!(listed[0]["column_name"], "A");
    assert_eq!(listed[0]["board_name"], "Board");

    server
        .put(&format!("/boards/{}/columns/{}", f.board, f.column_a))
        .json(&json!({"name": "Doing"}))
        .await
        .assert_status_ok();
    server
        .put(&format!("/boards/{}", f.board))
        .json(&json!({"name": "Roadmap"}))
        .await
        .assert_status_ok();

    let listed = project_tasks(&server, &f.project_a).await;
    assert_eq!(listed[0]["column_name"], "Doing");
    assert_eq!(listed[0]["board_name"], "Roadmap");
}

#[tokio::test]
async fn moved_task_shows_its_new_column_name_in_project_tasks() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    assert_eq!(
        project_tasks(&server, &f.project_a).await[0]["column_name"],
        "A"
    );

    server
        .put(&format!("/tasks/{task}/move"))
        .json(&json!({"column_id": f.column_b}))
        .await
        .assert_status_ok();

    assert_eq!(
        project_tasks(&server, &f.project_a).await[0]["column_name"],
        "B"
    );
}

#[tokio::test]
async fn reordered_column_list_is_not_stale() {
    let server = setup().await;
    let f = fixture(&server).await;
    let first = f.create_task(&server).await;
    let second = f.create_task(&server).await;
    assert_eq!(
        ids(&get(&server, &f.column_tasks(&f.column_a)).await),
        [first.as_str(), second.as_str()]
    );

    server
        .put(&format!("/tasks/{second}/move"))
        .json(&json!({"column_id": f.column_a, "before_task_id": first}))
        .await
        .assert_status_ok();

    assert_eq!(
        ids(&get(&server, &f.column_tasks(&f.column_a)).await),
        [second.as_str(), first.as_str()]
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
    assert!(ids(&project_tasks(&server, &f.project_a).await).is_empty());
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
    let listed = project_tasks(&server, &f.project_a).await;
    assert!(listed[0]["column_id"].is_null());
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
async fn deleting_a_project_is_refused_while_it_has_tasks_then_clears_its_lists() {
    let server = setup().await;
    let f = fixture(&server).await;
    let task = f.create_task(&server).await;
    get(&server, &format!("/projects/{}", f.project_a)).await;
    get(&server, "/projects").await;
    f.warm(&server).await;

    server
        .delete(&format!("/projects/{}", f.project_a))
        .await
        .assert_status(StatusCode::CONFLICT);
    assert_eq!(
        get(&server, &format!("/tasks/{task}")).await["project_id"],
        f.project_a.as_str()
    );

    server
        .delete(&format!("/tasks/{task}"))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    server
        .delete(&format!("/projects/{}", f.project_a))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    server
        .get(&format!("/projects/{}", f.project_a))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    server
        .get(&format!("/projects/{}/tasks", f.project_a))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    assert_eq!(
        ids(&get(&server, "/projects").await),
        [f.project_b.as_str()]
    );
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
        .clear_headers()
        .authorization_bearer(common::mint_token(f.user_a.parse().unwrap()))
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

/// A TCP proxy to the test Redis that a test can cut off (closing its listener
/// and every connection, as if Redis went down) and start again on the same
/// port.
struct RedisProxy {
    addr: SocketAddr,
    tasks: JoinSet<()>,
}

impl RedisProxy {
    async fn start(addr: SocketAddr) -> Self {
        let listener = TcpListener::bind(addr).await.expect("bind proxy");
        let addr = listener.local_addr().unwrap();
        let target = match redis::Client::open(common::test_redis_url())
            .unwrap()
            .get_connection_info()
            .addr
            .clone()
        {
            redis::ConnectionAddr::Tcp(host, port) => format!("{host}:{port}"),
            other => panic!("unsupported TEST_REDIS_URL address: {other:?}"),
        };
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((mut client, _)) = listener.accept().await {
                let target = target.clone();
                connections.spawn(async move {
                    if let Ok(mut upstream) = TcpStream::connect(target).await {
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                    }
                });
            }
        });
        Self { addr, tasks }
    }

    fn url(&self) -> String {
        format!("redis://{}/15", self.addr)
    }

    /// Closes the listener and every open connection.
    async fn stop(mut self) -> SocketAddr {
        self.tasks.shutdown().await;
        self.addr
    }
}

/// Fails if a request takes longer than this with Redis down; falling back
/// to Postgres should cost at most a few cache timeouts (200 ms each).
const MAX_FALLBACK: Duration = Duration::from_secs(2);

/// Gets `path`, failing the test if it doesn't answer within [`MAX_FALLBACK`]
/// (a stalled request would otherwise hang the test for minutes).
async fn timed_get(server: &TestServer, path: &str) -> (Value, Duration) {
    let start = Instant::now();
    let body = tokio::time::timeout(MAX_FALLBACK, get(server, path))
        .await
        .unwrap_or_else(|_| panic!("GET {path} stalled for over {MAX_FALLBACK:?}"));
    (body, start.elapsed())
}

#[tokio::test]
async fn requests_fall_back_to_postgres_when_redis_goes_down_and_recover() {
    let proxy = RedisProxy::start("127.0.0.1:0".parse().unwrap()).await;
    let server = authed(common::setup_cached_test_app_via(&proxy.url()).await).await;
    let board = create(&server, "/boards", json!({"name": "Before"})).await;
    let board_id = board["id"].as_str().unwrap();
    get(&server, "/boards").await; // cached

    let addr = proxy.stop().await;

    // Reads fall back to Postgres, writes still succeed, and nothing stalls.
    for _ in 0..3 {
        let (boards, took) = timed_get(&server, "/boards").await;
        assert_eq!(ids(&boards), [board_id]);
        assert!(
            took < MAX_FALLBACK,
            "GET /boards took {took:?} with Redis down"
        );
    }
    let put = server
        .put(&format!("/boards/{board_id}"))
        .json(&json!({"name": "During outage"}));
    tokio::time::timeout(MAX_FALLBACK, put)
        .await
        .expect("PUT stalled with Redis down")
        .assert_status_ok();
    let (fetched, _) = timed_get(&server, &format!("/boards/{board_id}")).await;
    assert_eq!(fetched["name"], "During outage");

    // Redis comes back: the cache reconnects and serves hits again.
    let _proxy = RedisProxy::start(addr).await;
    // The DEL during the outage failed, so clear the stale list ourselves; in
    // production it expires with its TTL.
    let mut conn = redis::Client::open(common::test_redis_url())
        .unwrap()
        .get_connection()
        .unwrap();
    redis::cmd("FLUSHDB").query::<()>(&mut conn).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        get(&server, "/boards").await;
        let cached: Option<String> = redis::cmd("GET")
            .arg("boards:all")
            .query(&mut conn)
            .unwrap();
        if cached.is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "cache never reconnected");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let (boards, _) = timed_get(&server, "/boards").await;
    assert_eq!(boards[0]["name"], "During outage");
}

#[tokio::test]
async fn changed_prefix_replaces_cached_project() {
    let server = setup().await;
    let f = fixture(&server).await;
    get(&server, &format!("/projects/{}", f.project_b)).await;
    get(&server, "/projects").await;

    server
        .put(&format!("/projects/{}", f.project_b))
        .json(&json!({"prefix": "PBB"}))
        .await
        .assert_status_ok();

    assert_eq!(
        get(&server, &format!("/projects/{}", f.project_b)).await["prefix"],
        "PBB"
    );
    let projects = get(&server, "/projects").await;
    let b = projects
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == f.project_b.as_str())
        .unwrap();
    assert_eq!(b["prefix"], "PBB");
}

/// The default as `GET /boards/{id}` and `GET /boards` give it. Reading both
/// also caches them for the next write to clear.
async fn default_column(server: &TestServer, board: &str) -> Value {
    let one = get(server, &format!("/boards/{board}")).await["default_column_id"].take();
    let all = get(server, "/boards").await;
    let listed = all
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == board)
        .unwrap();
    assert_eq!(listed["default_column_id"], one);
    one
}

#[tokio::test]
async fn a_changed_default_column_shows_in_cached_boards() {
    let server = setup().await;
    let board = create(&server, "/boards", json!({"name": "Board"})).await;
    let board = board["id"].as_str().unwrap();
    let columns = format!("/boards/{board}/columns");
    assert_eq!(default_column(&server, board).await, Value::Null);

    let a = create(&server, &columns, json!({"name": "A", "position": 0})).await;
    assert_eq!(default_column(&server, board).await, a["id"]);

    let b = create(&server, &columns, json!({"name": "B", "position": 1})).await;
    server
        .put(&format!("/boards/{board}"))
        .json(&json!({"default_column_id": b["id"]}))
        .await
        .assert_status_ok();
    assert_eq!(default_column(&server, board).await, b["id"]);

    for (deleted, left) in [(&b, &a["id"]), (&a, &Value::Null)] {
        let id = deleted["id"].as_str().unwrap();
        server
            .delete(&format!("{columns}/{id}"))
            .await
            .assert_status(StatusCode::NO_CONTENT);
        assert_eq!(&default_column(&server, board).await, left);
    }
}

/// The previous release shares the cache during a deploy, and its Boards have
/// no `default_column_id`. They must not read as "no Default Column".
#[tokio::test]
async fn a_board_cached_by_the_previous_release_is_read_again() {
    let server = setup().await;
    let f = fixture(&server).await;
    let mut old = get(&server, &format!("/boards/{}", f.board)).await;
    old.as_object_mut().unwrap().remove("default_column_id");

    let mut redis = redis::Client::open(common::test_redis_url())
        .unwrap()
        .get_connection()
        .unwrap();
    for (key, value) in [
        (format!("board:{}", f.board), old.clone()),
        ("boards:all".to_string(), json!([old])),
    ] {
        redis::cmd("SET")
            .arg(key)
            .arg(value.to_string())
            .query::<()>(&mut redis)
            .unwrap();
    }

    assert_eq!(default_column(&server, &f.board).await, f.column_a);
}
