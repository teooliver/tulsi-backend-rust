# Observability

Structured logs, distributed traces and Prometheus metrics for the Tulsi Rust backend. All of it lives in the `observability` crate (`crates/observability/src/lib.rs`).

## How it fits together

- **Startup:** `crates/server/src/main.rs` calls `observability::init_observability()` first. It installs the global Prometheus recorder, sets up the `tracing` subscriber (log filter, pretty or JSON output) and, when `OTEL_EXPORTER_OTLP_ENDPOINT` is set, OTLP export of traces and metrics. It returns an `Observability` value holding the `PrometheusHandle` and the OTLP providers.
- **Per request:** `build_app()` in `crates/api/src/lib.rs` wraps every route in two layers:
  - `TraceLayer` (tower-http) opens a span per request and logs its start and finish (status, latency) at `debug`. With OTLP enabled, every `tracing` span is also exported as an OpenTelemetry span.
  - `track_http_metrics` records the RED metrics below.
- **Shutdown:** on Ctrl-C or SIGTERM the server stops accepting connections, lets in-flight requests finish, then calls `Observability::shutdown()` to flush buffered spans and metrics to the OTLP endpoint.

## Metrics

| Metric | Type | Labels |
|---|---|---|
| `http_requests_total` | counter | `method`, `route`, `status` |
| `http_request_duration_seconds` | histogram (buckets 5 ms … 10 s) | `method`, `route`, `status` |
| `cache_lookups_total` | counter | `key` (key pattern, ids replaced by `{id}`), `result` (`hit` / `miss` / `error`) |

`cache_lookups_total` is recorded by `RedisCache::get` (`crates/cache/src/lib.rs`), so it only appears when Redis is configured. See `docs/redis-caching.md` for a hit-rate query.

`route` is the route template (`/tasks/{id}`), never the raw path, so IDs don't create new series. Requests that match no route get `route="unmatched"`. Requests rejected by `require_auth` are still recorded under their route, with `status="401"`.

To add a metric, call the `metrics` macros (`metrics::counter!`, `histogram!`, `gauge!`) anywhere. They record into the global Prometheus recorder. Histograms need buckets in `observability::prometheus_builder()`, otherwise they're rendered as summaries.

These metrics are exported **only through `/metrics`** (Prometheus pull). The OTLP meter provider is set up but nothing records into it yet.

## Endpoints

- `GET /metrics`: Prometheus text format. Scrape this.
- `GET /health`: runs `SELECT 1`. Returns `200 ok`, or `503` when the database is unreachable.
- `GET /livez`: returns `200 ok` without touching the database.
- `GET /version`: returns the release (tag) and Git commit the server was built from, as JSON. Both are `null` in a local build. Doesn't touch the database. See [Which version is running](docs/deployment.md#which-version-is-running).

All four are public (no JWT). `/metrics` can be turned off with `METRICS_ENABLED=false`, which production does: nothing scrapes it there yet. The local Prometheus (`observability/`) and the homelab one scrape servers that leave it on. When turned off, `/metrics` answers like any unknown path (401 without a token, 404 with one).

### `/livez` and `/health`

The two answer different questions.

**`/livez`: "Is the server process running?"** It does no work: if the server
is up and handling requests, it answers `200 ok`. It doesn't touch Postgres,
Redis or anything else.

- **What a failure means:** no answer, or a timeout, means the server is down,
  crashed or stuck. Restarting it is the right fix.
- **Who calls it:** things that check often, like an uptime monitor (every
  1–5 minutes) or a host's continuous check.
- **Why it matters here:** it's free to call. Neon can still scale to zero
  after 5 minutes without queries, because `/livez` never wakes it.

**`/health`: "Can the server actually do its job?"** It runs a query, so it
fails if the database is unreachable: Neon is down, the password is wrong, TLS
is broken, or the Free plan's compute hours ran out. The server is running,
but every real request would fail.

- **What a failure means:** `503` means the app is up but broken. Restarting
  the server usually won't help, because the problem is the database or the
  connection to it.
- **Who calls it:** checks that run rarely and need to know the whole path
  works. The main one is Railway's deploy check: before switching traffic to a
  new version, Railway calls `/health`. If the new version can't reach Neon
  (say a bad `DATABASE_URL`), the deploy stops and the old version keeps
  running (see `docs/deployment.md`).
- **The cost:** each call wakes Neon, so it shouldn't be called every few
  minutes. Neon's Free plan includes 100 compute hours a month, and a check
  that keeps it awake around the clock uses about 182.

| | `/livez` | `/health` |
|---|---|---|
| Checks | Server process | Server **and** database |
| Touches Postgres | No | Yes (`SELECT 1`) |
| Wakes Neon | No | Yes |
| Use for | Frequent checks (uptime monitors) | Rare checks (Railway's deploy check, debugging) |
| Failure means | Server is down | Server is up, but the database is unreachable |

These names follow a Kubernetes convention. "Liveness" (`livez`) means "is it
alive, or should it be restarted?". "Readiness" (often `readyz`) means "can it
serve traffic right now?". `/health` plays the readiness role. It keeps its
name because it existed first and the docs and Railway's deploy check use it.

`crates/api/tests/http_health_test.rs` checks the difference: with a database
that doesn't exist, `/livez` answers `200` and `/health` answers `503`.

## Environment variables

| Variable | Purpose | Default |
|---|---|---|
| `RUST_LOG` | Log level filter | `info,sqlx=warn,tower_http=debug` |
| `LOG_FORMAT` | Set to `json` for JSON logs | pretty (human-readable) |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | OTLP gRPC endpoint (e.g. `http://localhost:4317`) | disabled |

## Connecting to Grafana

- **Metrics:** have Prometheus (or Grafana Alloy) scrape `/metrics`.
- **Traces:** set `OTEL_EXPORTER_OTLP_ENDPOINT` and spans go to Tempo.
- **Logs:** set `LOG_FORMAT=json` and have a collector such as Grafana Alloy ship stdout to Loki.

## Tests

Test binaries share one global recorder through `common::prometheus_handle()`, so `/metrics` in a test app shows what was recorded. Counters accumulate across the tests in one binary. Assert that series exist, not exact counts (see `crates/api/tests/http_metrics_test.rs`).

## Known gaps

See `docs/improvements.md`: incoming trace context isn't propagated, and nothing has spans below the request level.
