use axum::{
    Json,
    extract::{Extension, Path, Query},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{NaiveDate, Utc};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use utoipa::IntoParams;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    errors::ApiError,
    models::{
        ActionResponse, AddActionRequest, CreateGoalRequest, DailyAction,
        FREE_MAX_ACTIVE_ACTIONS_PER_GOAL, FREE_MAX_ACTIVE_GOALS, Goal, GoalProgress,
        GoalWithActionsResponse, MAX_ACTION_COINS, MAX_ACTION_MINUTES, MIN_ACTION_COINS,
        MIN_ACTION_MINUTES, UpdateActionRequest, UpdateGoalRequest, User, UserRole, has_premium,
    },
};

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListGoalsQuery {
    pub include_archived: Option<bool>,
}

fn validate_title(raw: &str, label: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(format!(
            "{label} title cannot be empty"
        )));
    }
    if trimmed.chars().count() > 255 {
        return Err(ApiError::BadRequest(format!(
            "{label} title must be 255 characters or fewer"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_description(raw: Option<String>) -> Result<Option<String>, ApiError> {
    match raw {
        None => Ok(None),
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else if trimmed.chars().count() > 2000 {
                Err(ApiError::BadRequest(
                    "Goal description must be 2000 characters or fewer".into(),
                ))
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
    }
}

fn validate_color_hex(raw: Option<String>) -> Result<String, ApiError> {
    let val = raw.unwrap_or_else(|| "#10b981".to_string());
    let trimmed = val.trim();
    let valid = trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit());
    if !valid {
        return Err(ApiError::BadRequest(
            "color_hex must be a 6-digit hex color like #10b981".into(),
        ));
    }
    Ok(trimmed.to_lowercase())
}

fn validate_target_days(days: Option<i32>) -> Result<i32, ApiError> {
    let val = days.unwrap_or(90);
    if !(1..=3650).contains(&val) {
        return Err(ApiError::BadRequest(
            "target_milestone_days must be between 1 and 3650".into(),
        ));
    }
    Ok(val)
}

fn validate_minutes(minutes: i32) -> Result<i32, ApiError> {
    if !(MIN_ACTION_MINUTES..=MAX_ACTION_MINUTES).contains(&minutes) {
        return Err(ApiError::BadRequest(format!(
            "duration_minutes must be between {MIN_ACTION_MINUTES} and {MAX_ACTION_MINUTES}"
        )));
    }
    Ok(minutes)
}

pub fn default_coins_for_minutes(minutes: i32) -> i32 {
    (minutes / 2).clamp(MIN_ACTION_COINS, MAX_ACTION_COINS)
}

fn validate_coins(coins: Option<i32>, minutes: i32) -> Result<i32, ApiError> {
    match coins {
        None => Ok(default_coins_for_minutes(minutes)),
        Some(val) => {
            if !(MIN_ACTION_COINS..=MAX_ACTION_COINS).contains(&val) {
                return Err(ApiError::BadRequest(format!(
                    "coin_reward must be between {MIN_ACTION_COINS} and {MAX_ACTION_COINS}"
                )));
            }
            Ok(val)
        }
    }
}

fn validate_explicit_coins(coins: i32) -> Result<i32, ApiError> {
    if !(MIN_ACTION_COINS..=MAX_ACTION_COINS).contains(&coins) {
        return Err(ApiError::BadRequest(format!(
            "coin_reward must be between {MIN_ACTION_COINS} and {MAX_ACTION_COINS}"
        )));
    }
    Ok(coins)
}

fn build_goal_response(
    goal: Goal,
    actions: Vec<DailyAction>,
    done_action_ids: &[Uuid],
) -> GoalWithActionsResponse {
    let active_actions: Vec<&DailyAction> = actions.iter().filter(|a| !a.is_archived).collect();
    let total_actions = active_actions.len() as i32;
    let completed_today = active_actions
        .iter()
        .filter(|a| done_action_ids.contains(&a.id))
        .count() as i32;
    let planned_minutes_today: i32 = active_actions.iter().map(|a| a.duration_minutes).sum();
    let completed_minutes_today: i32 = active_actions
        .iter()
        .filter(|a| done_action_ids.contains(&a.id))
        .map(|a| a.duration_minutes)
        .sum();

    GoalWithActionsResponse {
        id: goal.id,
        title: goal.title,
        description: goal.description,
        start_date: goal.start_date,
        target_milestone_days: goal.target_milestone_days,
        color_hex: goal.color_hex,
        is_archived: goal.is_archived,
        archived_at: goal.archived_at,
        created_at: goal.created_at,
        updated_at: goal.updated_at,
        actions: actions.into_iter().map(ActionResponse::from).collect(),
        progress: GoalProgress {
            total_actions,
            completed_today,
            planned_minutes_today,
            completed_minutes_today,
        },
    }
}

#[utoipa::path(
    post,
    path = "/v1/goals",
    request_body = CreateGoalRequest,
    responses(
        (status = 201, description = "Goal and actions created", body = GoalWithActionsResponse),
        (status = 400, description = "Invalid input"),
        (status = 403, description = "Free plan limit reached")
    ),
    security(("bearer_auth" = [])),
    tag = "Goals"
)]
pub async fn create_goal(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Json(payload): Json<CreateGoalRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let title = validate_title(&payload.title, "Goal")?;
    let description = validate_description(payload.description)?;
    let color_hex = validate_color_hex(payload.color_hex)?;
    let target_days = validate_target_days(payload.target_milestone_days)?;

    const MAX_ACTIONS_PER_GOAL_REQUEST: usize = 100;
    if payload.actions.len() > MAX_ACTIONS_PER_GOAL_REQUEST {
        return Err(ApiError::BadRequest(format!(
            "A goal request may include at most {MAX_ACTIONS_PER_GOAL_REQUEST} actions"
        )));
    }

    let mut validated_actions = Vec::with_capacity(payload.actions.len());
    for item in payload.actions {
        let action_title = validate_title(&item.title, "Action")?;
        let minutes = validate_minutes(item.duration_minutes)?;
        let coins = validate_coins(item.coin_reward, minutes)?;
        validated_actions.push((action_title, minutes, coins));
    }

    let mut tx = state.pool.begin().await?;

    let user = sqlx::query_as!(
        User,
        r#"
        SELECT id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
               email_verified_at, role as "role: UserRole", is_premium, premium_until,
               created_at, updated_at
        FROM users
        WHERE id = $1
        FOR UPDATE
        "#,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    if !has_premium(&user) {
        let active_goals_count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*)::bigint as "count!"
            FROM goals
            WHERE user_id = $1 AND is_archived = FALSE
            "#,
            auth_user.id
        )
        .fetch_one(&mut *tx)
        .await?;

        if active_goals_count >= FREE_MAX_ACTIVE_GOALS {
            return Err(ApiError::Forbidden(format!(
                "Free plan allows up to {FREE_MAX_ACTIVE_GOALS} active goals"
            )));
        }

        if validated_actions.len() as i64 > FREE_MAX_ACTIVE_ACTIONS_PER_GOAL {
            return Err(ApiError::Forbidden(format!(
                "Free plan allows up to {FREE_MAX_ACTIVE_ACTIONS_PER_GOAL} active actions per goal"
            )));
        }
    }

    let goal = sqlx::query_as!(
        Goal,
        r#"
        INSERT INTO goals (user_id, title, description, target_milestone_days, color_hex)
        VALUES ($1, $2, $3, $4, $5)
        RETURNING id, user_id, title, description, start_date, target_milestone_days,
                  color_hex, is_archived, archived_at, created_at, updated_at
        "#,
        auth_user.id,
        title,
        description,
        target_days,
        color_hex
    )
    .fetch_one(&mut *tx)
    .await?;

    let mut created_actions = Vec::with_capacity(validated_actions.len());
    for (action_title, minutes, coins) in validated_actions {
        let action = sqlx::query_as!(
            DailyAction,
            r#"
            INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, goal_id, user_id, title,
                      COALESCE(duration_minutes, 20)::integer as "duration_minutes!",
                      coin_reward, is_archived, archived_at, created_at, updated_at
            "#,
            goal.id,
            auth_user.id,
            action_title,
            minutes as i16,
            coins
        )
        .fetch_one(&mut *tx)
        .await?;
        created_actions.push(action);
    }

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(build_goal_response(goal, created_actions, &[])),
    ))
}

