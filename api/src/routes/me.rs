use axum::{Json, extract::Extension, response::IntoResponse};
use std::sync::Arc;

use crate::{
    AppState,
    auth::AuthUser,
    errors::ApiError,
    models::{UpdateUserRequest, User, UserResponse, UserRole},
};

#[utoipa::path(
    get,
    path = "/v1/me",
    responses(
        (status = 200, description = "Current authenticated user profile", body = UserResponse),
        (status = 401, description = "Unauthorized")
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "User"
)]
pub async fn get_me(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    let user = sqlx::query_as!(
        User,
        r#"
        SELECT id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
               email_verified_at, role as "role: UserRole", is_premium, premium_until,
               created_at, updated_at
        FROM users
        WHERE id = $1
        "#,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    Ok(Json(UserResponse::from(user)))
}

const MAX_PROFILE_NAME_CHARS: usize = 100;
const MAX_AVATAR_URL_CHARS: usize = 2048;

fn validate_profile_full_name(raw: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(name) = raw else {
        return Ok(None);
    };
    if name.chars().any(|c| c.is_control()) {
        return Err(ApiError::BadRequest(
            "Name contains invalid control characters".into(),
        ));
    }
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PROFILE_NAME_CHARS * 4 {
        return Err(ApiError::BadRequest(format!(
            "Name must be between 1 and {MAX_PROFILE_NAME_CHARS} characters long"
        )));
    }
    if trimmed.chars().count() > MAX_PROFILE_NAME_CHARS {
        return Err(ApiError::BadRequest(format!(
            "Name must be between 1 and {MAX_PROFILE_NAME_CHARS} characters long"
        )));
    }
    Ok(Some(trimmed.to_string()))
}

fn validate_avatar_url(raw: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(url_str) = raw else {
        return Ok(None);
    };
    if url_str.chars().any(|c| c.is_control()) {
        return Err(ApiError::BadRequest(
            "Avatar URL contains invalid control characters".into(),
        ));
    }
    let trimmed = url_str.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_AVATAR_URL_CHARS {
        return Err(ApiError::BadRequest(format!(
            "Avatar URL must be a valid https URL up to {MAX_AVATAR_URL_CHARS} characters"
        )));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| ApiError::BadRequest("Avatar URL must be a valid https URL".into()))?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err(ApiError::BadRequest(
            "Avatar URL must use the https scheme".into(),
        ));
    }
    Ok(Some(trimmed.to_string()))
}

#[utoipa::path(
    patch,
    path = "/v1/me",
    request_body = UpdateUserRequest,
    responses(
        (status = 200, description = "Updated user profile", body = UserResponse),
        (status = 401, description = "Unauthorized")
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "User"
)]
pub async fn update_me(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Json(payload): Json<UpdateUserRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let full_name = validate_profile_full_name(payload.full_name)?;
    let avatar_url = validate_avatar_url(payload.avatar_url)?;

    if let Some(ref tz) = payload.timezone {
        let valid_tz = sqlx::query_scalar!(
            r#"SELECT EXISTS(SELECT 1 FROM pg_timezone_names WHERE name = $1) as "exists!""#,
            tz
        )
        .fetch_one(&state.pool)
        .await?;

        if !valid_tz {
            return Err(ApiError::BadRequest(format!("Invalid timezone: {tz}")));
        }
    }

    let user = sqlx::query_as!(
        User,
        r#"
        UPDATE users
        SET 
            timezone_updated_at = CASE
                WHEN $1::text IS NOT NULL AND $1::text IS DISTINCT FROM timezone THEN now()
                ELSE timezone_updated_at
            END,
            timezone = COALESCE($1, timezone),
            full_name = COALESCE($2, full_name),
            avatar_url = COALESCE($3, avatar_url),
            updated_at = now()
        WHERE id = $4
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        payload.timezone,
        full_name,
        avatar_url,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    Ok(Json(UserResponse::from(user)))
}
