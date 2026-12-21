use axum::{
    Json,
    extract::{Extension, Path, Query},
    response::IntoResponse,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Deserialize;
use std::sync::Arc;
use utoipa::IntoParams;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    errors::ApiError,
    models::{CoinLedgerEntry, TickResponse, TickStatus, UndoTickResponse, UpsertTickRequest},
};

const MAX_EDIT_BACKDAYS: i64 = 7;
const MAX_LIST_RANGE_DAYS: i64 = 365;
const MAX_TICK_NOTES_CHARS: usize = 500;

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListTicksQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct UndoTickQuery {
    pub date: Option<NaiveDate>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct LedgerQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub(crate) struct UserTickGuard {
    pub(crate) coin_balance: i32,
    pub(crate) timezone_updated_at: Option<DateTime<Utc>>,
    pub(crate) last_coin_award_date: Option<NaiveDate>,
    pub(crate) last_coin_award_at: Option<DateTime<Utc>>,
    pub(crate) local_today: NaiveDate,
}

pub(crate) fn can_earn_today_coins(guard: &UserTickGuard, target_date: NaiveDate) -> bool {
    if target_date != guard.local_today {
        return false;
    }

    // Reject backward timezone jumps that move "today" earlier than a date already paid.
    if guard
        .last_coin_award_date
        .is_some_and(|last_date| guard.local_today < last_date)
    {
        return false;
    }

    // Reject forward timezone jumps within 24h of both the timezone change and the last payout.
    if let (Some(tz_at), Some(award_at), Some(award_date)) = (
        guard.timezone_updated_at,
        guard.last_coin_award_at,
        guard.last_coin_award_date,
    ) {
        let now = Utc::now();
        if guard.local_today != award_date
            && (now - tz_at) < Duration::hours(24)
            && (now - award_at) < Duration::hours(24)
        {
            return false;
        }
    }

    true
}

fn validate_edit_window(target_date: NaiveDate, local_today: NaiveDate) -> Result<(), ApiError> {
    if target_date > local_today {
        return Err(ApiError::BadRequest("Cannot tick a future date".into()));
    }
    if (local_today - target_date).num_days() > MAX_EDIT_BACKDAYS {
        return Err(ApiError::BadRequest(format!(
            "Can only edit ticks from the last {MAX_EDIT_BACKDAYS} days"
        )));
    }
    Ok(())
}

#[utoipa::path(
    get,
    path = "/v1/ticks",
    params(ListTicksQuery),
    responses(
        (status = 200, description = "List ticks in date range", body = Vec<TickResponse>),
        (status = 400, description = "Invalid date range")
    ),
    security(("bearer_auth" = [])),
    tag = "Ticks"
)]
pub async fn list_ticks(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<ListTicksQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let row = sqlx::query!(
        r#"
        SELECT coin_balance,
               (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!"
        FROM users
        WHERE id = $1
        "#,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let to_date = query.to.unwrap_or(row.local_today);
    let from_date = query.from.unwrap_or_else(|| to_date - Duration::days(6));

    if from_date > to_date {
        return Err(ApiError::BadRequest(
            "'from' date cannot be after 'to' date".into(),
        ));
    }
    if (to_date - from_date).num_days() > MAX_LIST_RANGE_DAYS {
        return Err(ApiError::BadRequest(format!(
            "Date range cannot exceed {MAX_LIST_RANGE_DAYS} days"
        )));
    }

    let logs = sqlx::query!(
        r#"
        SELECT id, action_id, log_date, status, coins_earned, completed_at, notes
        FROM action_logs
        WHERE user_id = $1 AND log_date BETWEEN $2 AND $3
        ORDER BY log_date DESC, completed_at DESC
        "#,
        auth_user.id,
        from_date,
        to_date
    )
    .fetch_all(&state.pool)
    .await?;

    let response: Vec<TickResponse> = logs
        .into_iter()
        .map(|l| TickResponse {
            id: l.id,
            action_id: l.action_id,
            log_date: l.log_date,
            status: l.status,
            coins_earned: l.coins_earned,
            coin_balance: row.coin_balance,
            completed_at: l.completed_at,
            notes: l.notes,
        })
        .collect();

    Ok(Json(response))
}

#[utoipa::path(
    put,
    path = "/v1/actions/{id}/tick",
    request_body = UpsertTickRequest,
    params(("id" = Uuid, Path, description = "Action ID")),
    responses(
        (status = 200, description = "Tick recorded", body = TickResponse),
        (status = 400, description = "Invalid date or input"),
        (status = 404, description = "Action not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Ticks"
)]
pub async fn upsert_tick(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(action_id): Path<Uuid>,
    Json(payload): Json<UpsertTickRequest>,
) -> Result<impl IntoResponse, ApiError> {
    if let Some(ref notes) = payload.notes
        && (notes.len() > MAX_TICK_NOTES_CHARS * 4 || notes.chars().count() > MAX_TICK_NOTES_CHARS)
    {
        return Err(ApiError::BadRequest(format!(
            "Notes must be {MAX_TICK_NOTES_CHARS} characters or fewer"
        )));
    }

    let mut tx = state.pool.begin().await?;

    let guard_row = sqlx::query!(
        r#"
        SELECT coin_balance, timezone_updated_at, last_coin_award_date, last_coin_award_at,
               (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!"
        FROM users
        WHERE id = $1
        FOR UPDATE
        "#,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let guard = UserTickGuard {
        coin_balance: guard_row.coin_balance,
        timezone_updated_at: guard_row.timezone_updated_at,
        last_coin_award_date: guard_row.last_coin_award_date,
        last_coin_award_at: guard_row.last_coin_award_at,
        local_today: guard_row.local_today,
    };

    let action = sqlx::query!(
        r#"
        SELECT id, title, coin_reward, is_archived
        FROM daily_actions
        WHERE id = $1 AND user_id = $2
        "#,
        action_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("Action not found".into()))?;

    if action.is_archived {
        return Err(ApiError::BadRequest(
            "Cannot tick an archived action".into(),
        ));
    }

    let target_date = payload.date.unwrap_or(guard.local_today);
    validate_edit_window(target_date, guard.local_today)?;

    let existing = sqlx::query!(
        r#"
        SELECT id, status, coins_earned, completed_at, notes
        FROM action_logs
        WHERE action_id = $1 AND log_date = $2
        FOR UPDATE
        "#,
        action_id,
        target_date
    )
    .fetch_optional(&mut *tx)
    .await?;

    let mut balance = guard.coin_balance;
    let status_str = payload.status.as_str();

    let (log_id, final_status, final_coins, final_completed_at, final_notes) = match existing {
        None => {
            let potential_coins = if payload.status == TickStatus::Done
                && can_earn_today_coins(&guard, target_date)
            {
                action.coin_reward.clamp(1, 50)
            } else {
                0
            };

            let inserted = sqlx::query!(
                r#"
                INSERT INTO action_logs (action_id, user_id, log_date, status, coins_earned, notes)
                VALUES ($1, $2, $3, $4, $5, $6)
                ON CONFLICT (action_id, log_date) DO NOTHING
                RETURNING id, status, coins_earned, completed_at, notes
                "#,
                action_id,
                auth_user.id,
                target_date,
                status_str,
                potential_coins,
                payload.notes
            )
            .fetch_optional(&mut *tx)
            .await?;

            if let Some(row) = inserted {
                let mut credited_coins = 0;
                if row.coins_earned > 0 {
                    let tx_inserted = sqlx::query_scalar!(
                        r#"
                        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
                        VALUES ($1, $2, 'habit_tick', $3, $4, $5)
                        ON CONFLICT (ref_type, ref_id) DO NOTHING
                        RETURNING id
                        "#,
                        auth_user.id,
                        row.coins_earned,
                        row.id,
                        target_date,
                        format!("Completed {}", action.title)
                    )
                    .fetch_optional(&mut *tx)
                    .await?;

                    if tx_inserted.is_some() {
                        credited_coins = row.coins_earned;
                        balance = sqlx::query_scalar!(
                            r#"
                            UPDATE users
                            SET coin_balance = coin_balance + $1,
                                last_coin_award_date = GREATEST(COALESCE(last_coin_award_date, $2), $2),
                                last_coin_award_at = now(),
                                updated_at = now()
                            WHERE id = $3
                            RETURNING coin_balance
                            "#,
                            credited_coins,
                            target_date,
                            auth_user.id
                        )
                        .fetch_one(&mut *tx)
                        .await?;
                    }
                }
                (
                    row.id,
                    row.status,
                    credited_coins,
                    row.completed_at,
                    row.notes,
                )
            } else {
                let row = sqlx::query!(
                    r#"
                    SELECT id, status, coins_earned, completed_at, notes
                    FROM action_logs
                    WHERE action_id = $1 AND log_date = $2
                    "#,
                    action_id,
                    target_date
                )
                .fetch_one(&mut *tx)
                .await?;
                (
                    row.id,
                    row.status,
                    row.coins_earned,
                    row.completed_at,
                    row.notes,
                )
            }
        }
        Some(row) => {
            if row.status == status_str {
                let updated = sqlx::query!(
                    r#"
                    UPDATE action_logs
                    SET notes = COALESCE($1, notes)
                    WHERE id = $2
                    RETURNING id, status, coins_earned, completed_at, notes
                    "#,
                    payload.notes,
                    row.id
                )
                .fetch_one(&mut *tx)
                .await?;
                (
                    updated.id,
                    updated.status,
                    updated.coins_earned,
                    updated.completed_at,
                    updated.notes,
                )
            } else if row.status == "done" && payload.status == TickStatus::Missed {
                if row.coins_earned > 0 {
                    let rev_inserted = sqlx::query_scalar!(
                        r#"
                        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
                        VALUES ($1, $2, 'habit_reversal', $3, $4, $5)
                        ON CONFLICT (ref_type, ref_id) DO NOTHING
                        RETURNING id
                        "#,
                        auth_user.id,
                        -row.coins_earned,
                        row.id,
                        target_date,
                        format!("Marked {} missed", action.title)
                    )
                    .fetch_optional(&mut *tx)
                    .await?;

                    if rev_inserted.is_some() {
                        balance = sqlx::query_scalar!(
                            r#"
                            UPDATE users
                            SET coin_balance = coin_balance - $1,
                                updated_at = now()
                            WHERE id = $2
                            RETURNING coin_balance
                            "#,
                            row.coins_earned,
                            auth_user.id
                        )
                        .fetch_one(&mut *tx)
                        .await?;
                    }
                }

                let updated = sqlx::query!(
                    r#"
                    UPDATE action_logs
                    SET status = 'missed',
                        coins_earned = 0,
                        completed_at = now(),
                        notes = COALESCE($1, notes)
                    WHERE id = $2
                    RETURNING id, status, coins_earned, completed_at, notes
                    "#,
                    payload.notes,
                    row.id
                )
                .fetch_one(&mut *tx)
                .await?;
                (
                    updated.id,
                    updated.status,
                    updated.coins_earned,
                    updated.completed_at,
                    updated.notes,
                )
            } else {
                // Transition from missed -> done
                let potential_coins = if can_earn_today_coins(&guard, target_date) {
                    action.coin_reward.clamp(1, 50)
                } else {
                    0
                };
                let mut credited_coins = 0;
                if potential_coins > 0 {
                    let tx_inserted = sqlx::query_scalar!(
                        r#"
                        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
                        VALUES ($1, $2, 'habit_tick', $3, $4, $5)
                        ON CONFLICT (ref_type, ref_id) DO NOTHING
                        RETURNING id
                        "#,
                        auth_user.id,
                        potential_coins,
                        row.id,
                        target_date,
                        format!("Completed {}", action.title)
                    )
                    .fetch_optional(&mut *tx)
                    .await?;

                    if tx_inserted.is_some() {
                        credited_coins = potential_coins;
                        balance = sqlx::query_scalar!(
                            r#"
                            UPDATE users
                            SET coin_balance = coin_balance + $1,
                                last_coin_award_date = GREATEST(COALESCE(last_coin_award_date, $2), $2),
                                last_coin_award_at = now(),
                                updated_at = now()
                            WHERE id = $3
                            RETURNING coin_balance
                            "#,
                            credited_coins,
                            target_date,
                            auth_user.id
                        )
                        .fetch_one(&mut *tx)
                        .await?;
                    }
                }

                let updated = sqlx::query!(
                    r#"
                    UPDATE action_logs
                    SET status = 'done',
                        coins_earned = $1,
                        completed_at = now(),
                        notes = COALESCE($2, notes)
                    WHERE id = $3
                    RETURNING id, status, coins_earned, completed_at, notes
                    "#,
                    credited_coins,
                    payload.notes,
                    row.id
                )
                .fetch_one(&mut *tx)
                .await?;
                (
                    updated.id,
                    updated.status,
                    updated.coins_earned,
                    updated.completed_at,
                    updated.notes,
                )
            }
        }
    };

    tx.commit().await?;

    Ok(Json(TickResponse {
        id: log_id,
        action_id,
        log_date: target_date,
        status: final_status,
        coins_earned: final_coins,
        coin_balance: balance,
        completed_at: final_completed_at,
        notes: final_notes,
    }))
}

#[utoipa::path(
    delete,
    path = "/v1/actions/{id}/tick",
    params(
        ("id" = Uuid, Path, description = "Action ID"),
        UndoTickQuery
    ),
    responses(
        (status = 200, description = "Tick undone and coins reversed", body = UndoTickResponse),
        (status = 400, description = "Invalid date"),
        (status = 404, description = "Tick not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Ticks"
)]
pub async fn undo_tick(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(action_id): Path<Uuid>,
    Query(query): Query<UndoTickQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let mut tx = state.pool.begin().await?;

    let user_row = sqlx::query!(
        r#"
        SELECT coin_balance,
               (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!"
        FROM users
        WHERE id = $1
        FOR UPDATE
        "#,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let target_date = query.date.unwrap_or(user_row.local_today);
    validate_edit_window(target_date, user_row.local_today)?;

    let action = sqlx::query!(
        r#"
        SELECT id, title
        FROM daily_actions
        WHERE id = $1 AND user_id = $2
        "#,
        action_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("Action not found".into()))?;

    let deleted = sqlx::query!(
        r#"
        DELETE FROM action_logs
        WHERE action_id = $1 AND user_id = $2 AND log_date = $3
        RETURNING id, coins_earned
        "#,
        action_id,
        auth_user.id,
        target_date
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("Tick not found for this date".into()))?;

    let mut balance = user_row.coin_balance;
    let mut coins_reversed = 0;

    if deleted.coins_earned > 0 {
        let rev_inserted = sqlx::query_scalar!(
            r#"
            INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
            VALUES ($1, $2, 'habit_reversal', $3, $4, $5)
            ON CONFLICT (ref_type, ref_id) DO NOTHING
            RETURNING id
            "#,
            auth_user.id,
            -deleted.coins_earned,
            deleted.id,
            target_date,
            format!("Undid {}", action.title)
        )
        .fetch_optional(&mut *tx)
        .await?;

        if rev_inserted.is_some() {
            coins_reversed = deleted.coins_earned;
            balance = sqlx::query_scalar!(
                r#"
                UPDATE users
                SET coin_balance = coin_balance - $1,
                    updated_at = now()
                WHERE id = $2
                RETURNING coin_balance
                "#,
                coins_reversed,
                auth_user.id
            )
            .fetch_one(&mut *tx)
            .await?;
        }
    }

    tx.commit().await?;

    Ok(Json(UndoTickResponse {
        action_id,
        log_date: target_date,
        coins_reversed,
        coin_balance: balance,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/coins/ledger",
    params(LedgerQuery),
    responses(
        (status = 200, description = "Coin ledger entries", body = Vec<CoinLedgerEntry>),
        (status = 401, description = "Unauthorized")
    ),
    security(("bearer_auth" = [])),
    tag = "Ticks"
)]
pub async fn list_coin_ledger(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<LedgerQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);

    let entries = sqlx::query_as!(
        CoinLedgerEntry,
        r#"
        SELECT id, amount, ref_type, ref_id, description, created_at
        FROM coin_transactions
        WHERE user_id = $1
        ORDER BY created_at DESC
        LIMIT $2 OFFSET $3
        "#,
        auth_user.id,
        limit,
        offset
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(entries))
}
