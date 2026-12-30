# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

The canonical project conventions (architecture, entities, endpoints, layer rules, "adding a new resource" checklist) live in `AGENTS.md` and are imported here — keep `AGENTS.md` as the single source of truth and update it after structural changes.

@AGENTS.md

## Commands

```sh
docker compose up -d db db-test redis      # deps only (dev DB 5432, test DB 5433, Redis 6379)
cargo run -p server                        # API on :8080, migrations run on startup
PORT=9090 cargo run -p server              # alternate port
make run-local                             # server against local docker Postgres, even if DATABASE_URL is set in the shell
make run-neon                              # server against the Neon branch in .neon (needs `neon checkout dev` once); see docs/deployment.md
make seed-neon                             # seed that Neon branch
cargo run -p seed                          # populate dev DB with fake data; log in as seed@example.com / password123

cargo build --workspace
cargo clippy --workspace --all-targets -- -D warnings  # as CI runs it; lints configured in [workspace.lints]
cargo fmt --all

cargo test --workspace                     # needs db-test on 5433 and redis on 6379
cargo test -p api --test http_task_test                    # one test file (each tests/*.rs is its own binary)
cargo test -p api --test http_task_test create_task        # single test by name filter
```

## Gotchas

- Run `cargo fmt --all` before every commit. The repo uses rustfmt's default style (no `rustfmt.toml`); the pre-commit hook in `.githooks/` (enabled by `make hooks`) and the `ci` GitHub workflow both reject unformatted code. Writing files with Edit/Write skips format-on-save, so format explicitly.
- `default-members = ["crates/server"]` in the root `Cargo.toml`: a bare `cargo test` / `cargo build` only covers the `server` crate. Use `--workspace` or `-p api` to run the integration tests.
- Integration tests are fully serialized via a Postgres advisory lock in `crates/api/tests/common/mod.rs` and wipe the DB with a `TRUNCATE` before each test. When adding a new table that isn't reachable via `CASCADE` from the listed tables, add it to that `TRUNCATE` statement. Background in `docs/test-database.md`.
- Tasks are never physically deleted: `DELETE /tasks/{id}` sets `deleted_at`. Any new query reading or updating `tasks` must add `deleted_at IS NULL` (see `docs/adr/0001-deleted-tasks-are-kept.md`).
- A Task in a Column has a Position (`tasks.position`, 0..n with no gaps, deferred `UNIQUE (column_id, position)`). Any new write that puts a Task into a Column, takes it out (delete included) or reorders one must use `crates/repositories/src/task_positions.rs` inside a transaction: lock Columns first (`lock_task` / `lock_columns`), then Tasks, or concurrent writers can deadlock or collide. A missed gap shows up as a COMMIT error from the deferred constraint. See ADR 0005 and `docs/task-positions.md`.
- `setup_test_app()` builds the app with `cache = None`; only `http_cache_test.rs` (via `setup_cached_test_app()`) runs against Redis, so `cargo test --workspace` needs the `redis` service up too (without it those tests fail fast; everything else passes). A task is copied into several cache keys (`task:{id}`, `tasks:all`, its column and assignee lists): any write that changes a task — including a parent delete that nulls its FK — must delete `task_keys()` for both the old and new placement. Build every key with the `keys::` functions in `crates/repositories/src/cache_keys.rs`, never inline `format!` (ADR 0002). Add a case to `http_cache_test.rs` when you add a cached read or a write. See `docs/redis-caching.md`.
- Handlers that reference the auth user via FK (creating tasks, task history, saved views) need a real registered user — use `auth_token()`/`authed_server()`. There is no `POST /users`; create extra users in HTTP tests with `common::register_user()`. `mint_token()`/`fake_authed_server()` skip the DB and only work for handlers that don't persist the user id. Repository tests that create tasks get an Author from `common::make_user(&pool)`.
- Every Task needs a Project (TUL-003, ADR 0004). HTTP tests create one with `common::create_project(&server)` and pass its id as `project_id`; repository tests use `common::make_project(&pool)`. A Project prefix must be 2–5 uppercase letters/digits and unique; `common::unique_prefix()` makes one.
- Refresh tokens are cookies, not JSON. In tests, read one with `response.cookie("refresh_token")` and send it with `.add_cookie(...)` (see `http_refresh_test.rs`). Test apps use `secure_cookies: true`. Each refresh token works once, so a test that refreshes twice must use the new cookie from the first response.
- Local Postgres (both `db` and `db-test`) requires TLS and refuses plain connections, like Neon. The `certs` service in `docker-compose.yml` creates a local CA in the git-ignored `.dev-certs/` on first `up`; every local URL carries `sslmode=verify-full&sslrootcert=…/.dev-certs/ca.crt`. A hand-written URL without them gets `pg_hba.conf rejects connection … no encryption`. If you need a new hostname in the certificate, add it to `dev/postgres/make-certs.sh`, delete `.dev-certs/` and run `docker compose up -d` again.
- `JWT_SECRET` is read in `crates/server/src/main.rs` (via `required_setting.rs`; release builds refuse to start without it) and passed into `api::build_app()`. Tests sign and verify with `common::test_jwt_secret()` (the env var, else `api::DEV_JWT_SECRET`), so `setup_test_app()` and `mint_token()` always agree.

## Further docs

- `OPENAPI.md` — utoipa usage and generating frontend TS types from `/api-docs/openapi.json`
- `OBSERVABILITY.md` — Prometheus / OpenTelemetry setup, and `/livez` vs `/health`
- `docs/redis-caching.md`, `docs/test-database.md`
- `docs/task-positions.md` — how Task Positions within a Column are stored, changed and locked (TUL-002)
- `docs/deployment.md` — planned Railway + Neon deployment: spending cap, Postgres TLS (`sslmode=verify-full`), Redis, and the same-site domain setup the refresh cookie needs
- `docs/hosting-options.md` — why Railway (hard spending cap) over Fly.io and other hosts
- `docs/improvements.md` — backlog of known weaknesses deferred for later; add an entry when you spot one you're not fixing
