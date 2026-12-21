use axum::{
    Json,
    extract::{Extension, Path, Query},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::NaiveDate;
use serde::Deserialize;
use std::sync::Arc;
use utoipa::IntoParams;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    errors::ApiError,
    models::{
        CompleteTodoResponse, CreateTodoRequest, ListTodosResponse, MAX_OPEN_TODOS,
        MAX_TODOS_PER_DAY, TODO_COIN_REWARD, TODO_DAILY_PAID_CAP, TodoItem, TodoResponse,
        UpdateTodoRequest,
    },
};

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListTodosQuery {
    pub date: Option<NaiveDate>,
}

fn validate_todo_title(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest("To-do title cannot be empty".into()));
    }
    if trimmed.chars().count() > 255 {
        return Err(ApiError::BadRequest(
            "To-do title must be 255 characters or fewer".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_todo_minutes(minutes: Option<i32>) -> Result<i32, ApiError> {
    let val = minutes.unwrap_or(10);
    if !(1..=600).contains(&val) {
        return Err(ApiError::BadRequest(
            "duration_minutes must be between 1 and 600".into(),
        ));
    }
    Ok(val)
}

const MAX_LOOP_MATERIALIZE_DAYS_AHEAD: i64 = 14;
const MAX_LOOP_MATERIALIZE_ROWS: i64 = 100;

async fn materialize_loop_todos(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: Uuid,
    target_date: NaiveDate,
) -> Result<(), ApiError> {
    // Materialize active looped todos whose original/parent date is strictly before target_date.
    // Bounded to MAX_LOOP_MATERIALIZE_ROWS per request so GET cannot create unbounded rows.
    sqlx::query!(
        r#"
        INSERT INTO todos (
            user_id, title, target_date, coin_reward, is_loop, loop_source_id, duration_minutes
        )
        SELECT DISTINCT ON (COALESCE(t.loop_source_id, t.id))
            t.user_id,
            t.title,
            $2,
            t.coin_reward,
            TRUE,
            COALESCE(t.loop_source_id, t.id),
            t.duration_minutes
        FROM todos t
        WHERE t.user_id = $1
          AND t.is_loop = TRUE
          AND t.target_date < $2
          AND NOT EXISTS (
              SELECT 1 FROM todos existing
              WHERE existing.user_id = $1
                AND existing.target_date = $2
                AND (
                    existing.id = COALESCE(t.loop_source_id, t.id)
                    OR existing.loop_source_id = COALESCE(t.loop_source_id, t.id)
                )
          )
        ORDER BY COALESCE(t.loop_source_id, t.id), t.target_date DESC
        LIMIT $3
        ON CONFLICT (user_id, loop_source_id, target_date)
        WHERE loop_source_id IS NOT NULL
        DO NOTHING
        "#,
        user_id,
        target_date,
        MAX_LOOP_MATERIALIZE_ROWS
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn count_paid_todos_for_date(
    executor: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    award_date: NaiveDate,
) -> Result<i64, ApiError> {
    let count = sqlx::query_scalar!(
        r#"
        SELECT COUNT(*)::bigint as "count!"
        FROM coin_transactions
        WHERE user_id = $1 AND ref_type = 'todo_completed' AND award_date = $2
        "#,
        user_id,
        award_date
    )
    .fetch_one(executor)
    .await?;
    Ok(count)
}

#[utoipa::path(
    get,
    path = "/v1/todos",
    params(ListTodosQuery),
    responses(
        (status = 200, description = "List to-dos for date (materializing active loops)", body = ListTodosResponse),
        (status = 401, description = "Unauthorized")
    ),
    security(("bearer_auth" = [])),
    tag = "Todos"
)]
pub async fn list_todos(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<ListTodosQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let mut tx = state.pool.begin().await?;

    let user_row = sqlx::query!(
        r#"
        SELECT coin_balance,
               (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!"
        FROM users
        WHERE id = $1
        "#,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let target_date = query.date.unwrap_or(user_row.local_today);
    let max_materialize_date =
        user_row.local_today + chrono::Duration::days(MAX_LOOP_MATERIALIZE_DAYS_AHEAD);
    if target_date >= user_row.local_today && target_date <= max_materialize_date {
        materialize_loop_todos(&mut tx, auth_user.id, target_date).await?;
    }

    let todos = sqlx::query_as!(
        TodoItem,
        r#"
        SELECT id, user_id, title, target_date, is_completed, completed_at,
               coin_reward, coins_earned, is_loop, loop_source_id,
               COALESCE(duration_minutes, 10)::integer as "duration_minutes!",
               created_at, updated_at
        FROM todos
        WHERE user_id = $1
          AND (
              target_date = $2
              OR (
                  is_loop = FALSE
                  AND is_completed = FALSE
                  AND target_date < $2
                  AND loop_source_id IS NULL
                  AND NOT EXISTS (
                      SELECT 1 FROM todos child WHERE child.loop_source_id = todos.id
                  )
              )
          )
        ORDER BY is_completed ASC, target_date ASC, created_at ASC
        "#,
        auth_user.id,
        target_date
    )
    .fetch_all(&mut *tx)
    .await?;

    let paid_today_count =
        count_paid_todos_for_date(&mut *tx, auth_user.id, user_row.local_today).await?;

    tx.commit().await?;

    Ok(Json(ListTodosResponse {
        date: target_date,
        paid_today_count,
        daily_coin_cap: TODO_DAILY_PAID_CAP,
        max_todos_per_day: MAX_TODOS_PER_DAY,
        coin_balance: user_row.coin_balance,
        todos: todos
            .into_iter()
            .map(|t| TodoResponse::from_item(t, target_date))
            .collect(),
    }))
}

#[utoipa::path(
    post,
    path = "/v1/todos",
    request_body = CreateTodoRequest,
    responses(
        (status = 201, description = "To-do created", body = TodoResponse),
        (status = 400, description = "Invalid input"),
        (status = 403, description = "Daily to-do limit reached")
    ),
    security(("bearer_auth" = [])),
    tag = "Todos"
)]
pub async fn create_todo(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Json(payload): Json<CreateTodoRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let title = validate_todo_title(&payload.title)?;
    let duration_minutes = validate_todo_minutes(payload.duration_minutes)?;
    let is_loop = payload.is_loop.unwrap_or(false);

    let mut tx = state.pool.begin().await?;

    let local_today = sqlx::query_scalar!(
        r#"
        SELECT (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!"
        FROM users
        WHERE id = $1
        FOR UPDATE
        "#,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let target_date = payload.target_date.unwrap_or(local_today);

    let day_count = sqlx::query_scalar!(
        r#"
        SELECT COUNT(*)::bigint as "count!"
        FROM todos
        WHERE user_id = $1 AND target_date = $2
        "#,
        auth_user.id,
        target_date
    )
    .fetch_one(&mut *tx)
    .await?;

    if day_count >= MAX_TODOS_PER_DAY {
        return Err(ApiError::LimitReached {
            code: "TODO_DAILY_LIMIT_REACHED",
            message: format!("You can create up to {MAX_TODOS_PER_DAY} to-dos per day."),
        });
    }

    let open_count = sqlx::query_scalar!(
        r#"
        SELECT COUNT(*)::bigint as "count!"
        FROM todos
        WHERE user_id = $1 AND is_completed = FALSE
        "#,
        auth_user.id
    )
    .fetch_one(&mut *tx)
    .await?;

    if open_count >= MAX_OPEN_TODOS {
        return Err(ApiError::LimitReached {
            code: "TODO_OPEN_LIMIT_REACHED",
            message: format!(
                "You have reached the limit of {MAX_OPEN_TODOS} open to-dos. Complete or delete some first."
            ),
        });
    }

    let todo = sqlx::query_as!(
        TodoItem,
        r#"
        INSERT INTO todos (user_id, title, target_date, coin_reward, is_loop, duration_minutes)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING id, user_id, title, target_date, is_completed, completed_at,
                  coin_reward, coins_earned, is_loop, loop_source_id,
                  COALESCE(duration_minutes, 10)::integer as "duration_minutes!",
                  created_at, updated_at
        "#,
        auth_user.id,
        title,
        target_date,
        TODO_COIN_REWARD,
        is_loop,
        duration_minutes as i16
    )
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok((StatusCode::CREATED, Json(TodoResponse::from(todo))))
}

#[utoipa::path(
    patch,
    path = "/v1/todos/{id}",
    request_body = UpdateTodoRequest,
    params(("id" = Uuid, Path, description = "To-do ID")),
    responses(
        (status = 200, description = "To-do updated", body = TodoResponse),
        (status = 400, description = "Invalid input"),
        (status = 404, description = "To-do not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Todos"
)]
pub async fn update_todo(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(todo_id): Path<Uuid>,
    Json(payload): Json<UpdateTodoRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let title = match payload.title {
        Some(t) => Some(validate_todo_title(&t)?),
        None => None,
    };
    let duration_minutes = match payload.duration_minutes {
        Some(m) => Some(validate_todo_minutes(Some(m))?),
        None => None,
    };

    let mut tx = state.pool.begin().await?;

    if let Some(new_target_date) = payload.target_date {
        sqlx::query!(
            "SELECT id FROM users WHERE id = $1 FOR UPDATE",
            auth_user.id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

        let current_target_date = sqlx::query_scalar!(
            "SELECT target_date FROM todos WHERE id = $1 AND user_id = $2",
            todo_id,
            auth_user.id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound("To-do not found".into()))?;

        if new_target_date != current_target_date {
            let day_count = sqlx::query_scalar!(
                r#"
                SELECT COUNT(*)::bigint as "count!"
                FROM todos
                WHERE user_id = $1 AND target_date = $2
                "#,
                auth_user.id,
                new_target_date
            )
            .fetch_one(&mut *tx)
            .await?;

            if day_count >= MAX_TODOS_PER_DAY {
                return Err(ApiError::LimitReached {
                    code: "TODO_DAILY_LIMIT_REACHED",
                    message: format!("You can create up to {MAX_TODOS_PER_DAY} to-dos per day."),
                });
            }
        }
    }

    let updated = sqlx::query_as!(
        TodoItem,
        r#"
        UPDATE todos
        SET
            title = COALESCE($1, title),
            target_date = COALESCE($2, target_date),
            duration_minutes = COALESCE($3, duration_minutes),
            is_loop = COALESCE($4, is_loop),
            updated_at = now()
        WHERE id = $5 AND user_id = $6
        RETURNING id, user_id, title, target_date, is_completed, completed_at,
                  coin_reward, coins_earned, is_loop, loop_source_id,
                  COALESCE(duration_minutes, 10)::integer as "duration_minutes!",
                  created_at, updated_at
        "#,
        title,
        payload.target_date,
        duration_minutes.map(|m| m as i16),
        payload.is_loop,
        todo_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("To-do not found".into()))?;

    // Propagate loop toggle across the loop family so turning loop off stops all future days.
    if let Some(loop_flag) = payload.is_loop {
        let family_root = updated.loop_source_id.unwrap_or(updated.id);
        sqlx::query!(
            r#"
            UPDATE todos
            SET is_loop = $1, updated_at = now()
            WHERE user_id = $2 AND (id = $3 OR loop_source_id = $3)
            "#,
            loop_flag,
            auth_user.id,
            family_root
        )
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    Ok(Json(TodoResponse::from(updated)))
}

#[utoipa::path(
    post,
    path = "/v1/todos/{id}/complete",
    params(("id" = Uuid, Path, description = "To-do ID")),
    responses(
        (status = 200, description = "To-do completed", body = CompleteTodoResponse),
        (status = 404, description = "To-do not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Todos"
)]
pub async fn complete_todo(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(todo_id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let mut tx = state.pool.begin().await?;

    let user_row = sqlx::query!(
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

    let guard = crate::routes::ticks::UserTickGuard {
        coin_balance: user_row.coin_balance,
        timezone_updated_at: user_row.timezone_updated_at,
        last_coin_award_date: user_row.last_coin_award_date,
        last_coin_award_at: user_row.last_coin_award_at,
        local_today: user_row.local_today,
    };

    let todo = sqlx::query_as!(
        TodoItem,
        r#"
        SELECT id, user_id, title, target_date, is_completed, completed_at,
               coin_reward, coins_earned, is_loop, loop_source_id,
               COALESCE(duration_minutes, 10)::integer as "duration_minutes!",
               created_at, updated_at
        FROM todos
        WHERE id = $1 AND user_id = $2
        FOR UPDATE
        "#,
        todo_id,
        auth_user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::NotFound("To-do not found".into()))?;

    let mut balance = user_row.coin_balance;
    let mut paid_today_count =
        count_paid_todos_for_date(&mut *tx, auth_user.id, user_row.local_today).await?;

    if todo.is_completed {
        tx.commit().await?;
        return Ok(Json(CompleteTodoResponse {
            todo: TodoResponse::from(todo),
            paid_today_count,
            coin_balance: balance,
        }));
    }

    let mut coins_earned = 0;
    if paid_today_count < TODO_DAILY_PAID_CAP
        && crate::routes::ticks::can_earn_today_coins(&guard, user_row.local_today)
    {
        let tx_inserted = sqlx::query_scalar!(
            r#"
            INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
            VALUES ($1, $2, 'todo_completed', $3, $4, $5)
            ON CONFLICT (ref_type, ref_id) DO NOTHING
            RETURNING id
            "#,
            auth_user.id,
            TODO_COIN_REWARD,
            todo.id,
            user_row.local_today,
            format!("Completed to-do: {}", todo.title)
        )
        .fetch_optional(&mut *tx)
        .await?;

        if tx_inserted.is_some() {
            coins_earned = TODO_COIN_REWARD;
            paid_today_count += 1;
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
                coins_earned,
                user_row.local_today,
                auth_user.id
            )
            .fetch_one(&mut *tx)
            .await?;
        }
    }

    let updated = sqlx::query_as!(
        TodoItem,
        r#"
        UPDATE todos
        SET is_completed = TRUE,
            completed_at = now(),
            coins_earned = $1,
            updated_at = now()
        WHERE id = $2 AND user_id = $3
        RETURNING id, user_id, title, target_date, is_completed, completed_at,
                  coin_reward, coins_earned, is_loop, loop_source_id,
                  COALESCE(duration_minutes, 10)::integer as "duration_minutes!",
                  created_at, updated_at
        "#,
        coins_earned,
        todo.id,
        auth_user.id
    )
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Json(CompleteTodoResponse {
        todo: TodoResponse::from(updated),
        paid_today_count,
        coin_balance: balance,
    }))
}

#[utoipa::path(
    delete,
    path = "/v1/todos/{id}",
    params(("id" = Uuid, Path, description = "To-do ID")),
    responses(
        (status = 204, description = "To-do deleted (ledger cap preserved)"),
        (status = 404, description = "To-do not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Todos"
)]
pub async fn delete_todo(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Path(todo_id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let deleted = sqlx::query_scalar!(
        "DELETE FROM todos WHERE id = $1 AND user_id = $2 RETURNING id",
        todo_id,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?;

    if deleted.is_none() {
        return Err(ApiError::NotFound("To-do not found".into()));
    }

    Ok(StatusCode::NO_CONTENT)
}
