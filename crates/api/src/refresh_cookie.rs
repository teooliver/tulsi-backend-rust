//! The `refresh_token` cookie: an httpOnly cookie that JavaScript can't read,
//! sent only to `/auth/*` and only on same-site requests.

use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};

pub const NAME: &str = "refresh_token";
const PATH: &str = "/auth";

/// Cookie settings shared by the auth handlers (an Axum `Extension`).
#[derive(Clone, Copy, Debug)]
pub struct CookieSettings {
    /// Adds the `Secure` attribute (HTTPS only). Turn off only for plain-http
    /// local testing in clients that won't send Secure cookies to localhost.
    pub secure: bool,
}

/// Adds a `refresh_token` cookie holding `token` to the jar.
pub fn set(jar: CookieJar, token: String, settings: CookieSettings) -> CookieJar {
    let max_age = cookie::time::Duration::seconds(auth::REFRESH_TOKEN_TTL.num_seconds());
    jar.add(
        Cookie::build((NAME, token))
            .http_only(true)
            .secure(settings.secure)
            .same_site(SameSite::Strict)
            .path(PATH)
            .max_age(max_age),
    )
}

/// Tells the client to delete its `refresh_token` cookie. Always sends the
/// removal, even if the request carried no cookie (`CookieJar::remove` only
/// does that for cookies it received).
pub fn clear(jar: CookieJar) -> CookieJar {
    let mut removal = Cookie::build((NAME, "")).path(PATH).build();
    removal.make_removal();
    jar.add(removal)
}

/// The refresh token sent by the client, if any.
pub fn get(jar: &CookieJar) -> Option<String> {
    jar.get(NAME).map(|c| c.value().to_string())
}
