# AGENTS.md — Tulsi Rust Backend

## Project Overview

Tulsi is a task management backend built with **Rust**, **Axum**, and **PostgreSQL**. The project follows the **Repository Pattern** to separate data access logic from business logic and HTTP handling.

## Tech Stack

- **Language:** Rust (edition 2024); the compiler version is set only in `rust-toolchain.toml`, which local builds, the dev container and the Dockerfile all read (ADR 0003)
- **Web Framework:** Axum 0.8
- **Database:** PostgreSQL 16 (via SQLx, runtime-checked queries — `query_as` / `query`, no compile-time macros)
- **Migrations:** `sqlx::migrate!` against the `migrations/` directory (tracked in `_sqlx_migrations`)
- **Cache:** Redis 7 (optional — app runs without it)
- **Async Runtime:** Tokio
- **Auth:** short-lived access JWTs (`jsonwebtoken`, 15 min) + rotating refresh tokens in an httpOnly cookie (30 days) + Argon2 password hashing
- **Serialization:** Serde / serde_json
- **IDs:** UUID v4
- **Timestamps:** chrono (UTC)
- **Logging / Tracing:** tracing + tracing-subscriber, OpenTelemetry OTLP (optional)
- **Metrics:** `metrics` + Prometheus exporter at `/metrics`
- **API Docs:** utoipa + Swagger UI at `/swagger-ui`
- **CORS:** tower-http, credentialed, limited to `CORS_ALLOWED_ORIGINS`

## Architecture