#[utoipa::path(
    get,
    path = "/v1/goals",
    params(ListGoalsQuery),
    responses(
        (status = 200, description = "List user goals with actions and today's progress", body = Vec<GoalWithActionsResponse>),
        (status = 401, description = "Unauthorized")
    ),
    security(("bearer_auth" = [])),
    tag = "Goals"
)]
pub async fn list_goals(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<ListGoalsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let include_archived = query.include_archived.unwrap_or(false);

    let goals = sqlx::query_as!(
        Goal,
        r#"
        SELECT id, user_id, title, description, start_date, target_milestone_days,
               color_hex, is_archived, archived_at, created_at, updated_at
        FROM goals
        WHERE user_id = $1 AND ($2 OR is_archived = FALSE)
        ORDER BY is_archived ASC, created_at ASC
        "#,
        auth_user.id,
        include_archived
    )
    .fetch_all(&state.pool)
    .await?;

    let actions = sqlx::query_as!(
        DailyAction,
        r#"
        SELECT id, goal_id, user_id, title,
               COALESCE(duration_minutes, 20)::integer as "duration_minutes!",
               coin_reward, is_archived, archived_at, created_at, updated_at
        FROM daily_actions
        WHERE user_id = $1 AND ($2 OR is_archived = FALSE)
        ORDER BY is_archived ASC, created_at ASC
        "#,
        auth_user.id,
        include_archived
    )
    .fetch_all(&state.pool)
    .await?;

    let today: NaiveDate = Utc::now().date_naive();
    let done_action_ids = sqlx::query_scalar!(
        r#"
        SELECT action_id
        FROM action_logs
        WHERE user_id = $1 AND log_date = $2 AND status = 'done'
        "#,
        auth_user.id,
        today
    )
    .fetch_all(&state.pool)
    .await?;

    let mut actions_by_goal: HashMap<Uuid, Vec<DailyAction>> = HashMap::new();
    for action in actions {
        actions_by_goal
            .entry(action.goal_id)
            .or_default()
            .push(action);
    }

    let response: Vec<GoalWithActionsResponse> = goals
        .into_iter()
        .map(|goal| {
            let goal_actions = actions_by_goal.remove(&goal.id).unwrap_or_default();
            build_goal_response(goal, goal_actions, &done_action_ids)
        })
        .collect();

    Ok(Json(response))
}

