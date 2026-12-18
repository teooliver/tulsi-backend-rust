use std::sync::Arc;

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use axum::{
    Extension, Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::CookieJar;
use chrono::Utc;

use auth::{
    AuthUser, JwtSecret, REFRESH_TOKEN_TTL, create_token, generate_refresh_token,
    hash_refresh_token,
};
use models::auth::{AuthResponse, LoginRequest, RegisterRequest};
use models::user::User;
use repositories::refresh_token_repository::{RefreshTokenRepository, RotateOutcome};
use repositories::user_repository::UserRepository;

use crate::refresh_cookie::{self, CookieSettings};

type ApiError = (StatusCode, Json<serde_json::Value>);

fn error(status: StatusCode, message: &str) -> ApiError {
    (status, Json(serde_json::json!({ "error": message })))
}

fn internal_error() -> ApiError {
    error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
}

/// A 401 that also deletes the client's refresh cookie, so it stops retrying a dead token.
fn unauthorized_and_clear(jar: CookieJar, message: &str) -> Response {
    (
        refresh_cookie::clear(jar),
        error(StatusCode::UNAUTHORIZED, message),
    )
        .into_response()
}

/// Issues an access token and stores a new refresh token for `user`, adding
/// the refresh cookie to `jar`.
async fn start_session(
    user: User,
    jar: CookieJar,
    jwt_secret: &JwtSecret,
    refresh_tokens: &RefreshTokenRepository,
    cookies: CookieSettings,
) -> Result<(CookieJar, Json<AuthResponse>), ApiError> {
    let token = create_token(&jwt_secret.0, user.id, &user.email).map_err(|_| internal_error())?;

    let refresh_token = generate_refresh_token();
    refresh_tokens
        .create(
            user.id,
            &hash_refresh_token(&refresh_token),
            Utc::now() + REFRESH_TOKEN_TTL,
        )
        .await
        .map_err(|_| internal_error())?;

    let jar = refresh_cookie::set(jar, refresh_token, cookies);
    Ok((jar, Json(AuthResponse { token, user })))
}

/// Whether `POST /auth/register` creates Users (`AuthConfig::registration_open`).
#[derive(Clone, Copy, Debug)]
pub struct Registration {
    pub open: bool,
}

#[utoipa::path(
    post,
    path = "/auth/register",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "User registered. Returns an access token; sets the httpOnly `refresh_token` cookie", body = AuthResponse),
        (status = 403, description = "Registration is closed (`REGISTRATION_ENABLED` is not `true`)"),
        (status = 409, description = "Email already exists"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Auth"
)]
pub async fn register(
    Extension(registration): Extension<Registration>,
    Extension(jwt_secret): Extension<JwtSecret>,
    Extension(refresh_tokens): Extension<Arc<RefreshTokenRepository>>,
    Extension(cookies): Extension<CookieSettings>,
    State(repo): State<Arc<UserRepository>>,
    jar: CookieJar,
    Json(input): Json<RegisterRequest>,
) -> Result<impl IntoResponse, ApiError> {
    if !registration.open {
        return Err(error(StatusCode::FORBIDDEN, "Registration is closed."));
    }

    let existing = repo
        .find_by_email(&input.email)
        .await
        .map_err(|_| internal_error())?;
    if existing.is_some() {
        return Err(error(StatusCode::CONFLICT, "Email already exists"));
    }

    // Hash password (CPU-intensive, use spawn_blocking)
    let password = input.password.clone();
    let password_hash = tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
    })
    .await
    .map_err(|_| internal_error())?
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "Failed to hash password"))?;

    let user = repo
        .create(&input.name, &input.email, &password_hash)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "Failed to create user"))?;

    let session = start_session(user, jar, &jwt_secret, &refresh_tokens, cookies).await?;
    Ok((StatusCode::CREATED, session))
}

#[utoipa::path(
    post,
    path = "/auth/login",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Login successful. Returns an access token; sets the httpOnly `refresh_token` cookie", body = AuthResponse),
        (status = 401, description = "Invalid credentials"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Auth"
)]
pub async fn login(
    Extension(jwt_secret): Extension<JwtSecret>,
    Extension(refresh_tokens): Extension<Arc<RefreshTokenRepository>>,
    Extension(cookies): Extension<CookieSettings>,
    State(repo): State<Arc<UserRepository>>,
    jar: CookieJar,
    Json(input): Json<LoginRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let user = repo
        .find_by_email(&input.email)
        .await
        .map_err(|_| internal_error())?
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "Invalid credentials"))?;

    // Verify password (CPU-intensive, use spawn_blocking)
    let password = input.password.clone();
    let hash = user.password_hash.clone();
    let valid = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash)
            .ok()
            .map(|parsed| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &parsed)
                    .is_ok()
            })
            .unwrap_or(false)
    })
    .await
    .map_err(|_| internal_error())?;

    if !valid {
        return Err(error(StatusCode::UNAUTHORIZED, "Invalid credentials"));
    }

    start_session(user, jar, &jwt_secret, &refresh_tokens, cookies).await
}

