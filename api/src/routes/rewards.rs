use axum::{
    Json,
    extract::{Extension, Path, Query},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use utoipa::IntoParams;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    errors::ApiError,
    models::{
        CreateRewardRequest, FREE_MAX_ACTIVE_REWARDS, ListRedemptionsResponse, ListRewardsResponse,
        MAX_REWARD_PRICE, MIN_REWARD_PRICE_NO_ACTIONS, PriceSuggestionResponse,
        REWARD_RATE_LIMIT_PER_MIN, RedeemRewardResponse, RewardCategory, RewardRedemptionResponse,
        RewardResponse, UpdateRewardRequest, User, UserRole, has_premium,
    },
};

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
pub struct ListRedemptionsQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn validate_reward_name(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest("Reward name cannot be empty".into()));
    }
    if trimmed.chars().count() > 60 {
        return Err(ApiError::BadRequest(
            "Reward name must be 60 characters or fewer".into(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(ApiError::BadRequest(
            "Reward name cannot contain control characters".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn minimum_price_for_planned(active_actions: i64, planned_coins: i64) -> i32 {
    if active_actions <= 0 || planned_coins <= 0 {
        return MIN_REWARD_PRICE_NO_ACTIONS;
    }
    let ceil_one_and_half = (planned_coins * 3 + 1) / 2;
    let rounded_up_5 = ((ceil_one_and_half + 4) / 5) * 5;
    (rounded_up_5 as i32).min(MAX_REWARD_PRICE)
}

fn validate_reward_price(price: i32, minimum: i32) -> Result<i32, ApiError> {
    if price < minimum {
        return Err(ApiError::BadRequest(format!(
            "Reward price must be at least {minimum} coins"
        )));
    }
    if price > MAX_REWARD_PRICE {
        return Err(ApiError::BadRequest(format!(
            "Reward price cannot exceed {MAX_REWARD_PRICE} coins"
        )));
    }
    Ok(price)
}

fn round_nearest_5_clamped(raw: f64, minimum: i32) -> i32 {
    let rounded = ((raw / 5.0).round() as i32) * 5;
    rounded.clamp(minimum, MAX_REWARD_PRICE)
}

struct RewardRow {
    id: Uuid,
    title: String,
    category: String,
    coin_cost: i32,
    archived_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn build_reward_response(row: RewardRow, balance: i32) -> RewardResponse {
    let affordable = balance >= row.coin_cost;
    let coins_needed = if affordable {
        0
    } else {
        row.coin_cost - balance
    };
    RewardResponse {
        id: row.id,
        name: row.title,
        category: RewardCategory::from_db(&row.category),
        price: row.coin_cost,
        affordable,
        coins_needed,
        archived_at: row.archived_at,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

async fn fetch_planned_and_minimum<'e, E>(
    executor: E,
    user_id: Uuid,
) -> Result<(i32, i32), ApiError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let row = sqlx::query!(
        r#"
        SELECT COUNT(da.id)::bigint AS "active_actions!",
               COALESCE(SUM(da.coin_reward), 0)::bigint AS "planned_coins!"
        FROM daily_actions da
        INNER JOIN goals g ON g.id = da.goal_id AND g.is_archived = FALSE
        WHERE da.user_id = $1 AND da.is_archived = FALSE
        "#,
        user_id
    )
    .fetch_one(executor)
    .await?;

    let minimum = minimum_price_for_planned(row.active_actions, row.planned_coins);
    let planned_daily = row.planned_coins.clamp(0, i32::MAX as i64) as i32;
    Ok((planned_daily, minimum))
}

#[utoipa::path(
    get,
    path = "/v1/rewards",
    responses(
        (status = 200, description = "List active rewards newest first", body = ListRewardsResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Rewards"
)]
pub async fn list_rewards(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    let balance = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", auth_user.id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let rows = sqlx::query_as!(
        RewardRow,
        r#"
        SELECT id, title, category, coin_cost, archived_at, created_at, updated_at
        FROM rewards
        WHERE user_id = $1 AND archived_at IS NULL AND is_archived = FALSE
        ORDER BY created_at DESC, id DESC
        "#,
        auth_user.id
    )
    .fetch_all(&state.pool)
    .await?;

    let rewards = rows
        .into_iter()
        .map(|r| build_reward_response(r, balance))
        .collect();

    Ok(Json(ListRewardsResponse {
        rewards,
        coin_balance: balance,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/rewards/price-suggestion",
    responses(
        (status = 200, description = "Suggested small/medium/big prices and minimum", body = PriceSuggestionResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Rewards"
)]
pub async fn get_price_suggestion(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, ApiError> {
    let user_tz_row = sqlx::query!(
        r#"
        SELECT COALESCE(NULLIF(timezone, ''), 'UTC') AS "tz!",
               (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date AS "local_today!"
        FROM users
        WHERE id = $1
        "#,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let (planned_daily_coins, minimum) =
        fetch_planned_and_minimum(&state.pool, auth_user.id).await?;

    let earned = sqlx::query!(
        r#"
        SELECT
            COUNT(DISTINCT COALESCE(award_date, (created_at AT TIME ZONE $2)::date))::bigint AS "days_with_data!",
            COALESCE(SUM(amount), 0)::bigint AS "total_earned!"
        FROM coin_transactions
        WHERE user_id = $1
          AND ref_type IN ('habit_tick', 'todo_completed')
          AND amount > 0
          AND COALESCE(award_date, (created_at AT TIME ZONE $2)::date)
              BETWEEN ($3::date - INTERVAL '13 days')::date AND $3::date
        "#,
        auth_user.id,
        user_tz_row.tz,
        user_tz_row.local_today
    )
    .fetch_one(&state.pool)
    .await?;

    let days_with_data = earned.days_with_data;
    let used_fallback = days_with_data < 3;
    let average_daily_coins = if used_fallback {
        (planned_daily_coins as f64) * 0.6
    } else {
        (earned.total_earned as f64) / 14.0
    };

    let small = round_nearest_5_clamped(average_daily_coins * 3.0, minimum);
    let medium = round_nearest_5_clamped(average_daily_coins * 6.0, minimum);
    let big = round_nearest_5_clamped(average_daily_coins * 20.0, minimum);

    Ok(Json(PriceSuggestionResponse {
        minimum,
        planned_daily_coins,
        average_daily_coins,
        days_with_data,
        used_fallback,
        small,
        medium,
        big,
    }))
}

#[utoipa::path(
    post,
    path = "/v1/rewards",
    request_body = CreateRewardRequest,
    responses(
        (status = 201, description = "Reward created", body = RewardResponse),
        (status = 400, description = "Invalid input"),
        (status = 403, description = "Free plan reward limit reached")
    ),
    security(("bearer_auth" = [])),
    tag = "Rewards"
)]
pub async fn create_reward(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Json(payload): Json<CreateRewardRequest>,
) -> Result<impl IntoResponse, ApiError> {
    state
        .rate_limiter
        .check(
            &format!("reward_create:{}", auth_user.id),
            REWARD_RATE_LIMIT_PER_MIN,
            Duration::from_secs(60),
        )
        .await?;

    let name = validate_reward_name(&payload.name)?;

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
        let active_count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*)::bigint as "count!"
            FROM rewards
            WHERE user_id = $1 AND archived_at IS NULL AND is_archived = FALSE
            "#,
            auth_user.id
        )
        .fetch_one(&mut *tx)
        .await?;

        if active_count >= FREE_MAX_ACTIVE_REWARDS {
            return Err(ApiError::LimitReached {
                code: "REWARD_LIMIT_REACHED",
                message: format!("Free plan allows up to {FREE_MAX_ACTIVE_REWARDS} active rewards"),
            });
        }
    }

    let (_, minimum) = fetch_planned_and_minimum(&mut *tx, auth_user.id).await?;
    let price = validate_reward_price(payload.price, minimum)?;
    let category_str = payload.category.as_str();

    let row = sqlx::query_as!(
        RewardRow,
        r#"
        INSERT INTO rewards (user_id, title, category, coin_cost)
        VALUES ($1, $2, $3, $4)
        RETURNING id, title, category, coin_cost, archived_at, created_at, updated_at
        "#,
        auth_user.id,
        name,
        category_str,
        price
    )
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(build_reward_response(row, user.coin_balance)),
    ))
}

#[utoipa::path(
    patch,
    path = "/v1/rewards/{id}",
    params(("id" = Uuid, Path, description = "Reward ID")),
    request_body = UpdateRewardRequest,
    responses(
        (status = 200, description = "Reward updated", body = RewardResponse),
        (status = 400, description = "Invalid input"),
        (status = 404, description = "Reward not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Rewards"
)]
pub async fn update_reward(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(reward_id): Path<Uuid>,
    Json(payload): Json<UpdateRewardRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let name = match payload.name {
        Some(n) => Some(validate_reward_name(&n)?),
        None => None,
    };

    let mut tx = state.pool.begin().await?;

    let balance = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", auth_user.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let existing = sqlx::query!(
        r#"
        SELECT id
        FROM rewards
        WHERE id = $1 AND user_id = $2 AND archived_at IS NULL AND is_archived = FALSE
        FOR UPDATE
        "#,
        reward_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("Reward not found".into()))?;

    let price = match payload.price {
        Some(p) => {
            let (_, minimum) = fetch_planned_and_minimum(&mut *tx, auth_user.id).await?;
            Some(validate_reward_price(p, minimum)?)
        }
        None => None,
    };
    let category_str = payload.category.map(|c| c.as_str().to_string());

    let updated = sqlx::query_as!(
        RewardRow,
        r#"
        UPDATE rewards
        SET title = COALESCE($1, title),
            category = COALESCE($2, category),
            coin_cost = COALESCE($3, coin_cost),
            updated_at = now()
        WHERE id = $4 AND user_id = $5
        RETURNING id, title, category, coin_cost, archived_at, created_at, updated_at
        "#,
        name,
        category_str,
        price,
        existing.id,
        auth_user.id
    )
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Json(build_reward_response(updated, balance)))
}

#[utoipa::path(
    post,
    path = "/v1/rewards/{id}/archive",
    params(("id" = Uuid, Path, description = "Reward ID")),
    responses(
        (status = 200, description = "Reward archived", body = RewardResponse),
        (status = 404, description = "Reward not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Rewards"
)]
pub async fn archive_reward(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(reward_id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let balance = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", auth_user.id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let archived = sqlx::query_as!(
        RewardRow,
        r#"
        UPDATE rewards
        SET is_archived = TRUE,
            archived_at = COALESCE(archived_at, now()),
            updated_at = now()
        WHERE id = $1 AND user_id = $2 AND archived_at IS NULL AND is_archived = FALSE
        RETURNING id, title, category, coin_cost, archived_at, created_at, updated_at
        "#,
        reward_id,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("Reward not found".into()))?;

    Ok(Json(build_reward_response(archived, balance)))
}

#[utoipa::path(
    post,
    path = "/v1/rewards/{id}/redeem",
    params(("id" = Uuid, Path, description = "Reward ID")),
    responses(
        (status = 200, description = "Reward redeemed (or idempotent replay)", body = RedeemRewardResponse),
        (status = 400, description = "Missing/invalid Idempotency-Key or unexpected body"),
        (status = 404, description = "Reward not found"),
        (status = 409, description = "Insufficient coins or idempotency key mismatch")
    ),
    security(("bearer_auth" = [])),
    tag = "Rewards"
)]
pub async fn redeem_reward(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(reward_id): Path<Uuid>,
    headers: HeaderMap,
    body: String,
) -> Result<impl IntoResponse, ApiError> {
    state
        .rate_limiter
        .check(
            &format!("reward_redeem:{}", auth_user.id),
            REWARD_RATE_LIMIT_PER_MIN,
            Duration::from_secs(60),
        )
        .await?;

    if !body.is_empty() {
        return Err(ApiError::BadRequest(
            "Redeem endpoint does not accept a request body".into(),
        ));
    }

    let raw_key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Idempotency-Key header is required".into()))?;

    let idempotency_key = Uuid::parse_str(raw_key)
        .map_err(|_| ApiError::BadRequest("Idempotency-Key header must be a valid UUID".into()))?;

    let mut tx = state.pool.begin().await?;

    // Lock the user row first so parallel redeems serialize safely on balance & idempotency.
    let user_row = sqlx::query!(
        r#"
        SELECT coin_balance,
               (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date AS "local_today!"
        FROM users
        WHERE id = $1
        FOR UPDATE
        "#,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    // Check existing idempotent redemption for this user + key inside the locked transaction.
    let existing_redemption = sqlx::query!(
        r#"
        SELECT rr.id, rr.reward_id, rr.coins_spent, rr.idempotency_key, rr.redeemed_at,
               r.title AS reward_name, r.category
        FROM reward_redemptions rr
        INNER JOIN rewards r ON r.id = rr.reward_id
        WHERE rr.user_id = $1 AND rr.idempotency_key = $2
        "#,
        auth_user.id,
        idempotency_key
    )
    .fetch_optional(&mut *tx)
    .await?;

    if let Some(prev) = existing_redemption {
        if prev.reward_id != reward_id {
            return Err(ApiError::Conflict {
                code: "IDEMPOTENCY_KEY_MISMATCH",
                message: "Idempotency-Key was already used for a different reward".into(),
                coins_needed: None,
            });
        }
        tx.commit().await?;
        return Ok(Json(RedeemRewardResponse {
            redemption: RewardRedemptionResponse {
                id: prev.id,
                reward_id: prev.reward_id,
                reward_name: prev.reward_name,
                category: RewardCategory::from_db(&prev.category),
                cost_at_time: prev.coins_spent,
                idempotency_key: prev.idempotency_key,
                redeemed_at: prev.redeemed_at,
            },
            coin_balance: user_row.coin_balance,
            replayed: true,
        }));
    }

    let reward = sqlx::query!(
        r#"
        SELECT id, title, category, coin_cost
        FROM rewards
        WHERE id = $1 AND user_id = $2 AND archived_at IS NULL AND is_archived = FALSE
        FOR UPDATE
        "#,
        reward_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("Reward not found".into()))?;

    let price = reward.coin_cost;
    if user_row.coin_balance < price {
        let coins_needed = price - user_row.coin_balance;
        return Err(ApiError::Conflict {
            code: "INSUFFICIENT_COINS",
            message: format!("Need {coins_needed} more coins to redeem {}", reward.title),
            coins_needed: Some(coins_needed),
        });
    }

    let redemption = sqlx::query!(
        r#"
        INSERT INTO reward_redemptions (reward_id, user_id, coins_spent, idempotency_key)
        VALUES ($1, $2, $3, $4)
        RETURNING id, redeemed_at
        "#,
        reward.id,
        auth_user.id,
        price,
        idempotency_key
    )
    .fetch_one(&mut *tx)
    .await?;

    let award_date: NaiveDate = user_row.local_today;
    sqlx::query!(
        r#"
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
        VALUES ($1, $2, 'reward_redeem', $3, $4, $5)
        "#,
        auth_user.id,
        -price,
        redemption.id,
        award_date,
        format!("Redeemed {}", reward.title)
    )
    .execute(&mut *tx)
    .await?;

    let new_balance = sqlx::query_scalar!(
        r#"
        UPDATE users
        SET coin_balance = coin_balance - $1,
            updated_at = now()
        WHERE id = $2
        RETURNING coin_balance
        "#,
        price,
        auth_user.id
    )
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Json(RedeemRewardResponse {
        redemption: RewardRedemptionResponse {
            id: redemption.id,
            reward_id: reward.id,
            reward_name: reward.title,
            category: RewardCategory::from_db(&reward.category),
            cost_at_time: price,
            idempotency_key,
            redeemed_at: redemption.redeemed_at,
        },
        coin_balance: new_balance,
        replayed: false,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/rewards/redemptions",
    params(ListRedemptionsQuery),
    responses(
        (status = 200, description = "Paginated reward redemption history", body = ListRedemptionsResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Rewards"
)]
pub async fn list_redemptions(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<ListRedemptionsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let limit = query.limit.unwrap_or(30);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::BadRequest(
            "limit must be between 1 and 100".into(),
        ));
    }
    let offset = query.offset.unwrap_or(0);
    if offset < 0 {
        return Err(ApiError::BadRequest(
            "offset must be greater than or equal to 0".into(),
        ));
    }

    let rows = sqlx::query!(
        r#"
        SELECT rr.id, rr.reward_id, r.title AS reward_name, r.category,
               rr.coins_spent, rr.idempotency_key, rr.redeemed_at
        FROM reward_redemptions rr
        INNER JOIN rewards r ON r.id = rr.reward_id
        WHERE rr.user_id = $1
        ORDER BY rr.redeemed_at DESC, rr.id DESC
        LIMIT $2 OFFSET $3
        "#,
        auth_user.id,
        limit,
        offset
    )
    .fetch_all(&state.pool)
    .await?;

    let redemptions = rows
        .into_iter()
        .map(|row| RewardRedemptionResponse {
            id: row.id,
            reward_id: row.reward_id,
            reward_name: row.reward_name,
            category: RewardCategory::from_db(&row.category),
            cost_at_time: row.coins_spent,
            idempotency_key: row.idempotency_key,
            redeemed_at: row.redeemed_at,
        })
        .collect();

    Ok(Json(ListRedemptionsResponse {
        redemptions,
        limit,
        offset,
    }))
}
