//! JSON bodies that can hold an estimate.

use axum::{
    Json,
    extract::{FromRequest, Request, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use models::estimate::INVALID_ESTIMATE;
use serde::de::DeserializeOwned;

/// [`Json`], except that an invalid estimate gets `400` with
/// `{"error": "estimate must be a number ..."}` instead of `422`. Every other
/// body is accepted or refused exactly as `Json` does it.
pub struct EstimateJson<T>(pub T);

impl<T, S> FromRequest<S> for EstimateJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(body)) => Ok(Self(body)),
            Err(rejection) => Err(reject(rejection)),
        }
    }
}

fn reject(rejection: JsonRejection) -> Response {
    // Serde errors carry only text, so the message is what identifies this one.
    let is_invalid_estimate = matches!(rejection, JsonRejection::JsonDataError(_))
        && rejection.body_text().contains(INVALID_ESTIMATE);
    if is_invalid_estimate {
        let body = Json(serde_json::json!({ "error": INVALID_ESTIMATE }));
        return (StatusCode::BAD_REQUEST, body).into_response();
    }
    rejection.into_response()
}
