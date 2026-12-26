mod common;

use axum::http::StatusCode;
use axum_extra::extract::cookie::{Cookie, SameSite};
use axum_test::TestServer;
use serde_json::json;

const PASSWORD: &str = "test_password_123"; // what common::register_user uses

async fn setup() -> TestServer {
    TestServer::new(common::setup_test_app().await)
}

/// Logs in and returns the access token and the refresh cookie.
async fn login(server: &TestServer, email: &str) -> (String, Cookie<'static>) {
    let response = server
        .post("/auth/login")
        .json(&json!({"email": email, "password": PASSWORD}))
        .await;
    response.assert_status_ok();
    let token = response.json::<serde_json::Value>()["token"]
        .as_str()
        .unwrap()
        .to_string();
    (token, response.cookie("refresh_token"))
}

async fn refresh(server: &TestServer, cookie: &Cookie<'static>) -> axum_test::TestResponse {
    server
        .post("/auth/refresh")
        .add_cookie(cookie.clone())
        .await
}

fn assert_cookie_cleared(response: &axum_test::TestResponse) {
    let cookie = response.cookie("refresh_token");
    assert_eq!(cookie.value(), "");
    assert_eq!(cookie.max_age().map(|d| d.whole_seconds()), Some(0));
}

#[tokio::test]
async fn login_sets_a_locked_down_refresh_cookie() {
    let server = setup().await;
    common::register_user(&server, "Alice", "alice@test.com").await;

    let (_, cookie) = login(&server, "alice@test.com").await;

    assert_eq!(cookie.value().len(), 64); // 32 random bytes, hex-encoded
    assert_eq!(cookie.http_only(), Some(true));
    assert_eq!(cookie.secure(), Some(true));
    assert_eq!(cookie.same_site(), Some(SameSite::Strict));
    assert_eq!(cookie.path(), Some("/auth"));
    assert_eq!(cookie.max_age().map(|d| d.whole_days()), Some(30));
}

#[tokio::test]
async fn register_also_sets_the_refresh_cookie() {
    let server = setup().await;

    let response = server
        .post("/auth/register")
        .json(&json!({"name": "Alice", "email": "alice@test.com", "password": PASSWORD}))
        .await;

    response.assert_status(StatusCode::CREATED);
    refresh(&server, &response.cookie("refresh_token"))
        .await
        .assert_status_ok();
}

#[tokio::test]
async fn refresh_returns_a_working_access_token_and_a_new_cookie() {
    let server = setup().await;
    let user = common::register_user(&server, "Alice", "alice@test.com").await;
    let (_, cookie) = login(&server, "alice@test.com").await;

    let response = refresh(&server, &cookie).await;

    response.assert_status_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["user"]["id"], user["id"]);
    let new_cookie = response.cookie("refresh_token");
    assert_ne!(new_cookie.value(), cookie.value());

    let token = body["token"].as_str().unwrap();
    let me: serde_json::Value = server
        .get("/auth/me")
        .authorization_bearer(token)
        .await
        .json();
    assert_eq!(me["id"], user["id"]);

    // The new refresh token works too.
    refresh(&server, &new_cookie).await.assert_status_ok();
}

#[tokio::test]
async fn reusing_a_refresh_token_revokes_every_session() {
    let server = setup().await;
    common::register_user(&server, "Alice", "alice@test.com").await;
    let (_, first) = login(&server, "alice@test.com").await;
    let (_, other_device) = login(&server, "alice@test.com").await;

    let second = refresh(&server, &first).await.cookie("refresh_token");

    // Presenting the used token again looks like theft.
    let response = refresh(&server, &first).await;
    response.assert_status(StatusCode::UNAUTHORIZED);
    assert_cookie_cleared(&response);

    // So the token it was exchanged for, and every other session, stop working.
    refresh(&server, &second)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    refresh(&server, &other_device)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refresh_without_a_cookie_returns_401() {
    let server = setup().await;

    server
        .post("/auth/refresh")
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refresh_with_an_unknown_token_returns_401() {
    let server = setup().await;

    let response = refresh(&server, &Cookie::new("refresh_token", "not-a-real-token")).await;

    response.assert_status(StatusCode::UNAUTHORIZED);
    assert_cookie_cleared(&response);
}

#[tokio::test]
async fn logout_revokes_only_the_current_session() {
    let server = setup().await;
    common::register_user(&server, "Alice", "alice@test.com").await;
    let (_, laptop) = login(&server, "alice@test.com").await;
    let (_, phone) = login(&server, "alice@test.com").await;

    let response = server.post("/auth/logout").add_cookie(laptop.clone()).await;

    response.assert_status(StatusCode::NO_CONTENT);
    assert_cookie_cleared(&response);
    refresh(&server, &laptop)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    // A logged-out token is not "reuse": the other session keeps working.
    refresh(&server, &phone).await.assert_status_ok();
}

#[tokio::test]
async fn logout_without_a_cookie_still_succeeds() {
    let server = setup().await;

    server
        .post("/auth/logout")
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn logout_all_revokes_every_session() {
    let server = setup().await;
    common::register_user(&server, "Alice", "alice@test.com").await;
    let (token, laptop) = login(&server, "alice@test.com").await;
    let (_, phone) = login(&server, "alice@test.com").await;

    let response = server
        .post("/auth/logout-all")
        .authorization_bearer(&token)
        .await;

    response.assert_status(StatusCode::NO_CONTENT);
    assert_cookie_cleared(&response);
    refresh(&server, &laptop)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    refresh(&server, &phone)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_all_requires_an_access_token() {
    let server = setup().await;

    server
        .post("/auth/logout-all")
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn deleting_a_user_invalidates_their_refresh_tokens() {
    let server = setup().await;
    let alice = common::register_user(&server, "Alice", "alice@test.com").await;
    let (_, cookie) = login(&server, "alice@test.com").await;
    let alice_id = alice["id"].as_str().unwrap();

    server
        .delete(&format!("/users/{alice_id}"))
        .authorization_bearer(common::mint_token(alice_id.parse().unwrap()))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    refresh(&server, &cookie)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
}
