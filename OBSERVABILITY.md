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
