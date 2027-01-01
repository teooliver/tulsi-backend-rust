# Redis Caching

Repositories cache reads in Redis using the cache-aside pattern. Handlers never
touch the cache.

- **Reads:** check Redis → on a miss, query Postgres → store the result in Redis
  as JSON with a 60-second TTL. `find_by_id`-style reads cache only found
  records; "not found" is never cached.
- **Writes:** run the SQL, then delete every key that may now hold a stale copy.
  The new value is not written to the cache; the next read refills it.

Redis is optional, and an unavailable Redis slows requests down slightly but
never fails or stalls them. See [When Redis is down](#when-redis-is-down).

## Where the code lives

| Piece | Location |
|---|---|
| Connecting (from `REDIS_URL`) | `crates/server/src/main.rs`, calling `RedisCache::connect` |
| `RedisCache` (`connect`, `get`, `set`, `delete`) and its timeouts | `crates/cache/src/lib.rs` |
| Passing `Option<RedisCache>` to every repository | `build_app()` in `crates/api/src/lib.rs` |
| Every key (`keys::task(id)`, `keys::TASKS_ALL`, …) and the shared task keys (`TaskPlacement`, `task_keys`) | `crates/repositories/src/cache_keys.rs` |
| Reads and invalidation | each `crates/repositories/src/*_repository.rs` |

`RedisCache` wraps a `redis::aio::ConnectionManager`, which reconnects on its
own and is cheap to clone. `delete` sends all keys in a single `DEL`. Always
create it with `RedisCache::connect`, which sets the timeouts below; there is
no constructor that takes a bare `ConnectionManager`.

## When Redis is down

| Situation | Behaviour |
|---|---|
| `REDIS_URL` unset | Logs "Running without cache"; every read goes to Postgres |
| `REDIS_URL` set, Redis unreachable at startup | `connect` gives up within about 2 seconds (one retry, 500 ms connection timeout), logs a warning, and the server runs without a cache for its lifetime. Restart it to pick Redis up |
| Redis goes down while running | Each cache operation gives up after 200 ms and counts as a miss (`result="error"` in `cache_lookups_total`), so reads come from Postgres. A cached read costs up to two timeouts (`GET`, then `SET`), so 200–400 ms extra |
| Redis comes back | The connection manager reconnects on its own; hits resume |

Each command is wrapped in `tokio::time::timeout` (`OPERATION_TIMEOUT`) on
top of the connection's own response timeout, because a command issued while
the manager is reconnecting waits for the reconnect, which the response
timeout doesn't cover.

**Why the explicit settings:** the redis crate's defaults have no connection
or response timeout. In 0.27 its retry backoff adds up to about five minutes
(the `factor` is applied as a multiplier on a 1-second base delay), and every
command waits for a reconnect in progress. With the defaults, an unreachable
Redis delayed startup by about 5 minutes and made every cached endpoint hang
during an outage.

A failed `DEL` during an outage leaves those keys stale until their TTL
expires, if Redis kept its data.

## Keys

Repositories never build key strings: they call the functions in
`cache_keys.rs` (imported as `keys`), so a read and the writes that invalidate
it always agree on the key. Why we invalidate by explicit key lists rather than
tags or versioned keys is recorded in
`docs/adr/0002-explicit-cache-invalidation.md`.

| Key | Holds | Read by |
|---|---|---|
| `boards:all` / `board:{id}` | All boards / one board | `BoardRepository` |
| `board:{id}:columns` | A board's columns | `ColumnRepository::find_by_board_id` |
| `column:{id}` | One column | `ColumnRepository::find_by_id` |
| `column:{id}:tasks` | Tasks in a column | `ColumnRepository::find_tasks` |
| `projects:all` / `project:{id}` | All projects / one project | `ProjectRepository` |
| `tasks:all` / `task:{id}` | All tasks / one task | `TaskRepository` |
| `users:all` / `user:{id}` | All users / one user | `UserRepository` |
| `user:{id}:tasks` | Tasks assigned to a user | `UserRepository::find_tasks` |
| `labels:all` / `label:{id}` | All labels / one label | `LabelRepository` |
| `saved_views:owner:{id}` / `saved_view:{id}` | A user's saved views / one saved view | `SavedViewRepository` (a cached saved view is returned only if its `owner_id` matches the caller) |

Not cached: auth lookups (`find_by_email`, refresh tokens), task history, a
task's labels, running a saved view (`GET /saved-views/{id}/tasks`), and a
project's tasks (`GET /projects/{id}/tasks`, TUL-022). That list carries the
name of each task's column and board, so renaming a column or board would have
to find every project with a task in it to clear the list; reading it from
Postgres each time is simpler and can't go stale.

## Invalidation rules

The hard part is that a **task is copied into several keys**: `task:{id}`,
`tasks:all`, and the lists for its column and assignee. Every write
that changes a task, whatever field, must delete all of them, **for both the
old and the new placement** (moving a task from column A to B changes both
column lists). `TaskPlacement::keys()` returns that set for one task, and
`task_keys()` merges and dedups it for many.

| Write | Deletes |
|---|---|
| Task create | the new task's keys |
| Task update, move | the keys of the task's old *and* new placement. The old placement comes from a `WITH old AS (… FOR UPDATE)` CTE in the same `UPDATE` statement, so it can't race with another write |
| Task delete | the task's keys |
| Column create | `board:{id}:columns`, and `board:{id}` and `boards:all` because the Board's Default Column may change |
| Column update | `board:{id}:columns`, `column:{id}` |
| Column delete | `column:{id}`, `column:{id}:tasks`, `board:{id}:columns`, `board:{id}` and `boards:all` (the Default Column may change), and the keys of every task in it (their `column_id` becomes `NULL`) |
| Board update | `board:{id}`, `boards:all` |
| Board delete | the board's keys, every one of its columns' keys, and the keys of every task in those columns (columns cascade, then tasks get `column_id = NULL`) |
| Project update | `project:{id}`, `projects:all` |
| Project delete | `project:{id}`, `projects:all`. It is refused while the project has live tasks, so no cached task changes (Deleted Tasks get `project_id = NULL`, but they aren't cached) |
| User create / update | `users:all` (+ `user:{id}` on update) |
| User delete | `user:{id}`, `users:all`, `user:{id}:tasks`, the keys of every task they wrote or are assigned to (`author` / `assigned_to` become `NULL`), and their saved views (cascade) |
| Label, saved view writes | their own single key and list key |

Deleting a board, column, project or user changes tasks through
`ON DELETE SET NULL`, which Postgres does without telling us which rows it
touched. So those `delete` methods run in a transaction: lock the parent row
(`SELECT … FOR UPDATE`, which blocks new tasks from referencing it), select
the affected tasks' placements, delete, commit, then invalidate.

Label attach/detach needs no invalidation: `Task` doesn't include its labels,
and a task's labels aren't cached.

### When you add a cached read or a write

- New key: add a function (or constant) for it to `cache_keys.rs`; don't
  `format!` keys in a repository.
- New cached list containing tasks: add its key to `TaskPlacement::keys()`, or
  every task write will leave it stale.
- New write to `tasks`: delete `task_keys()` of the old and new placement.
- New `Option` field on a cached type: add `#[serde(deserialize_with = "Option::deserialize")]`,
  as on `Board::default_column_id`. The previous release caches rows without it
  during a deploy; otherwise they would read as `null` instead of a miss.
- New foreign key to a cached table with `ON DELETE SET NULL` / `CASCADE`: the
  parent's `delete` must collect and evict the children's keys.
- Add a case to `crates/api/tests/http_cache_test.rs`.

## Known limitation: stale refill race

A read that misses can query Postgres, then lose the CPU while a write commits
and deletes the key, and then `SET` its now-old result. That stale value lives
until the TTL expires (60 s). This is inherent to cache-aside with delete-on-write
and is what the short TTL bounds. See `docs/improvements.md`.

## Metrics

`RedisCache::get` increments `cache_lookups_total{key, result}` where `key` is
the key pattern with ids replaced by `{id}` (e.g. `column:{id}:tasks`) and
`result` is `hit`, `miss` or `error`. Hit rate per key:

```promql
sum by (key) (rate(cache_lookups_total{result="hit"}[5m]))
  / sum by (key) (rate(cache_lookups_total[5m]))
```

## Tests

Most tests use `setup_test_app()`, which runs with `cache = None`. The cache
paths are covered by `crates/api/tests/http_cache_test.rs`, built with
`common::setup_cached_test_app()`: it connects to `TEST_REDIS_URL` (default
`redis://localhost:6379/15`, database 15 so the dev cache in database 0 is left
alone) and runs `FLUSHDB` before each test. The test DB advisory lock also
serializes Redis use. These tests **need Redis running**
(`docker compose up -d redis`) and fail otherwise.

Each test warms the cached reads, makes one write, then checks that the next
reads see it. `requests_fall_back_to_postgres_when_redis_goes_down_and_recover`
connects through a small TCP proxy (`setup_cached_test_app_via`) that it cuts
off and then restarts, checking that requests stay under 2 seconds during the
outage and that the cache reconnects afterwards.

## Running it

- **Local with docker compose:** `docker compose up -d redis` and set
  `REDIS_URL=redis://localhost:6379` (the `app` container and dev container
  already set it).
- **Without Redis:** leave `REDIS_URL` unset; the app behaves the same, minus
  the cache.
- **Kubernetes:** set `REDIS_URL=redis://redis-service:6379` on the backend
  deployment (same `homelab` namespace), or
  `redis://redis-service.homelab.svc.cluster.local:6379` from another namespace.
- **Inspecting:** `docker compose exec redis redis-cli KEYS '*'`, `TTL <key>`,
  `GET <key>`.
