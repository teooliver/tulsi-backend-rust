use sqlx::postgres::PgPoolOptions;
use tower_http::cors::CorsLayer;
use cache::RedisCache;

#[tokio::main]
async fn main() {
    let prometheus_handle = observability::init_observability();

    let database_url = std::env::var("DATABASE_URL").unwrap_or_else(|_| {
        "postgres://db_user_test:12345@localhost:5432/tulsi_test_db".to_string()
    });

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await
        .expect("Failed to connect to Postgres");

    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("Failed to run migrations");

    // Connect to Redis (optional — app works without it)
    let redis_cache = match std::env::var("REDIS_URL") {
        Ok(redis_url) => {
            match redis::Client::open(redis_url.as_str()) {
                Ok(client) => match redis::aio::ConnectionManager::new(client).await {
                    Ok(conn) => {
                        tracing::info!("Connected to Redis at {redis_url}");
                        Some(RedisCache::new(conn))
                    }
                    Err(e) => {
                        tracing::warn!("Failed to connect to Redis: {e}. Running without cache.");
                        None
                    }
                },
                Err(e) => {
                    tracing::warn!("Invalid REDIS_URL: {e}. Running without cache.");
                    None
                }
            }
        }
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

    let app = api::build_app(pool, redis_cache, prometheus_handle, &jwt_secret)
        .layer(CorsLayer::permissive());

    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".to_string());
    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("Failed to bind to {addr}: {e}"));

    tracing::info!("Server running on http://{addr}");
    axum::serve(listener, app).await.unwrap();
}