#[utoipa::path(
    patch,
    path = "/v1/goals/{id}",
    request_body = UpdateGoalRequest,
    params(("id" = Uuid, Path, description = "Goal ID")),
    responses(
        (status = 200, description = "Updated goal", body = GoalWithActionsResponse),
        (status = 400, description = "Invalid input"),
        (status = 404, description = "Goal not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Goals"
)]
pub async fn update_goal(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(goal_id): Path<Uuid>,
    Json(payload): Json<UpdateGoalRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let title = match payload.title {
        Some(t) => Some(validate_title(&t, "Goal")?),
        None => None,
    };
    let has_description = payload.description.is_some();
    let description = match payload.description {
        Some(d) => validate_description(Some(d))?,
        None => None,
    };
    let color_hex = match payload.color_hex {
        Some(c) => Some(validate_color_hex(Some(c))?),
        None => None,
    };
    let target_days = match payload.target_milestone_days {
        Some(days) => Some(validate_target_days(Some(days))?),
        None => None,
    };

    let goal = sqlx::query_as!(
        Goal,
        r#"
        UPDATE goals
        SET
            title = COALESCE($1, title),
            description = CASE WHEN $2 THEN $3 ELSE description END,
            color_hex = COALESCE($4, color_hex),
            target_milestone_days = COALESCE($5, target_milestone_days),
            updated_at = now()
        WHERE id = $6 AND user_id = $7
        RETURNING id, user_id, title, description, start_date, target_milestone_days,
                  color_hex, is_archived, archived_at, created_at, updated_at
        "#,
        title,
        has_description,
        description,
        color_hex,
        target_days,
        goal_id,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("Goal not found".into()))?;

    let actions = sqlx::query_as!(
        DailyAction,
        r#"
        SELECT id, goal_id, user_id, title,
               COALESCE(duration_minutes, 20)::integer as "duration_minutes!",
               coin_reward, is_archived, archived_at, created_at, updated_at
        FROM daily_actions
        WHERE goal_id = $1 AND user_id = $2 AND is_archived = FALSE
        ORDER BY created_at ASC
        "#,
        goal.id,
        auth_user.id
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(build_goal_response(goal, actions, &[])))
}

