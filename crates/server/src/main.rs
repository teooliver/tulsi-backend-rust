use axum::http::{HeaderValue, Method};
use cache::RedisCache;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tower_http::cors::{AllowHeaders, CorsLayer};

#[tokio::main]
async fn main() {
    let observability = observability::init_observability();

    // Local default: the docker compose Postgres over TLS, verified against the
    // dev CA in .dev-certs/ (see docker-compose.yml), like Neon in production.
    let database_url = std::env::var("DATABASE_URL").unwrap_or_else(|_| {
        concat!(
            "postgres://db_user_test:12345@localhost:5432/tulsi_test_db",
            "?sslmode=verify-full&sslrootcert=",
            env!("CARGO_MANIFEST_DIR"),
            "/../../.dev-certs/ca.crt"
        )
        .to_string()
    });

    let connect_options: PgConnectOptions = database_url
        .parse()
        .expect("DATABASE_URL is not a valid Postgres URL");

    // Says which database this is (local docker compose or Neon) without
    // logging the user or password from the URL.
    let postgres_target = format!(
        "{}:{}/{}",
        connect_options.get_host(),
        connect_options.get_port(),
        connect_options.get_database().unwrap_or("(default)")
    );
    tracing::info!("Connecting to Postgres at {postgres_target}...");

    let pool = match PgPoolOptions::new()
        .max_connections(5)
        .connect_with(connect_options)
        .await
    {
        Ok(pool) => pool,
        // sqlx retries a refused connection until acquire_timeout (30s by
        // default), assuming the database is still starting, then reports only
        // PoolTimedOut. Say what that usually means.
        Err(sqlx::Error::PoolTimedOut) => panic!(
            "Failed to connect to Postgres at {postgres_target}: nothing accepted the \
             connection within 30s. Is the database running? For the local default: \
             docker compose up -d db"
        ),
        Err(e) => panic!("Failed to connect to Postgres at {postgres_target}: {e}"),
    };
    tracing::info!("Connected to Postgres at {postgres_target}");

    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("Failed to run migrations");

    // Connect to Redis (optional — app works without it)
    let redis_cache = match std::env::var("REDIS_URL") {
        Ok(redis_url) => match RedisCache::connect(&redis_url).await {
            Ok(cache) => {
                tracing::info!("Connected to Redis at {redis_url}");
                Some(cache)
            }
            Err(e) => {
                tracing::warn!(
                    "Failed to connect to Redis at {redis_url}: {e}. Running without cache."
                );
                None
            }
        },
        Err(_) => {
            tracing::info!("REDIS_URL not set. Running without cache.");
            None
        }
    };

    let jwt_secret = std::env::var("JWT_SECRET").unwrap_or_else(|_| {
        tracing::warn!(
            "JWT_SECRET is not set: signing tokens with the public development secret. \
             Anyone can forge login tokens for this server. Set JWT_SECRET in production."
        );
        api::DEV_JWT_SECRET.to_string()
    });

    let secure_cookies = std::env::var("COOKIE_SECURE").map_or(true, |v| v != "false");

    // Closed unless explicitly opened, so a deploy that forgets the variable
    // doesn't let strangers create accounts.
    let registration_open = std::env::var("REGISTRATION_ENABLED").is_ok_and(|v| v == "true");
    tracing::info!(
        "Registration (POST /auth/register): {}.",
        if registration_open {
            "open"
        } else {
            "closed; set REGISTRATION_ENABLED=true to open it"
        },
    );

    let auth_config = api::AuthConfig {
        jwt_secret,
        secure_cookies,
        registration_open,
    };
    // Production turns both off: nothing scrapes /metrics there, and the web
    // client fetches the OpenAPI spec from a local server (ADR 0006).
    let exposed = api::ExposedEndpoints {
        metrics: endpoint_enabled("METRICS_ENABLED", "/metrics"),
        api_docs: endpoint_enabled(
            "API_DOCS_ENABLED",
            "the API docs (/swagger-ui, /api-docs/openapi.json)",
        ),
    };
    tracing::info!(
        "Public /metrics: {}. API docs (/swagger-ui, /api-docs/openapi.json): {}.",
        if exposed.metrics { "on" } else { "off" },
        if exposed.api_docs { "on" } else { "off" },
    );

    let app = api::build_app(
        pool,
        redis_cache,
        observability.prometheus_handle.clone(),
        auth_config,
        exposed,
    )
    .layer(cors_layer());

    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".to_string());
    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("Failed to bind to {addr}: {e}"));

    tracing::info!("Server running on http://{addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .unwrap();

    tracing::info!("Server stopped; flushing telemetry");
    observability.shutdown().await;
}

/// Resolves on Ctrl-C or SIGTERM (what `docker stop` and Kubernetes send), so
/// in-flight requests finish and buffered telemetry is flushed before exit.
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to listen for Ctrl-C");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to listen for SIGTERM")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("Shutdown signal received; draining in-flight requests");
}

/// Where the web client (`clients/tulsi-web`) runs in development. Its Vite
/// config pins this origin with `strictPort`.
/// Reads an `*_ENABLED` switch for a public endpoint: on unless set to exactly
/// `false`, like `COOKIE_SECURE`. Unset also means on, but logs a warning, so
/// a production deploy that forgets the variable, or misspells its name,
/// shows up in the log. Local runs set it to `true` (`make run`) to stay quiet.
fn endpoint_enabled(var: &str, endpoint: &str) -> bool {
    match std::env::var(var) {
        Ok(value) => value != "false",
        Err(_) => {
            tracing::warn!(
                "{var} is not set: serving {endpoint} publicly. Production sets {var}=false \
                 (docs/adr/0006-production-turns-off-metrics-and-api-docs.md); \
                 set {var}=true to keep it on without this warning."
            );
            true
        }
    }
}

const DEV_FRONTEND_ORIGIN: &str = "http://localhost:5173";

/// Frontend origins allowed to call the API with credentials (the refresh
/// cookie). Credentialed CORS can't use a wildcard, so origins are listed
/// explicitly in `CORS_ALLOWED_ORIGINS` (comma-separated).
fn cors_layer() -> CorsLayer {
    let origins =
        std::env::var("CORS_ALLOWED_ORIGINS").unwrap_or_else(|_| DEV_FRONTEND_ORIGIN.to_string());
    let origins: Vec<HeaderValue> = origins
        .split(',')
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .map(|o| {
            o.parse()
                .unwrap_or_else(|e| panic!("Invalid origin {o:?} in CORS_ALLOWED_ORIGINS: {e}"))
        })
        .collect();
    tracing::info!("CORS allowed origins: {origins:?}");

    CorsLayer::new()
        .allow_origin(origins)
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers(AllowHeaders::mirror_request())
}
