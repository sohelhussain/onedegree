use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    Unauthorized(String),
    Forbidden(String),
    LimitReached {
        code: &'static str,
        message: String,
    },
    Conflict {
        code: &'static str,
        message: String,
        coins_needed: Option<i32>,
    },
    EmailNotVerified(String),
    TooManyRequests(String),
    NotFound(String),
    Internal(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::BadRequest(msg) => write!(f, "Bad Request: {}", msg),
            ApiError::Unauthorized(msg) => write!(f, "Unauthorized: {}", msg),
            ApiError::Forbidden(msg) => write!(f, "Forbidden: {}", msg),
            ApiError::LimitReached { code, message } => {
                write!(f, "Limit Reached ({}): {}", code, message)
            }
            ApiError::Conflict { code, message, .. } => {
                write!(f, "Conflict ({}): {}", code, message)
            }
            ApiError::EmailNotVerified(msg) => write!(f, "Email Not Verified: {}", msg),
            ApiError::TooManyRequests(msg) => write!(f, "Too Many Requests: {}", msg),
            ApiError::NotFound(msg) => write!(f, "Not Found: {}", msg),
            ApiError::Internal(msg) => write!(f, "Internal Error: {}", msg),
        }
    }
}

impl std::error::Error for ApiError {}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut extra_coins_needed: Option<i32> = None;
        let (status, error_code, message) = match self {
            ApiError::BadRequest(msg) => (StatusCode::BAD_REQUEST, "BAD_REQUEST", msg),
            ApiError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, "UNAUTHORIZED", msg),
            ApiError::Forbidden(msg) => (StatusCode::FORBIDDEN, "FORBIDDEN", msg),
            ApiError::LimitReached { code, message } => (StatusCode::FORBIDDEN, code, message),
            ApiError::Conflict {
                code,
                message,
                coins_needed,
            } => {
                extra_coins_needed = coins_needed;
                (StatusCode::CONFLICT, code, message)
            }
            ApiError::EmailNotVerified(msg) => (StatusCode::FORBIDDEN, "EMAIL_NOT_VERIFIED", msg),
            ApiError::TooManyRequests(msg) => {
                (StatusCode::TOO_MANY_REQUESTS, "TOO_MANY_REQUESTS", msg)
            }
            ApiError::NotFound(msg) => (StatusCode::NOT_FOUND, "NOT_FOUND", msg),
            ApiError::Internal(msg) => {
                tracing::error!("Internal server error: {}", msg);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INTERNAL_ERROR",
                    "An unexpected internal error occurred".to_string(),
                )
            }
        };

        let mut error_obj = json!({
            "code": error_code,
            "message": message
        });
        if let Some(needed) = extra_coins_needed {
            error_obj["coins_needed"] = json!(needed);
        }

        let body = Json(json!({ "error": error_obj }));

        (status, body).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        ApiError::Internal(err.to_string())
    }
}
