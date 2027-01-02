use std::time::Instant;

use axum::{
    Json,
    extract::{MatchedPath, Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_sdk::{metrics::SdkMeterProvider, trace::SdkTracerProvider};
use sqlx::PgPool;
use tracing_subscriber::{EnvFilter, Registry, fmt, layer::SubscriberExt, util::SubscriberInitExt};

/// Counter of finished HTTP requests, labelled by `method`, `route` and `status`.
pub const HTTP_REQUESTS_TOTAL: &str = "http_requests_total";
/// Histogram of HTTP request durations in seconds, labelled like [`HTTP_REQUESTS_TOTAL`].
pub const HTTP_REQUEST_DURATION_SECONDS: &str = "http_request_duration_seconds";

/// Latency buckets (seconds) for [`HTTP_REQUEST_DURATION_SECONDS`]. Without
/// buckets the Prometheus exporter renders histograms as summaries, which
/// can't be aggregated across instances.
const HTTP_DURATION_BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// Route label for requests that matched no route (404s), so random paths
/// can't create unbounded label values.
const UNMATCHED_ROUTE: &str = "unmatched";

/// Everything `init_observability()` set up that the server needs later:
/// the handle that renders `/metrics`, and the OTLP providers to flush on exit.
pub struct Observability {
    pub prometheus_handle: PrometheusHandle,
    otel: Option<OtelProviders>,
}

struct OtelProviders {
    tracer: SdkTracerProvider,
    meter: SdkMeterProvider,
}

impl Observability {
    /// Flush buffered spans and metrics to the OTLP endpoint and stop the
    /// exporters. Call once, after the server has stopped serving requests.
    /// Does nothing when OTLP export is disabled.
    pub async fn shutdown(self) {
        let Some(otel) = self.otel else { return };
        // The SDK's shutdown blocks until the final export finishes, so keep
        // it off the async worker threads.
        let result = tokio::task::spawn_blocking(move || {
            if let Err(e) = otel.tracer.shutdown() {
                eprintln!("failed to shut down OTLP tracer provider: {e}");
            }
            if let Err(e) = otel.meter.shutdown() {
                eprintln!("failed to shut down OTLP meter provider: {e}");
            }
        })
        .await;
        if let Err(e) = result {
            eprintln!("OTLP shutdown task failed: {e}");
        }
    }
}

/// A Prometheus builder with this app's histogram buckets. Install it as the
/// global recorder (`install_recorder()`) so the `metrics` macros record into it.
pub fn prometheus_builder() -> PrometheusBuilder {
    PrometheusBuilder::new()
        .set_buckets_for_metric(
            Matcher::Full(HTTP_REQUEST_DURATION_SECONDS.to_string()),
            HTTP_DURATION_BUCKETS,
        )
        .expect("HTTP duration buckets are not empty")
}

/// Initialize the full observability stack: tracing, metrics, and optionally OTLP export.
pub fn init_observability() -> Observability {
    // Prometheus metrics recorder
    let prometheus_handle = prometheus_builder()
        .install_recorder()
        .expect("failed to install Prometheus recorder");

    // Env filter: defaults to info, configurable via RUST_LOG
    let env_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn,tower_http=debug"));

    // JSON or pretty format based on env
    let json_logging = std::env::var("LOG_FORMAT")
        .map(|v| v.eq_ignore_ascii_case("json"))
        .unwrap_or(false);

    // Try to set up OTLP if endpoint is configured
    let otlp_endpoint = std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT").ok();

    let otel = if let Some(endpoint) = otlp_endpoint {
        let tracer_provider = build_tracer_provider(&endpoint);
        let tracer = tracer_provider.tracer("tulsi-rust-backend");
        let meter_provider = build_meter_provider(&endpoint);

        if json_logging {
            let otel_layer = tracing_opentelemetry::layer().with_tracer(tracer);
            Registry::default()
                .with(env_filter)
                .with(fmt::layer().json())
                .with(otel_layer)
                .init();
        } else {
            let otel_layer = tracing_opentelemetry::layer().with_tracer(tracer);
            Registry::default()
                .with(env_filter)
                .with(fmt::layer())
                .with(otel_layer)
                .init();
        }

        opentelemetry::global::set_tracer_provider(tracer_provider.clone());
        opentelemetry::global::set_meter_provider(meter_provider.clone());
        tracing::info!(otlp.endpoint = %endpoint, "OpenTelemetry OTLP export enabled");

        Some(OtelProviders {
            tracer: tracer_provider,
            meter: meter_provider,
        })
    } else {
        if json_logging {
            Registry::default()
                .with(env_filter)
                .with(fmt::layer().json())
                .init();
        } else {
            Registry::default()
                .with(env_filter)
                .with(fmt::layer())
                .init();
        }

        tracing::info!(
            "OpenTelemetry OTLP export disabled (set OTEL_EXPORTER_OTLP_ENDPOINT to enable)"
        );
        None
    };

    Observability {
        prometheus_handle,
        otel,
    }
}

fn build_tracer_provider(endpoint: &str) -> SdkTracerProvider {
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .build()
        .expect("failed to create OTLP trace exporter");

    SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .build()
}

fn build_meter_provider(endpoint: &str) -> SdkMeterProvider {
    let exporter = opentelemetry_otlp::MetricExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .build()
        .expect("failed to create OTLP metrics exporter");

    SdkMeterProvider::builder()
        .with_periodic_exporter(exporter)
        .build()
}

/// Middleware recording [`HTTP_REQUESTS_TOTAL`] and [`HTTP_REQUEST_DURATION_SECONDS`]
/// for every request. Add it with `Router::layer` so `MatchedPath` is available:
/// the `route` label is the route template (`/tasks/{id}`), never the raw path,
/// to keep label cardinality bounded.
pub async fn track_http_metrics(request: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = request.method().to_string();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| UNMATCHED_ROUTE.to_string(), |p| p.as_str().to_string());

    let response = next.run(request).await;

    let labels = [
        ("method", method),
        ("route", route),
        ("status", response.status().as_u16().to_string()),
    ];
    metrics::counter!(HTTP_REQUESTS_TOTAL, &labels).increment(1);
    metrics::histogram!(HTTP_REQUEST_DURATION_SECONDS, &labels)
        .record(start.elapsed().as_secs_f64());

    response
}

/// Handler for GET /metrics — returns Prometheus-format metrics.
pub async fn metrics_handler(State(handle): State<PrometheusHandle>) -> impl IntoResponse {
    handle.render()
}

/// Handler for GET /livez — says the process is up. Never touches the
/// database, so uptime monitors can call it often without keeping Neon awake.
pub async fn livez_handler() -> impl IntoResponse {
    (StatusCode::OK, "ok")
}

/// Handler for GET /version — the release (tag) and Git commit this server was
/// built from. Both are null in a local build, and the release is null on
/// staging, which deploys commits that have no tag yet. The deploy workflows use
/// it to check that what they deployed is what answers.
pub async fn version_handler() -> impl IntoResponse {
    let release = option_env!("BUILD_RELEASE").filter(|release| !release.is_empty());
    let commit = option_env!("BUILD_COMMIT").filter(|commit| !commit.is_empty());
    Json(serde_json::json!({ "release": release, "commit": commit }))
}

/// Handler for GET /health — checks database connectivity.
pub async fn health_handler(State(pool): State<PgPool>) -> impl IntoResponse {
    match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&pool)
        .await
    {
        Ok(_) => (StatusCode::OK, "ok"),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "database unreachable"),
    }
}