#[utoipa::path(
    post,
    path = "/auth/refresh",
    responses(
        (status = 200, description = "New access token. The `refresh_token` cookie is replaced; each refresh token works once", body = AuthResponse),
        (status = 401, description = "Missing, expired, revoked or already-used refresh token. Reusing a used token logs the user out everywhere"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Auth"
)]
pub async fn refresh(
    Extension(jwt_secret): Extension<JwtSecret>,
    Extension(refresh_tokens): Extension<Arc<RefreshTokenRepository>>,
    Extension(cookies): Extension<CookieSettings>,
    State(repo): State<Arc<UserRepository>>,
    jar: CookieJar,
) -> Response {
    let Some(old_token) = refresh_cookie::get(&jar) else {
        return unauthorized_and_clear(jar, "Missing refresh token");
    };

    let new_token = generate_refresh_token();
    let outcome = refresh_tokens
        .rotate(
            &hash_refresh_token(&old_token),
            &hash_refresh_token(&new_token),
            Utc::now() + REFRESH_TOKEN_TTL,
        )
        .await;

    let user_id = match outcome {
        Ok(RotateOutcome::Rotated { user_id }) => user_id,
        Ok(RotateOutcome::Reused { user_id }) => {
            tracing::warn!(%user_id, "refresh token reused; revoked all of the user's refresh tokens");
            return unauthorized_and_clear(jar, "Invalid refresh token");
        }
        Ok(RotateOutcome::Invalid) => return unauthorized_and_clear(jar, "Invalid refresh token"),
        Err(_) => return internal_error().into_response(),
    };

    // Refresh tokens cascade-delete with their user, so this only misses in a race.
    let user = match repo.find_by_id(user_id).await {
        Ok(Some(user)) => user,
        Ok(None) => return unauthorized_and_clear(jar, "Invalid refresh token"),
        Err(_) => return internal_error().into_response(),
    };
    let Ok(token) = create_token(&jwt_secret.0, user.id, &user.email) else {
        return internal_error().into_response();
    };

    (
        refresh_cookie::set(jar, new_token, cookies),
        Json(AuthResponse { token, user }),
    )
        .into_response()
}

#[utoipa::path(
    post,
    path = "/auth/logout",
    responses(
        (status = 204, description = "The current refresh token is revoked and its cookie deleted. Succeeds even without a cookie"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Auth"
)]
pub async fn logout(
    Extension(refresh_tokens): Extension<Arc<RefreshTokenRepository>>,
    jar: CookieJar,
) -> Result<impl IntoResponse, ApiError> {
    if let Some(token) = refresh_cookie::get(&jar) {
        refresh_tokens
            .revoke(&hash_refresh_token(&token))
            .await
            .map_err(|_| internal_error())?;
    }
    Ok((StatusCode::NO_CONTENT, refresh_cookie::clear(jar)))
}

#[utoipa::path(
    post,
    path = "/auth/logout-all",
    responses(
        (status = 204, description = "Every refresh token of the logged-in user is revoked. Access tokens already issued stay valid until they expire (15 minutes)"),
        (status = 401, description = "Unauthorized"),
        (status = 500, description = "Internal server error")
    ),
    security(("bearer_auth" = [])),
    tag = "Auth"
)]
pub async fn logout_all(
    auth_user: AuthUser,
    Extension(refresh_tokens): Extension<Arc<RefreshTokenRepository>>,
    jar: CookieJar,
) -> Result<impl IntoResponse, ApiError> {
    refresh_tokens
        .revoke_all_for_user(auth_user.user_id)
        .await
        .map_err(|_| internal_error())?;
    Ok((StatusCode::NO_CONTENT, refresh_cookie::clear(jar)))
}

#[utoipa::path(
    get,
    path = "/auth/me",
    responses(
        (status = 200, description = "Current user info", body = models::user::User),
        (status = 401, description = "Unauthorized")
    ),
    security(("bearer_auth" = [])),
    tag = "Auth"
)]
pub async fn me(
    auth_user: AuthUser,
    State(repo): State<Arc<UserRepository>>,
) -> Result<impl IntoResponse, ApiError> {
    let user = repo
        .find_by_id(auth_user.user_id)
        .await
        .map_err(|_| internal_error())?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "User not found"))?;

    Ok(Json(user))
}