This project strictly follows the **Repository Pattern**, split across a Cargo
**workspace** of focused crates so the layers are enforced by the crate graph
(and so editing a handler doesn't recompile the heavy OpenTelemetry stack):

```
Cargo.toml                           # Virtual workspace manifest + [workspace.dependencies]
migrations/                          # Numbered SQL files (001_..022_); applied via sqlx::migrate!
crates/
├── models/        src/lib.rs + *.rs # Domain types and DTOs (auth, user, project, board, column,
│                                    # task, task_history, saved_view, label)
├── auth/          src/lib.rs        # JWT issuance/verification, require_auth middleware, AuthUser
├── cache/         src/lib.rs        # RedisCache wrapper used by repositories
├── observability/ src/lib.rs        # tracing + OTLP init, /health, /livez, /version and /metrics handlers
├── repositories/  src/lib.rs + *.rs # One *_repository.rs per resource — all SQL lives here
│                                    #   (deps: models, cache)
├── api/           src/lib.rs        # build_app() + OpenAPI doc; handlers/ and routes/ submodules
│                  src/handlers/     # Axum handler functions per resource
│                  src/routes/       # Router builders per resource
│                  tests/            # Integration tests; tests/common/mod.rs has shared setup
│                                    #   (deps: models, auth, cache, observability, repositories)
├── server/        src/main.rs       # Binary: DB connection, migrations, Redis, server startup
└── seed/          src/main.rs       # Standalone seed-data binary (cargo run -p seed)
docker-compose.yml                   # Postgres (dev + test, TLS only), Redis, app, one-off `certs`
dev/postgres/                        # make-certs.sh (local CA + server cert into .dev-certs/), pg_hba.conf
dev/neon-database-url.sh             # Neon DATABASE_URL from .env.local (direct, verify-full)
Makefile                             # dev shortcuts: hooks, up, run, run-local, seed-local, run-neon, seed-neon
.githooks/pre-commit                 # rejects unformatted code; enable with `make hooks`
.github/workflows/ci.yml             # Formatting, clippy (warnings fail) and all tests; on PRs and before every deploy
.github/workflows/deploy-staging.yml # Pushes to main: ci.yml, then deploy to Railway staging
.github/workflows/release.yml        # v* tags: ci.yml, approval, Neon restore point, deploy to Railway production
```

Dependency direction is acyclic: `models`/`auth`/`cache`/`observability` are
leaf crates; `repositories` builds on `models`+`cache`; `api` builds on all of
them; `server` is a thin binary over `api`.

### Entities & Relationships

| Entity | Table | Key Fields |
|--------|-------|------------|
| **User** | `users` | `id` (UUID), `name`, `email` (UNIQUE), `password_hash`, `created_at`, `updated_at` |
| **Board** | `boards` | `id` (UUID), `name`, `description`, `default_column_id` (nullable; its **Default Column**, FK with `id` → `columns (id, board_id)`, so never another Board's), `created_at`, `updated_at` |
| **Project** | `projects` | `id` (UUID), `name`, `prefix` (2–5 uppercase letters/digits, UNIQUE; `TUL` reserved; can be changed only while the Project has no Tasks, Deleted ones included), `description`, `created_at`, `updated_at` |
| **Column** | `columns` | `id` (UUID), `name`, `position`, `board_id` (FK → `boards`), `created_at`, `updated_at` |
| **Task** | `tasks` | `id` (UUID), `title`, `description`, `reference_prefix` + `reference_number` (the **Task Reference**, e.g. `WEB-42`; set on create, never change), `reference` (generated `WEB-42`, UNIQUE), `project_id` (FK → `projects`; required, `NULL` only on a Deleted Task whose Project was deleted), `column_id` (nullable FK → `columns`), `position` (the Task's **Position** in its Column: 0, 1, 2… with no gaps; `NULL` outside a Column and on a Deleted Task; not in the Task JSON), `author` (nullable FK → `users`; set from the logged-in user on create, never changes), `assigned_to` (nullable FK → `users`), `estimate` (nullable `double precision`, story points: any number, 0 or more), `deleted_at` (nullable; set when the task is deleted), `created_at`, `updated_at` |
| **TaskHistory** | `task_history` | `id`, `task_id` (FK → `tasks`), `user_id` (nullable FK → `users`; set to `NULL` when the user is deleted), `event_type` (`task_event_type` enum), `old_value` (nullable text), `new_value` (nullable text), `created_at` |
| **SavedView** | `saved_views` | `id`, `name`, `description`, `owner_id` (FK → `users`), `filters` (JSONB), `created_at`, `updated_at` — saved task filters owned by a user |
| **Label** | `labels` | `id` (UUID), `name` (UNIQUE), `color` (nullable), `created_at`, `updated_at` |
| **TaskLabel** | `task_labels` | `task_id` (FK → `tasks`), `label_id` (FK → `labels`) — many-to-many join |
| **TaskReferenceCounter** | `task_reference_counters` | `prefix` (PK), `last_number` — the last Task Reference number given out per prefix; rows are never deleted |
| **RefreshToken** | `refresh_tokens` | `id`, `user_id` (FK → `users`, cascade), `token_hash` (SHA-256, UNIQUE), `expires_at`, `used_at` (set when exchanged at `/auth/refresh`), `revoked_at` (logout / reuse), `created_at` |

- A **Board** has many **Columns**. A **Task** is on a Board only through its Column; **Projects** are not linked to Boards.
- A Board with Columns always has exactly one **Default Column**; without Columns it has none (TUL-048). The first Column becomes the default, and deleting the default passes it to the leftmost one left (lowest `position`, then `created_at`, then `id`). Reads take an empty `default_column_id` to mean the leftmost Column, because the previous release can leave it empty (ADR 0008). Every write that adds, changes or deletes a Column, or changes the default, locks the Board row first, through `crates/repositories/src/default_column.rs`.
- A **Project** has many **Tasks**, and every Task has a Project (`POST /tasks` requires `project_id`). A Project that still has Tasks can't be deleted (`409`) and can't change its prefix (`409`); once it only has Deleted Tasks it can, and they keep their Task Reference with `project_id = NULL`.
- A **Task Reference** (`WEB-42`) is the prefix of the Project the Task was created in plus the next number of that prefix's counter, assigned in the same statement as the insert so concurrent creates can't collide. It never changes (not on a change of Project or a Move) and is never reused (see `docs/adr/0004-task-references-use-the-project-prefix.md`).
- A **Task** optionally lives in a **Column** (Kanban placement) has an optional **Author** and an optional **Assignee** (both **Users**).
- Tasks in a Column have a **Position** that Users control (TUL-002, `docs/adr/0005-task-positions-are-contiguous-integers.md`). A Task created in or moved to a Column without a Position goes to the bottom; deleting a Task or moving it out closes the gap. Changing a Task's Position within its Column is not a Move: no History Event, no `updated_at` change. Every write that adds, removes or reorders Tasks in a Column goes through `crates/repositories/src/task_positions.rs`, which locks the Column rows before the Task rows.
- **Auth sessions:** login/register issue a 15-minute access JWT (sent as `Authorization: Bearer`) and a 30-day refresh token in an httpOnly, `SameSite=Strict`, `Path=/auth` cookie. Each refresh token works once: `/auth/refresh` marks it used and issues a new one. Presenting a used token again revokes every refresh token of that user (likely theft). `require_auth` never touches the DB, so revocation takes effect when the access token expires.
- A **Task** has an optional **Estimate** in story points, any number from 0 up (`crates/models/src/estimate.rs`, mirrored by a `CHECK` in the database). Handlers whose body can hold one take `EstimateJson` instead of `Json`, so an invalid one gets `400` saying what is allowed. In a Saved View's `estimate` Filter, `null` in the list matches Tasks with no estimate.
- Deleting a **Task** marks it deleted (`deleted_at`) instead of removing the row, so its history survives. Every task query must filter `deleted_at IS NULL`; a deleted task behaves as not found everywhere except `GET /tasks/{id}/history` (see `docs/adr/0001-deleted-tasks-are-kept.md`).
- **TaskHistory** records a task's life — written by the task create, update, delete and move handlers. Event types: `task_created`, `task_deleted`, `title_changed`, `description_changed`, `column_changed`, `assignment_changed`, `project_changed`, `estimate_changed` (snake_case in the database, PascalCase such as `TaskCreated` in JSON and the `?event_type=` filter). Label changes are **not** recorded.
- A **Task** can have many **Labels** and vice versa via `task_labels` (many-to-many). Deleting a task or label cascades to the join rows.

### API Endpoints

Public:

| Method | Path | Description |
|--------|------|-------------|
| GET | `/health` | Health check that also pings the DB (`503` if unreachable) |
| GET | `/livez` | Liveness check that never touches the DB; use it for uptime monitors so they don't keep Neon awake |
| GET | `/version` | Release (tag) and Git commit the server was built from (`null` locally); the deploy workflows check it |
| GET | `/metrics` | Prometheus metrics (off when `METRICS_ENABLED=false`, as in production) |
| GET | `/swagger-ui` | OpenAPI / Swagger UI (off when `API_DOCS_ENABLED=false`, as in production) |
| POST | `/auth/register` | Register a new user (the only way to create one); returns an access JWT and sets the `refresh_token` cookie. 403 while registration is closed (`REGISTRATION_ENABLED`) |
| POST | `/auth/login` | Log in; returns an access JWT and sets the `refresh_token` cookie |
| POST | `/auth/refresh` | Exchange the `refresh_token` cookie for a new access JWT and a new cookie |
| POST | `/auth/logout` | Revoke the current refresh token and clear the cookie |
| GET | `/auth/me` | Current user (requires JWT) |
| POST | `/auth/logout-all` | Revoke all of the current user's refresh tokens (requires JWT) |

Protected (require `Authorization: Bearer <jwt>`):

| Method | Path | Description |
|--------|------|-------------|
| GET / GET / PUT / DELETE | `/users`, `/users/{id}` | List / read / update / delete users (no create — users are created only via `POST /auth/register`). Users can only update or delete themselves; anyone else gets `403` |
| GET | `/users/{id}/tasks` | List tasks assigned to a user |
| GET / POST / GET / PUT / DELETE | `/projects`, `/projects/{id}` | Project CRUD |
| GET | `/projects/{id}/tasks` | One page of a project's tasks, newest first, as `{ tasks, total }` (`?limit=` default 20, capped at 100; `?offset=` default 0; `?q=` keeps only tasks whose title or Task Reference contains it, ignoring case; `?board_id=` keeps only tasks in a Column of that Board and `?column_id=` only those in that Column, and all given must match; `400` when negative, `limit=0` or an id isn't a UUID), each with `column_name`, `board_id` and `board_name` (`null` when in no Column); not cached |
| GET / POST / GET / PUT / DELETE | `/boards`, `/boards/{id}` | Board CRUD; `PUT` can set `default_column_id` (`422` if it isn't one of the Board's Columns) |
| GET / POST / GET / PUT / DELETE | `/tasks`, `/tasks/{id}` | Task CRUD |
| GET | `/tasks/by-reference/{reference}` | Read a task by its Task Reference (`WEB-42`, case-insensitive; not cached) |
| GET | `/tasks/{id}/history` | Task change history |
| GET / POST | `/boards/{board_id}/columns` | List / create columns for a board |
| GET / PUT / DELETE | `/boards/{board_id}/columns/{column_id}` | Column read / update / delete |
| GET | `/boards/{board_id}/columns/{column_id}/tasks` | List tasks in a column |
| PUT | `/tasks/{task_id}/move` | Move a Task to a Column, or change its Position within its own Column (body: `{ "column_id": ..., "before_task_id"?: ... }`; without `before_task_id` it goes to the bottom; `409` if `before_task_id` isn't in that Column) |
| GET / POST / GET / PUT / DELETE | `/saved-views`, `/saved-views/{id}` | Saved View CRUD (scoped to the owner) |
| GET | `/saved-views/{id}/tasks` | Execute a Saved View and return matching tasks |
| GET / POST / GET / PUT / DELETE | `/labels`, `/labels/{id}` | Label CRUD |
| GET / POST / DELETE | `/tasks/{task_id}/labels[/{label_id}]` | Task ↔ label associations |

See `/swagger-ui` for the authoritative, generated spec.

### Layer Responsibilities

| Layer | Location | Responsibility |
|-------|----------|---------------|
| **Models** | `crates/models/` | Domain types, DTOs. Derive `Serialize`, `Deserialize`, `FromRow`, and `ToSchema` (utoipa) as needed. |
| **Repositories** | `crates/repositories/` | All database queries live here. Each repository takes a `PgPool` (and an optional `RedisCache`) and exposes async methods returning `Result<T, sqlx::Error>`. |
| **Handlers** | `crates/api/src/handlers/` | Axum handler functions. Extract state (`Arc<Repository>`), path params, and JSON bodies. Map repo results to HTTP responses. Annotate with `#[utoipa::path(...)]` for OpenAPI. |
| **Routes** | `crates/api/src/routes/` | Build `axum::Router` with route paths, methods, and shared state. Wired into `build_app()` in `crates/api/src/lib.rs`. |
| **Auth** | `crates/auth/` | `require_auth` middleware verifies the JWT and injects `AuthUser` into request extensions. |
| **Cache** | `crates/cache/` | `RedisCache` is passed to repositories; cache misses fall back to the DB transparently. Writes delete stale keys; shared task keys live in `crates/repositories/src/cache_keys.rs` (see `docs/redis-caching.md`). |

### Adding a New Resource

When adding a new resource (e.g., `Tag`, `Comment`), follow this pattern:

1. **Model** — Create `crates/models/src/<resource>.rs` with the domain struct and any Create/Update DTOs. Re-export from `crates/models/src/lib.rs`. Derive `ToSchema` if the type appears in handler signatures.
2. **Migration** — Add a new SQL file in `migrations/` with the next sequence number (e.g., `011_create_<resource>.sql`). It is picked up automatically by `sqlx::migrate!` (in `crates/api/src/migrations.rs`) — no code change needed. Migrations are immutable once committed; create a new file to alter applied schema. Check it against the rules in `docs/adr/0008-rollbacks-run-older-code-on-the-newer-schema.md`: the previous release must keep working on the new schema.
3. **Repository** — Create `crates/repositories/src/<resource>_repository.rs` implementing CRUD methods, with its column list in `row_columns.rs`. Add the table and its endpoints to `a_running_server_keeps_working_when_columns_are_added` in `crates/api/tests/migrations_test.rs`. Re-export from `crates/repositories/src/lib.rs`. Wire into `build_app()` in `crates/api/src/lib.rs`.
4. **Handlers** — Create `crates/api/src/handlers/<resource>_handler.rs` with Axum handler functions and `#[utoipa::path(...)]` annotations. Re-export from `crates/api/src/handlers/mod.rs`. Add each handler to the `paths(...)` list in `crates/api/src/lib.rs::ApiDoc`.
5. **Routes** — Create `crates/api/src/routes/<resource>_routes.rs` returning a `Router`. Merge it into the appropriate (public vs protected) group in `build_app()`.

### Conventions

- Repositories are shared across handlers via `Arc<Repository>` passed as Axum state.
- Route path parameters use `{param}` syntax (Axum 0.8).
- Handlers return `Result<impl IntoResponse, StatusCode>`.
- Use `sqlx::query_as` for typed queries — no compile-time checked macros (no `DATABASE_URL` at build time).
- Queries name their columns, from the lists in `crates/repositories/src/row_columns.rs` — never `SELECT *` or `RETURNING *`, which fail on a running server once a migration adds a column (ADR 0008). A new field on a row type goes into its list too.
- Update DTOs (`Update*`) tell "left out" (keep) from `null` with the helpers in `crates/models/src/update_field.rs` (TUL-030): a field that can be emptied (an Assignee, a Label's colour) is an `UpdateField<T>` (`Keep | Clear | Set`), and a field that can't be emptied is an `Option<T>` with `deserialize_with = "reject_null"`, so `null` gets `422` instead of being ignored. Never use a plain `Option<T>` in an update DTO. In SQL, bind `is_change()` and `new_value()` and write `CASE WHEN $n THEN $m ELSE col END`.
- Migrations are applied at startup by `api::run_migrations(&pool)` (`crates/api/src/migrations.rs`, also used by the tests; it accepts a database with newer migrations, so a rollback can start; the path is relative to the crate, and the `migrations/` dir stays at the workspace root) and tracked in the `_sqlx_migrations` table.
- Protected routes go under the `require_auth` middleware group in `build_app()`. Public routes (health, metrics, swagger, auth endpoints) go in the public group.

## Database

PostgreSQL runs in Docker. Two instances:

```sh
docker compose up -d   # starts db (5432), db-test (5433), redis (6379)
```

| Service | Port | Database |
|---------|------|----------|
| `db` (dev) | 5432 | `tulsi_test_db` |
| `db-test` | 5433 | `tulsi_test_db_test` |
| `redis` | 6379 | — |

Both Postgres containers require TLS, like Neon in production: a one-off `certs` service creates a local-only CA and server certificate in the git-ignored `.dev-certs/` (`dev/postgres/make-certs.sh`), and `dev/postgres/pg_hba.conf` refuses plain connections. Local URLs use `sslmode=verify-full&sslrootcert=<repo>/.dev-certs/ca.crt`.

Defaults (overridable via env):
- `DATABASE_URL` — defaults to `postgres://db_user_test:12345@localhost:5432/tulsi_test_db?sslmode=verify-full&sslrootcert=<repo>/.dev-certs/ca.crt` (absolute path, built from `CARGO_MANIFEST_DIR`)
- `TEST_DATABASE_URL` — defaults to `postgres://db_user_test:12345@localhost:5433/tulsi_test_db_test?sslmode=verify-full&sslrootcert=<repo>/.dev-certs/ca.crt` (`common::test_database_url()`)
- `REDIS_URL` — optional; unset means run without cache
- `TEST_REDIS_URL` — Redis for the cache tests; defaults to `redis://localhost:6379/15`
- `JWT_SECRET` — in a debug build, unset falls back to the public `api::DEV_JWT_SECRET` (`dev-secret-change-me`) with a warning
- **Required in release builds:** `DATABASE_URL` and `JWT_SECRET`. A release build (the Docker image, so staging and production) refuses to start when either is unset, empty or the public default (`crates/server/src/required_setting.rs`, TUL-057). Add any new setting that's unsafe to forget there.
- `OTEL_EXPORTER_OTLP_ENDPOINT` — optional; unset disables OTLP export
- `COOKIE_SECURE` — defaults to `true`; set `false` only for plain-http local clients that won't send `Secure` cookies to localhost
- `METRICS_ENABLED` / `API_DOCS_ENABLED` — default `true` (unset logs a warning; `make run` sets both to `true`); `false` removes `/metrics` / the API docs (`/swagger-ui`, `/api-docs/openapi.json`) from the app (`api::ExposedEndpoints`). Production sets both to `false` (`docs/adr/0006-production-turns-off-metrics-and-api-docs.md`)
- `REGISTRATION_ENABLED` — registration is **closed unless this is `true`**: otherwise `POST /auth/register` answers `403 {"error": "Registration is closed."}` and creates no User (`AuthConfig::registration_open`). Log in and existing Users are unaffected. `make run` and docker compose set it to `true`; production leaves it unset so strangers can't create accounts
- `CORS_ALLOWED_ORIGINS` — comma-separated frontend origins allowed to send credentials; defaults to `http://localhost:5173`, the web client's pinned dev origin (its `vite.config.ts` uses `strictPort`)
- `PORT` — defaults to `8080`

## Running the Project

```sh
docker compose up -d
cargo run -p server
```

The server listens on `http://0.0.0.0:8080`. Swagger UI: `http://localhost:8080/swagger-ui`.

## Testing

Integration tests live under `crates/api/tests/` and use the dedicated `db-test` instance on port 5433. The shared helper `crates/api/tests/common/mod.rs` exposes:

- `setup_test_db()` — connects, applies migrations via `api::run_migrations`, and truncates all tables before each test. Uses a Postgres advisory lock on a single-connection pool to serialize tests across binaries running in parallel.
- `setup_test_app()` — returns a `Router` backed by the test pool, without a cache.
- `setup_cached_test_app()` — same, plus a real Redis (`TEST_REDIS_URL`, default `redis://localhost:6379/15`, flushed per test). Used by `http_cache_test.rs`.
- `authed_server()` / `fake_authed_server()` — `TestServer` pre-loaded with an `Authorization: Bearer` header.
- `auth_token()` / `mint_token()` — JWT helpers.

```sh
cargo test --workspace
```

The `ci` workflow (`.github/workflows/ci.yml`) runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` on every pull request, and before every deploy, against `db-test` and `redis` from `docker-compose.yml`. Any clippy warning fails it, so run all three before pushing.

## Guidelines for AI Agents

- **Use the domain vocabulary in `../../tulsi-home/GLOSSARY.md`** (the Tulsi Home Repo, checked out beside this repo's parent folder; if you cloned this repo alone, read it at https://github.com/teooliver/tulsi-home/blob/main/GLOSSARY.md). Name things with its canonical terms in code, docs and responses, and avoid the synonyms it lists.

- **Always follow the Repository Pattern.** Never put SQL queries in handlers or route files.
- **Do not introduce ORMs.** Use SQLx directly.
- **Keep handlers thin.** They should only extract inputs, call the repository, and map results to HTTP responses.
- **Use `Arc<T>` for sharing repositories** via Axum's `State` extractor.
- **Postgres and Redis run in Docker.** Any new infrastructure dependencies should be added to `docker-compose.yml`.
- **Do not use `sqlx::query!` macros** (compile-time checked queries). Use `sqlx::query_as` or `sqlx::query` — there is no build-time database connection configured.
- **Never edit a migration that has already been committed.** Add a new numbered migration file to evolve the schema. `sqlx::migrate!` validates checksums against `_sqlx_migrations`.
- **Formatting:** run `cargo fmt --all` before every commit. The code uses rustfmt's default style (there is no `rustfmt.toml`); the pre-commit hook and the `ci` workflow reject anything else.
- **Naming:** files use `snake_case`. Structs use `PascalCase`. Follow the existing `<resource>_repository.rs`, `<resource>_handler.rs`, `<resource>_routes.rs` pattern.
- **Error handling:** Repositories return `Result<T, sqlx::Error>`. Handlers map errors to appropriate `StatusCode` values.
- **OpenAPI:** new handlers must be annotated with `#[utoipa::path(...)]` and registered in `crates/api/src/lib.rs::ApiDoc`.
- **Auth:** new endpoints are protected by default — merge into the protected group in `build_app()`. Only add to public if the route is genuinely unauthenticated (health, metrics, swagger, auth).
- **No `.env` files in the repo.** Use environment variables or hardcoded defaults for local development.
- **Keep `AGENTS.md` up to date.** After making structural changes (new entities, endpoints, migrations, architectural decisions), update this file to reflect the current state of the project.