#[utoipa::path(
    post,
    path = "/v1/goals/{id}/archive",
    params(("id" = Uuid, Path, description = "Goal ID")),
    responses(
        (status = 200, description = "Goal archived", body = GoalWithActionsResponse),
        (status = 404, description = "Goal not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Goals"
)]
pub async fn archive_goal(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(goal_id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let mut tx = state.pool.begin().await?;

    let goal = sqlx::query_as!(
        Goal,
        r#"
        UPDATE goals
        SET is_archived = TRUE,
            archived_at = COALESCE(archived_at, now()),
            updated_at = now()
        WHERE id = $1 AND user_id = $2
        RETURNING id, user_id, title, description, start_date, target_milestone_days,
                  color_hex, is_archived, archived_at, created_at, updated_at
        "#,
        goal_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("Goal not found".into()))?;

    let actions = sqlx::query_as!(
        DailyAction,
        r#"
        UPDATE daily_actions
        SET is_archived = TRUE,
            archived_at = COALESCE(archived_at, now()),
            updated_at = now()
        WHERE goal_id = $1 AND user_id = $2 AND is_archived = FALSE
        RETURNING id, goal_id, user_id, title,
                  COALESCE(duration_minutes, 20)::integer as "duration_minutes!",
                  coin_reward, is_archived, archived_at, created_at, updated_at
        "#,
        goal.id,
        auth_user.id
    )
    .fetch_all(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Json(build_goal_response(goal, actions, &[])))
}

#[utoipa::path(
    post,
    path = "/v1/goals/{id}/actions",
    request_body = AddActionRequest,
    params(("id" = Uuid, Path, description = "Goal ID")),
    responses(
        (status = 201, description = "Action added to goal", body = ActionResponse),
        (status = 400, description = "Invalid input"),
        (status = 403, description = "Free plan limit reached"),
        (status = 404, description = "Goal not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Goals"
)]
pub async fn add_action(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(goal_id): Path<Uuid>,
    Json(payload): Json<AddActionRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let title = validate_title(&payload.title, "Action")?;
    let minutes = validate_minutes(payload.duration_minutes)?;
    let coins = validate_coins(payload.coin_reward, minutes)?;

    let mut tx = state.pool.begin().await?;

    let goal = sqlx::query_as!(
        Goal,
        r#"
        SELECT id, user_id, title, description, start_date, target_milestone_days,
               color_hex, is_archived, archived_at, created_at, updated_at
        FROM goals
        WHERE id = $1 AND user_id = $2
        FOR UPDATE
        "#,
        goal_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("Goal not found".into()))?;

    if goal.is_archived {
        return Err(ApiError::BadRequest(
            "Cannot add an action to an archived goal".into(),
        ));
    }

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
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    if !has_premium(&user) {
        let active_actions_count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*)::bigint as "count!"
            FROM daily_actions
            WHERE goal_id = $1 AND user_id = $2 AND is_archived = FALSE
            "#,
            goal_id,
            auth_user.id
        )
        .fetch_one(&mut *tx)
        .await?;

        if active_actions_count >= FREE_MAX_ACTIVE_ACTIONS_PER_GOAL {
            return Err(ApiError::Forbidden(format!(
                "Free plan allows up to {FREE_MAX_ACTIVE_ACTIONS_PER_GOAL} active actions per goal"
            )));
        }
    }

    let action = sqlx::query_as!(
        DailyAction,
        r#"
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
        VALUES ($1, $2, $3, $4, $5)
        RETURNING id, goal_id, user_id, title,
                  COALESCE(duration_minutes, 20)::integer as "duration_minutes!",
                  coin_reward, is_archived, archived_at, created_at, updated_at
        "#,
        goal_id,
        auth_user.id,
        title,
        minutes as i16,
        coins
    )
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok((StatusCode::CREATED, Json(ActionResponse::from(action))))
}

#[utoipa::path(
    patch,
    path = "/v1/actions/{id}",
    request_body = UpdateActionRequest,
    params(("id" = Uuid, Path, description = "Action ID")),
    responses(
        (status = 200, description = "Action updated", body = ActionResponse),
        (status = 400, description = "Invalid input"),
        (status = 404, description = "Action not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Goals"
)]
pub async fn update_action(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(action_id): Path<Uuid>,
    Json(payload): Json<UpdateActionRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let title = match payload.title {
        Some(t) => Some(validate_title(&t, "Action")?),
        None => None,
    };
    let minutes = match payload.duration_minutes {
        Some(m) => Some(validate_minutes(m)?),
        None => None,
    };
    let coins = match payload.coin_reward {
        Some(c) => Some(validate_explicit_coins(c)?),
        None => None,
    };

    let action = sqlx::query_as!(
        DailyAction,
        r#"
        UPDATE daily_actions
        SET
            title = COALESCE($1, title),
            duration_minutes = COALESCE($2, duration_minutes),
            coin_reward = COALESCE($3, coin_reward),
            updated_at = now()
        WHERE id = $4 AND user_id = $5
        RETURNING id, goal_id, user_id, title,
                  COALESCE(duration_minutes, 20)::integer as "duration_minutes!",
                  coin_reward, is_archived, archived_at, created_at, updated_at
        "#,
        title,
        minutes.map(|m| m as i16),
        coins,
        action_id,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("Action not found".into()))?;

    Ok(Json(ActionResponse::from(action)))
}

#[utoipa::path(
    post,
    path = "/v1/actions/{id}/archive",
    params(("id" = Uuid, Path, description = "Action ID")),
    responses(
        (status = 200, description = "Action archived", body = ActionResponse),
        (status = 404, description = "Action not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Goals"
)]
pub async fn archive_action(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(action_id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let action = sqlx::query_as!(
        DailyAction,
        r#"
        UPDATE daily_actions
        SET is_archived = TRUE,
            archived_at = COALESCE(archived_at, now()),
            updated_at = now()
        WHERE id = $1 AND user_id = $2
        RETURNING id, goal_id, user_id, title,
                  COALESCE(duration_minutes, 20)::integer as "duration_minutes!",
                  coin_reward, is_archived, archived_at, created_at, updated_at
        "#,
        action_id,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("Action not found".into()))?;

    Ok(Json(ActionResponse::from(action)))
}
