//! Local Postgres behaves like Neon: TLS is required, and the server
//! certificate is verified (`sslmode=verify-full`). This also guards the
//! `tls-rustls` feature on `sqlx`: without it, no TLS connection can be made
//! and the server can't start against Neon (see `docs/deployment.md`).

mod common;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgSslMode};
use sqlx::{ConnectOptions, Connection};

fn test_db_options() -> PgConnectOptions {
    PgConnectOptions::from_str(&common::test_database_url()).expect("valid test database URL")
}

#[tokio::test]
async fn connects_over_verified_tls() {
    let options = test_db_options();
    assert!(
        matches!(options.get_ssl_mode(), PgSslMode::VerifyFull),
        "the test database URL should use sslmode=verify-full, like production"
    );

    let mut conn = options
        .connect()
        .await
        .expect("TLS connection with a verified certificate");

    let ssl: bool = sqlx::query_scalar("SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert!(ssl, "connection should be encrypted");

    conn.close().await.unwrap();
}

#[tokio::test]
async fn refuses_connections_without_tls() {
    let result = test_db_options()
        .ssl_mode(PgSslMode::Disable)
        .connect()
        .await;

    let err = result.expect_err("a plain connection should be refused, as Neon does");
    assert!(
        err.to_string().contains("no encryption"),
        "expected pg_hba.conf to reject the plain connection, got: {err}"
    );
}
