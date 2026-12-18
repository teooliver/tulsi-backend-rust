mod common;

use axum::http::StatusCode;
use uuid::Uuid;

// Counters accumulate across tests in one binary (the recorder is global), so
// these assertions check that series exist rather than exact counts.

/// The `/metrics` lines for `metric` whose labels include every `label`.
fn series<'a>(body: &'a str, metric: &str, labels: &[&str]) -> Vec<&'a str> {
    body.lines()
        .filter(|l| l.starts_with(&format!("{metric}{{")))
        .filter(|l| labels.iter().all(|label| l.contains(label)))
        .collect()
}

#[tokio::test]
async fn requests_are_counted_by_route_template_not_raw_path() {
    let server = common::fake_authed_server().await;
    let board_id = Uuid::new_v4();

    server
        .get(&format!("/boards/{board_id}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);

    let body = server.get("/metrics").await.text();

    let counted = series(
        &body,
        "http_requests_total",
        &[
            r#"method="GET""#,
            r#"route="/boards/{id}""#,
            r#"status="404""#,
        ],
    );
    assert_eq!(counted.len(), 1, "metrics body:\n{body}");
    assert!(
        !body.contains(&board_id.to_string()),
        "raw path leaked into labels:\n{body}"
    );
}

#[tokio::test]
async fn request_durations_are_a_histogram_with_buckets() {
    let server = common::fake_authed_server().await;

    server.get("/boards").await.assert_status_ok();

    let body = server.get("/metrics").await.text();

    let buckets = series(
        &body,
        "http_request_duration_seconds_bucket",
        &[r#"route="/boards""#, r#"status="200""#],
    );
    assert!(!buckets.is_empty(), "metrics body:\n{body}");
    assert!(buckets.iter().any(|l| l.contains(r#"le="+Inf""#)));
}

#[tokio::test]
async fn unmatched_paths_share_one_route_label() {
    let server = common::fake_authed_server().await;

    server
        .get("/no-such-path/12345")
        .await
        .assert_status(StatusCode::NOT_FOUND);

    let body = server.get("/metrics").await.text();

    let counted = series(
        &body,
        "http_requests_total",
        &[r#"route="unmatched""#, r#"status="404""#],
    );
    assert_eq!(counted.len(), 1, "metrics body:\n{body}");
    assert!(
        !body.contains("no-such-path"),
        "raw path leaked into labels:\n{body}"
    );
}
