# Tulsi Rust Backend

Axum + sqlx + Postgres backend for the Tulsi project management app. Provides JWT-authenticated CRUD APIs for tasks, projects, boards, columns, saved views, labels, and users, with Swagger UI for interactive docs.

## Quick start with a Dev Container

The fastest way in: open the repo in a [Dev Container](https://containers.dev)-aware
editor (VS Code with the *Dev Containers* extension, or GitHub Codespaces) and
choose **Reopen in Container**. This builds a Rust toolchain container wired to
the Postgres, test-Postgres, and Redis services, with `DATABASE_URL`,
`TEST_DATABASE_URL`, and `REDIS_URL` already set. Once it finishes, just run:

```bash
cargo run -p server   # then open http://localhost:8080/swagger-ui/
cargo test --workspace
```

The manual setup below is for working without a dev container.

## Prerequisites

- Rust (stable, edition 2024)
- Docker + Docker Compose (for Postgres + Redis)

## 1. Start dependencies

Bring up Postgres (port 5432), the test DB (5433), and Redis (6379):

```bash
docker compose up -d db db-test redis
```

To run the full stack (app included) in Docker instead:

```bash
docker compose up -d
```

## 2. Run the server locally

Migrations run automatically on startup.

```bash
cargo run -p server
```

Default environment (overridable). `DATABASE_URL` and `JWT_SECRET` have defaults only in debug builds (`cargo run`); a release build, such as the Docker image, refuses to start without them:

- `DATABASE_URL` — `postgres://db_user_test:12345@localhost:5432/tulsi_test_db?sslmode=verify-full&sslrootcert=<repo>/.dev-certs/ca.crt`. Local Postgres requires TLS like production; `docker compose up` creates the certificates in `.dev-certs/`.
- `REDIS_URL` — `redis://localhost:6379` (optional; app runs without it)
- `JWT_SECRET` — `dev-secret-change-me`, with a startup warning
- `COOKIE_SECURE` — `true` (the `refresh_token` cookie is `Secure`)
- `METRICS_ENABLED` — `true` (`/metrics` is served; production sets `false`). Unset logs a warning; `make run` sets it
- `API_DOCS_ENABLED` — `true` (`/swagger-ui` and `/api-docs/openapi.json` are served; production sets `false`). Unset logs a warning; `make run` sets it
- `REGISTRATION_ENABLED` — unset: registration is closed (`POST /auth/register` answers 403). `true` opens it; `make run` sets it
- `CORS_ALLOWED_ORIGINS` — `http://localhost:5173` (where `tulsi-web` always runs in dev)
- `PORT` — `8080`

The server listens on `http://localhost:8080`.

## 3. Swagger UI

With the server running, open:

```
http://localhost:8080/swagger-ui/
```

Raw OpenAPI spec:

```
http://localhost:8080/api-docs/openapi.json
```

## 4. Initial curl checks

### Health

```bash
curl http://localhost:8080/health   # checks the database too
curl http://localhost:8080/livez    # process only; for uptime monitors
curl http://localhost:8080/version  # release and commit it was built from; null locally
```

### Register a user

```bash
curl -X POST http://localhost:8080/auth/register \
  -H "Content-Type: application/json" \
  -d '{"name":"Teo","email":"teo@example.com","password":"hunter2hunter2"}'
```

The response contains a `token` (an access token, valid for 15 minutes) and sets an httpOnly `refresh_token` cookie. Export the token for the next calls:

```bash
TOKEN=$(curl -s -X POST http://localhost:8080/auth/login \
  -H "Content-Type: application/json" \
  -d '{"email":"teo@example.com","password":"hunter2hunter2"}' \
  | jq -r .token)
```

### Refresh the access token

Save the cookie at login with `-c`, then exchange it with `-b`. (curl may not send `Secure` cookies over plain http; run the server with `COOKIE_SECURE=false` for this.)

```bash
curl -s -c cookies.txt -X POST http://localhost:8080/auth/login \
  -H "Content-Type: application/json" \
  -d '{"email":"teo@example.com","password":"hunter2hunter2"}' > /dev/null
TOKEN=$(curl -s -b cookies.txt -c cookies.txt -X POST http://localhost:8080/auth/refresh | jq -r .token)
```

### Current user

```bash
curl http://localhost:8080/auth/me \
  -H "Authorization: Bearer $TOKEN"
```

### List tasks (protected)

```bash
curl http://localhost:8080/tasks \
  -H "Authorization: Bearer $TOKEN"
```

### Create a project

```bash
curl -X POST http://localhost:8080/projects \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name":"My Project"}'
```

## 5. Tests

```bash
cargo test --workspace
```

The integration tests live in `crates/api/tests/` and use the `db-test` instance on port 5433. The cache tests (`http_cache_test.rs`) also need Redis on 6379 (`TEST_REDIS_URL`, see `docs/redis-caching.md`). See `docs/test-database.md` for why tests need a separate DB and how they serialize against each other.

## Workspace layout

The backend is split into focused crates under `crates/` to keep compile times
down (editing a handler doesn't recompile the OpenTelemetry stack) and boundaries
clear:

| Crate | Responsibility |
|-------|----------------|
| `models` | Domain types & DTOs (serde / sqlx `FromRow` / utoipa `ToSchema`) |
| `auth` | JWT creation, `require_auth` middleware, `AuthUser` extractor |
| `cache` | `RedisCache` wrapper |
| `observability` | tracing + OTLP init, `/health`, `/livez`, `/version` and `/metrics` handlers |
| `repositories` | All SQL; one `*_repository.rs` per resource (deps: `models`, `cache`) |
| `api` | Axum handlers, routes, `build_app()`, OpenAPI doc; hosts integration tests |
| `server` | Thin binary: config, migrations, Redis wiring, serves `api::build_app()` |
| `seed` | Standalone DB seeding binary (`make seed-local` or `make seed-neon`) |

## Useful files

- `OPENAPI.md` — why we use utoipa and how to generate TS types on the frontend
- `OBSERVABILITY.md` — Prometheus / OpenTelemetry setup, and `/livez` vs `/health`
- `AGENTS.md` — project conventions
