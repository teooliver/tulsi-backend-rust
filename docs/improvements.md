# Improvements backlog

Known weaknesses we've chosen not to fix yet. Each entry says what's wrong, why it matters, and roughly what a fix looks like, so it can be picked up without re-investigating. Remove an entry once it's done.

## Users can edit and delete other Users

**Problem:** `PUT /users/{id}` and `DELETE /users/{id}` only check that the caller is logged in. Any User can rename another User, change their email, or delete their account.

**Why it matters:** Changing someone's email takes over their account, because login is by email. Deleting a User removes someone else's account and clears their task assignments.

**Fix:** In `update_user` and `delete_user` (`crates/api/src/handlers/user_handler.rs`), compare the path `id` with the caller's `AuthUser.user_id` and return `403 Forbidden` when they differ. Saved Views already scope access to their owner the same way. If admins should be able to manage other Users, that needs roles first. A cleaner option may be to replace these with `PUT /auth/me` and `DELETE /auth/me`, which can only act on the caller.

**Context:** Noted when `POST /users` was removed in favour of `/auth/register`, the only way to create a User now.

## Server starts without `JWT_SECRET`

**Problem:** When `JWT_SECRET` is unset, `crates/server/src/main.rs` logs a warning and signs tokens with `api::DEV_JWT_SECRET`, which is public in this repo.

**Why it matters:** A deployment that forgets the variable still runs, and anyone can forge a token for any User. The warning is easy to miss in production logs.

**Fix:** Refuse to start in release builds (`#[cfg(not(debug_assertions))]`, or an explicit `APP_ENV=production`) when `JWT_SECRET` is missing, and keep the warning plus fallback for `cargo run`. It's also worth rejecting secrets that are too short.

**Context:** For now we chose to warn only, so local setup stays unchanged.

## Refresh cookie relies on SameSite for CSRF protection

**Problem:** `/auth/refresh` and `/auth/logout` are authenticated only by the `refresh_token` cookie. Cross-site request forgery is blocked solely by `SameSite=Strict`.

**Why it matters:** That works while the frontend and API share a site (`app.example.com` and `api.example.com`, or localhost ports). Hosting them on unrelated domains would need `SameSite=None`, and the endpoints would then be open to CSRF.

**Fix:** If a cross-site deployment is ever needed, add a CSRF token (for example a double-submit cookie checked against an `X-CSRF-Token` header) to the cookie-authenticated endpoints, or check the `Origin` header against `CORS_ALLOWED_ORIGINS`.

**Context:** Chosen with the httpOnly refresh cookie design.

## Used and expired refresh tokens are never deleted

**Problem:** Every refresh creates a row in `refresh_tokens`. Used, revoked and expired rows stay until their user is deleted.

**Why it matters:** The table grows by one row per refresh per session, which is roughly one every 15 minutes while a user is active. Lookups stay fast (`token_hash` is unique and indexed), but the table keeps growing.

**Fix:** Periodically run `DELETE FROM refresh_tokens WHERE expires_at < NOW() - INTERVAL '1 day'` from a background task or a cron job. Keep used rows until they expire, because reuse detection needs them.

## Traces stop at the request span

**Problem:** The server doesn't read the incoming `traceparent` header, so each request starts a new trace instead of joining the caller's (for example the web client's). Below the request span there are no spans: repositories, SQL queries and Redis calls aren't instrumented.

**Why it matters:** In Tempo you see that a request was slow but not which query made it slow, and you can't follow one user action from the frontend through to the API.

**Fix:** Set `opentelemetry_sdk::propagation::TraceContextPropagator` as the global propagator in `init_observability()`. Give `TraceLayer` a `make_span_with` that extracts the context from the request headers and calls `span.set_parent(...)` (from `tracing_opentelemetry::OpenTelemetrySpanExt`). Add `#[tracing::instrument(skip(self))]` to repository methods so each query gets a child span.

**Context:** Noted when RED metrics and graceful telemetry shutdown were added.

## A cache read can refill a stale value

**Problem:** Cache-aside with delete-on-write has a race. A read misses, queries Postgres, and before it calls `SET`, a write commits and deletes the key. The read then stores the old value, which is served until the 60-second TTL expires.

**Why it matters:** Rare (the read must stall between its query and its `SET` while a write lands), but when it happens a user sees an old version of a task or list for up to a minute, and a refresh doesn't fix it.

**Fix:** Options, cheapest first: lower the TTL for task lists; delete the keys a second time shortly after the write ("delayed double delete", e.g. a `tokio::spawn` with a 500 ms sleep); or version keys (a per-resource generation counter in Redis, bumped on write, included in the key) so stale refills land under a key nobody reads anymore.

**Context:** Noted when cache invalidation for task writes and parent deletes was fixed and covered by `http_cache_test.rs` (see `docs/redis-caching.md`).

## Requests pay cache timeouts during a Redis outage

**Problem:** While Redis is down, every cached read waits for its `GET` and `SET` to time out (200 ms each) before falling back to Postgres.

**Why it matters:** Requests stay correct and finish, but each cached read gets 200–400 ms slower for as long as the outage lasts.

**Fix:** Add a small circuit breaker to `RedisCache`: after a few consecutive failures, skip Redis entirely for a few seconds, then let one request probe it. Upgrading the redis crate (0.27 → current) is also worth doing: newer versions fix the retry backoff calculation that made the defaults so slow.

**Context:** Noted when connection and per-operation timeouts were added (see "When Redis is down" in `docs/redis-caching.md`).

## No index on `tasks.project_id`

**Problem:** `GET /projects/{id}/tasks` filters on `tasks.project_id`, which has no index (Postgres doesn't index foreign keys on its own), so each call scans the live tasks, twice since TUL-039: once to count them and once for the page.

**Why it matters:** The list stopped being cached in TUL-022, so every visit to a Project's page runs this query. Cheap at today's size, but it grows with the total number of tasks, not with the Project's.

**Fix:** Add a migration with `CREATE INDEX idx_tasks_project_live ON tasks (project_id, created_at DESC, id DESC) WHERE deleted_at IS NULL;`, and check the plan with `EXPLAIN ANALYZE` before and after.

**Context:** Noted when `GET /projects/{id}/tasks` gained Column and Board names and lost its cache (TUL-022).
