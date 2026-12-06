use axum::{
    Json,
    extract::{Extension, Query},
    response::IntoResponse,
};
use chrono::{Duration, NaiveDate};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Arc;
use utoipa::IntoParams;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    errors::ApiError,
    models::{
        DailyStatPoint, DailyStatsResponse, GoalDailySeries, GoalStatSummary, GoalsStatsResponse,
        HeatmapDay, HeatmapStatsResponse, RadarActionStat, RadarStatsResponse, User, UserRole,
        has_premium,
    },
};

const MAX_STATS_RANGE_DAYS: i64 = 366;
const FREE_HISTORY_DAYS: i64 = 365;
const MIN_RADAR_ACTIONS: usize = 3;

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
pub struct DailyStatsQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub goal_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
pub struct GoalsStatsQuery {
    pub window: Option<i32>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
pub struct RadarStatsQuery {
    pub goal_id: Uuid,
    pub days: Option<i32>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
pub struct HeatmapStatsQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

struct UserStatsContext {
    user: User,
    tz: String,
    local_today: NaiveDate,
    account_start_date: NaiveDate,
}

async fn fetch_user_stats_context(
    pool: &sqlx::PgPool,
    user_id: Uuid,
) -> Result<UserStatsContext, ApiError> {
    let row = sqlx::query!(
        r#"
        SELECT
            id,
            email,
            password_hash,
            full_name,
            avatar_url,
            timezone,
            coin_balance,
            email_verified_at,
            role as "role: UserRole",
            is_premium,
            premium_until,
            created_at,
            updated_at,
            COALESCE(NULLIF(timezone, ''), 'UTC') as "tz!",
            (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!",
            (created_at AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "account_start_date!"
        FROM users
        WHERE id = $1
        "#,
        user_id
    )
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("User not found".into()))?;

    let tz = row.tz;
    let local_today = row.local_today;
    let account_start_date = row.account_start_date;

    let user = User {
        id: row.id,
        email: row.email,
        password_hash: row.password_hash,
        full_name: row.full_name,
        avatar_url: row.avatar_url,
        timezone: row.timezone,
        coin_balance: row.coin_balance,
        email_verified_at: row.email_verified_at,
        role: row.role,
        is_premium: row.is_premium,
        premium_until: row.premium_until,
        created_at: row.created_at,
        updated_at: row.updated_at,
    };

    Ok(UserStatsContext {
        user,
        tz,
        local_today,
        account_start_date,
    })
}

fn validate_date_range(from: NaiveDate, to: NaiveDate) -> Result<(), ApiError> {
    if from > to {
        return Err(ApiError::BadRequest("from must be on or before to".into()));
    }
    let span_days = (to - from).num_days() + 1;
    if span_days > MAX_STATS_RANGE_DAYS {
        return Err(ApiError::BadRequest(format!(
            "Date range cannot exceed {} days",
            MAX_STATS_RANGE_DAYS
        )));
    }
    Ok(())
}

struct HistoryWindow {
    effective_from: NaiveDate,
    history_limited: bool,
    earliest_available: Option<NaiveDate>,
    free_floor: Option<NaiveDate>,
}

fn apply_history_window(
    ctx: &UserStatsContext,
    is_premium: bool,
    requested_from: NaiveDate,
) -> HistoryWindow {
    let free_earliest = ctx.local_today - Duration::days(FREE_HISTORY_DAYS - 1);
    if is_premium {
        HistoryWindow {
            effective_from: requested_from,
            history_limited: false,
            earliest_available: Some(ctx.account_start_date),
            free_floor: None,
        }
    } else {
        HistoryWindow {
            effective_from: requested_from.max(free_earliest),
            history_limited: requested_from < free_earliest,
            earliest_available: Some(free_earliest),
            free_floor: Some(free_earliest),
        }
    }
}

fn compute_score(planned: i32, done: i32) -> Option<f64> {
    if planned <= 0 {
        None
    } else {
        Some((f64::from(done) / f64::from(planned)).clamp(0.0, 1.0))
    }
}

/// Streak rule:
/// - >= 50% of planned minutes done qualifies as a streak day.
/// - Rest day (planned_minutes == 0) does not count and does not break the streak.
/// - Incomplete today (planned > 0 and < 50%) does not break yesterday's active streak.
fn compute_streaks(day_rows: &[(NaiveDate, i32, i32)], today: NaiveDate) -> (i32, i32) {
    let mut longest = 0_i32;
    let mut run = 0_i32;
    for &(_date, planned, done) in day_rows {
        if planned <= 0 {
            continue;
        }
        if i64::from(done) * 2 >= i64::from(planned) {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }

    let mut current = 0_i32;
    for &(date, planned, done) in day_rows.iter().rev() {
        if planned <= 0 {
            continue;
        }
        if i64::from(done) * 2 >= i64::from(planned) {
            current += 1;
        } else if date >= today {
            continue;
        } else {
            break;
        }
    }

    (current, longest)
}

#[utoipa::path(
    get,
    path = "/v1/stats/daily",
    params(DailyStatsQuery),
    responses(
        (status = 200, description = "Daily score and 7-day moving average stats", body = DailyStatsResponse),
        (status = 400, description = "Invalid date range or unknown query parameter"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "All-goals chart requires Premium"),
        (status = 404, description = "Goal not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Stats"
)]
pub async fn get_daily_stats(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<DailyStatsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let ctx = fetch_user_stats_context(&state.pool, auth_user.id).await?;
    let premium = has_premium(&ctx.user);

    if query.goal_id.is_none() && !premium {
        return Err(ApiError::LimitReached {
            code: "PREMIUM_REQUIRED",
            message: "All-goals stats require Premium".into(),
        });
    }

    let to = query.to.unwrap_or(ctx.local_today);
    let requested_from = query.from.unwrap_or_else(|| to - Duration::days(29));
    validate_date_range(requested_from, to)?;

    let window = apply_history_window(&ctx, premium, requested_from);

    if let Some(goal_id) = query.goal_id {
        let goal_exists = sqlx::query_scalar!(
            "SELECT id FROM goals WHERE id = $1 AND user_id = $2",
            goal_id,
            auth_user.id
        )
        .fetch_optional(&state.pool)
        .await?;

        if goal_exists.is_none() {
            return Err(ApiError::NotFound("Goal not found".into()));
        }

        if window.effective_from > to {
            return Ok(Json(DailyStatsResponse {
                from: window.effective_from,
                to: to.max(window.effective_from),
                timezone: ctx.tz,
                goal_id: Some(goal_id),
                history_limited: window.history_limited,
                earliest_available: window.earliest_available,
                days: Vec::new(),
                goals: Vec::new(),
            }));
        }

        let lookback_from = window.effective_from - Duration::days(6);
        let calc_from = match window.free_floor {
            Some(floor) => lookback_from.max(floor),
            None => lookback_from,
        };

        let rows = sqlx::query!(
            r#"
            WITH days AS (
                SELECT gs::date AS stat_date
                FROM generate_series($1::date, $2::date, interval '1 day') AS gs
            ),
            active_actions AS (
                SELECT
                    a.id,
                    COALESCE(a.duration_minutes, 20)::integer AS duration_minutes,
                    (a.created_at AT TIME ZONE $5)::date AS created_date,
                    CASE
                        WHEN a.is_archived OR g.is_archived THEN
                            LEAST(
                                CASE
                                    WHEN a.is_archived THEN COALESCE((a.archived_at AT TIME ZONE $5)::date, '-infinity'::date)
                                    ELSE 'infinity'::date
                                END,
                                CASE
                                    WHEN g.is_archived THEN COALESCE((g.archived_at AT TIME ZONE $5)::date, '-infinity'::date)
                                    ELSE 'infinity'::date
                                END
                            )
                        ELSE NULL
                    END AS inactive_on_date
                FROM daily_actions a
                INNER JOIN goals g ON g.id = a.goal_id
                WHERE a.user_id = $3
                  AND g.user_id = $3
                  AND a.goal_id = $4
            ),
            day_totals AS (
                SELECT
                    d.stat_date,
                    COALESCE(SUM(a.duration_minutes), 0)::integer AS planned_minutes,
                    COALESCE(
                        SUM(CASE WHEN l.status = 'done' THEN a.duration_minutes ELSE 0 END),
                        0
                    )::integer AS done_minutes
                FROM days d
                LEFT JOIN active_actions a
                  ON a.created_date <= d.stat_date
                 AND (a.inactive_on_date IS NULL OR a.inactive_on_date > d.stat_date)
                LEFT JOIN action_logs l
                  ON l.action_id = a.id
                 AND l.user_id = $3
                 AND l.log_date = d.stat_date
                GROUP BY d.stat_date
            ),
            scored AS (
                SELECT
                    stat_date,
                    planned_minutes,
                    done_minutes,
                    CASE
                        WHEN planned_minutes > 0 THEN
                            LEAST(1.0, GREATEST(0.0, done_minutes::double precision / planned_minutes::double precision))
                        ELSE NULL
                    END AS score
                FROM day_totals
            ),
            with_ma AS (
                SELECT
                    stat_date,
                    planned_minutes,
                    done_minutes,
                    score,
                    AVG(score) OVER (
                        ORDER BY stat_date
                        ROWS BETWEEN 6 PRECEDING AND CURRENT ROW
                    ) AS moving_avg_7d
                FROM scored
            )
            SELECT
                stat_date AS "stat_date!",
                planned_minutes AS "planned_minutes!",
                done_minutes AS "done_minutes!",
                score,
                moving_avg_7d
            FROM with_ma
            WHERE stat_date >= $6::date
            ORDER BY stat_date ASC
            "#,
            calc_from,
            to,
            auth_user.id,
            goal_id,
            ctx.tz,
            window.effective_from
        )
        .fetch_all(&state.pool)
        .await?;

        let days = rows
            .into_iter()
            .map(|r| DailyStatPoint {
                date: r.stat_date,
                planned_minutes: r.planned_minutes,
                done_minutes: r.done_minutes,
                score: r.score,
                moving_avg_7d: r.moving_avg_7d,
            })
            .collect();

        return Ok(Json(DailyStatsResponse {
            from: window.effective_from,
            to,
            timezone: ctx.tz,
            goal_id: Some(goal_id),
            history_limited: window.history_limited,
            earliest_available: window.earliest_available,
            days,
            goals: Vec::new(),
        }));
    }

    // Premium/admin All-goals multi-series + aggregate response
    let calc_from = window.effective_from - Duration::days(6);
    let rows = sqlx::query!(
        r#"
        WITH days AS (
            SELECT gs::date AS stat_date
            FROM generate_series($1::date, $2::date, interval '1 day') AS gs
        ),
        user_goals AS (
            SELECT id, title, color_hex, created_at, is_archived, archived_at
            FROM goals
            WHERE user_id = $3
              AND (
                  is_archived = FALSE
                  OR (archived_at IS NOT NULL AND (archived_at AT TIME ZONE $4)::date > $1::date)
              )
        ),
        active_actions AS (
            SELECT
                a.id,
                a.goal_id,
                COALESCE(a.duration_minutes, 20)::integer AS duration_minutes,
                (a.created_at AT TIME ZONE $4)::date AS created_date,
                CASE
                    WHEN a.is_archived THEN COALESCE((a.archived_at AT TIME ZONE $4)::date, '-infinity'::date)
                    ELSE NULL
                END AS inactive_on_date
            FROM daily_actions a
            WHERE a.user_id = $3
        ),
        per_goal_day AS (
            SELECT
                g.id AS goal_id,
                g.title AS goal_title,
                g.color_hex AS goal_color,
                g.created_at AS goal_created_at,
                d.stat_date,
                COALESCE(SUM(a.duration_minutes), 0)::integer AS planned_minutes,
                COALESCE(
                    SUM(CASE WHEN l.status = 'done' THEN a.duration_minutes ELSE 0 END),
                    0
                )::integer AS done_minutes
            FROM user_goals g
            CROSS JOIN days d
            LEFT JOIN active_actions a
              ON a.goal_id = g.id
             AND a.created_date <= d.stat_date
             AND (a.inactive_on_date IS NULL OR a.inactive_on_date > d.stat_date)
             AND (
                 g.is_archived = FALSE
                 OR (g.archived_at IS NOT NULL AND (g.archived_at AT TIME ZONE $4)::date > d.stat_date)
             )
            LEFT JOIN action_logs l
              ON l.action_id = a.id
             AND l.user_id = $3
             AND l.log_date = d.stat_date
            GROUP BY g.id, g.title, g.color_hex, g.created_at, d.stat_date
        ),
        overall_day AS (
            SELECT
                NULL::uuid AS goal_id,
                ''::text AS goal_title,
                ''::text AS goal_color,
                NULL::timestamptz AS goal_created_at,
                d.stat_date,
                COALESCE(SUM(p.planned_minutes), 0)::integer AS planned_minutes,
                COALESCE(SUM(p.done_minutes), 0)::integer AS done_minutes
            FROM days d
            LEFT JOIN per_goal_day p ON p.stat_date = d.stat_date
            GROUP BY d.stat_date
        ),
        combined AS (
            SELECT * FROM overall_day
            UNION ALL
            SELECT * FROM per_goal_day
        ),
        scored AS (
            SELECT
                goal_id,
                goal_title,
                goal_color,
                goal_created_at,
                stat_date,
                planned_minutes,
                done_minutes,
                CASE
                    WHEN planned_minutes > 0 THEN
                        LEAST(1.0, GREATEST(0.0, done_minutes::double precision / planned_minutes::double precision))
                    ELSE NULL
                END AS score
            FROM combined
        ),
        with_ma AS (
            SELECT
                goal_id,
                goal_title,
                goal_color,
                goal_created_at,
                stat_date,
                planned_minutes,
                done_minutes,
                score,
                AVG(score) OVER (
                    PARTITION BY goal_id
                    ORDER BY stat_date
                    ROWS BETWEEN 6 PRECEDING AND CURRENT ROW
                ) AS moving_avg_7d
            FROM scored
        )
        SELECT
            goal_id,
            goal_title AS "goal_title!",
            goal_color AS "goal_color!",
            stat_date AS "stat_date!",
            planned_minutes AS "planned_minutes!",
            done_minutes AS "done_minutes!",
            score,
            moving_avg_7d
        FROM with_ma
        WHERE stat_date >= $5::date
        ORDER BY (goal_id IS NOT NULL) ASC, goal_created_at ASC, goal_id ASC, stat_date ASC
        "#,
        calc_from,
        to,
        auth_user.id,
        ctx.tz,
        window.effective_from
    )
    .fetch_all(&state.pool)
    .await?;

    let mut days = Vec::new();
    let mut goals: Vec<GoalDailySeries> = Vec::new();
    let mut goal_indices: BTreeMap<Uuid, usize> = BTreeMap::new();

    for row in rows {
        let point = DailyStatPoint {
            date: row.stat_date,
            planned_minutes: row.planned_minutes,
            done_minutes: row.done_minutes,
            score: row.score,
            moving_avg_7d: row.moving_avg_7d,
        };
        match row.goal_id {
            None => days.push(point),
            Some(gid) => {
                if let Some(&idx) = goal_indices.get(&gid) {
                    goals[idx].days.push(point);
                } else {
                    let idx = goals.len();
                    goal_indices.insert(gid, idx);
                    goals.push(GoalDailySeries {
                        goal_id: gid,
                        goal_title: row.goal_title,
                        goal_color: row.goal_color,
                        days: vec![point],
                    });
                }
            }
        }
    }

    Ok(Json(DailyStatsResponse {
        from: window.effective_from,
        to,
        timezone: ctx.tz,
        goal_id: None,
        history_limited: window.history_limited,
        earliest_available: window.earliest_available,
        days,
        goals,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/stats/goals",
    params(GoalsStatsQuery),
    responses(
        (status = 200, description = "Per-goal summary percentages and streak", body = GoalsStatsResponse),
        (status = 400, description = "Invalid window parameter"),
        (status = 401, description = "Unauthorized")
    ),
    security(("bearer_auth" = [])),
    tag = "Stats"
)]
pub async fn get_goals_stats(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<GoalsStatsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let requested_window = query.window.unwrap_or(30);
    if !(1..=MAX_STATS_RANGE_DAYS as i32).contains(&requested_window) {
        return Err(ApiError::BadRequest(format!(
            "window must be between 1 and {}",
            MAX_STATS_RANGE_DAYS
        )));
    }

    let ctx = fetch_user_stats_context(&state.pool, auth_user.id).await?;
    let premium = has_premium(&ctx.user);

    let free_earliest = ctx.local_today - Duration::days(FREE_HISTORY_DAYS - 1);
    let history_limited = !premium && i64::from(requested_window) > FREE_HISTORY_DAYS;
    let effective_window = if premium {
        requested_window
    } else {
        requested_window.min(FREE_HISTORY_DAYS as i32)
    };
    let earliest_available = Some(if premium {
        ctx.account_start_date
    } else {
        free_earliest
    });

    let window_start = ctx.local_today - Duration::days(i64::from(effective_window) - 1);
    let series_start = if premium {
        ctx.account_start_date.min(window_start)
    } else {
        free_earliest.min(window_start).max(free_earliest)
    };

    let rows = sqlx::query!(
        r#"
        WITH days AS (
            SELECT gs::date AS stat_date
            FROM generate_series($1::date, $2::date, interval '1 day') AS gs
        ),
        all_user_goals AS (
            SELECT id, title, color_hex, created_at, is_archived, archived_at
            FROM goals
            WHERE user_id = $3
        ),
        active_actions AS (
            SELECT
                a.id,
                a.goal_id,
                COALESCE(a.duration_minutes, 20)::integer AS duration_minutes,
                (a.created_at AT TIME ZONE $4)::date AS created_date,
                CASE
                    WHEN a.is_archived THEN COALESCE((a.archived_at AT TIME ZONE $4)::date, '-infinity'::date)
                    ELSE NULL
                END AS inactive_on_date
            FROM daily_actions a
            WHERE a.user_id = $3
        ),
        per_goal_day AS (
            SELECT
                g.id AS goal_id,
                g.title AS goal_title,
                g.color_hex AS goal_color,
                g.is_archived AS goal_is_archived,
                g.created_at AS goal_created_at,
                d.stat_date,
                COALESCE(SUM(a.duration_minutes), 0)::integer AS planned_minutes,
                COALESCE(
                    SUM(CASE WHEN l.status = 'done' THEN a.duration_minutes ELSE 0 END),
                    0
                )::integer AS done_minutes
            FROM all_user_goals g
            CROSS JOIN days d
            LEFT JOIN active_actions a
              ON a.goal_id = g.id
             AND a.created_date <= d.stat_date
             AND (a.inactive_on_date IS NULL OR a.inactive_on_date > d.stat_date)
             AND (
                 g.is_archived = FALSE
                 OR (g.archived_at IS NOT NULL AND (g.archived_at AT TIME ZONE $4)::date > d.stat_date)
             )
            LEFT JOIN action_logs l
              ON l.action_id = a.id
             AND l.user_id = $3
             AND l.log_date = d.stat_date
            GROUP BY g.id, g.title, g.color_hex, g.is_archived, g.created_at, d.stat_date
        ),
        overall_day AS (
            SELECT
                NULL::uuid AS goal_id,
                ''::text AS goal_title,
                ''::text AS goal_color,
                NULL::timestamptz AS goal_created_at,
                d.stat_date,
                COALESCE(SUM(p.planned_minutes), 0)::integer AS planned_minutes,
                COALESCE(SUM(p.done_minutes), 0)::integer AS done_minutes
            FROM days d
            LEFT JOIN per_goal_day p ON p.stat_date = d.stat_date
            GROUP BY d.stat_date
        ),
        active_goal_day AS (
            SELECT
                goal_id,
                goal_title,
                goal_color,
                goal_created_at,
                stat_date,
                planned_minutes,
                done_minutes
            FROM per_goal_day
            WHERE goal_is_archived = FALSE
        ),
        combined AS (
            SELECT * FROM overall_day
            UNION ALL
            SELECT * FROM active_goal_day
        )
        SELECT
            goal_id,
            goal_title AS "goal_title!",
            goal_color AS "goal_color!",
            stat_date AS "stat_date!",
            planned_minutes AS "planned_minutes!",
            done_minutes AS "done_minutes!"
        FROM combined
        ORDER BY (goal_id IS NOT NULL) ASC, goal_created_at ASC, goal_id ASC, stat_date ASC
        "#,
        series_start,
        ctx.local_today,
        auth_user.id,
        ctx.tz
    )
    .fetch_all(&state.pool)
    .await?;

    let mut overall_days: Vec<(NaiveDate, i32, i32)> = Vec::new();
    struct GoalAccum {
        goal_id: Uuid,
        title: String,
        color: String,
        days: Vec<(NaiveDate, i32, i32)>,
    }
    let mut goal_accums: Vec<GoalAccum> = Vec::new();
    let mut goal_idx: BTreeMap<Uuid, usize> = BTreeMap::new();

    for row in rows {
        let entry = (row.stat_date, row.planned_minutes, row.done_minutes);
        match row.goal_id {
            None => overall_days.push(entry),
            Some(gid) => {
                if let Some(&idx) = goal_idx.get(&gid) {
                    goal_accums[idx].days.push(entry);
                } else {
                    let idx = goal_accums.len();
                    goal_idx.insert(gid, idx);
                    goal_accums.push(GoalAccum {
                        goal_id: gid,
                        title: row.goal_title,
                        color: row.goal_color,
                        days: vec![entry],
                    });
                }
            }
        }
    }

    let (today_planned_minutes, today_done_minutes) = overall_days
        .iter()
        .find(|(d, _, _)| *d == ctx.local_today)
        .map(|(_, p, done)| (*p, *done))
        .unwrap_or((0, 0));
    let today_score = compute_score(today_planned_minutes, today_done_minutes);
    let (current_streak, longest_streak) = compute_streaks(&overall_days, ctx.local_today);

    let goals = goal_accums
        .into_iter()
        .map(|g| {
            let mut sum_scores = 0.0_f64;
            let mut active_days = 0_i32;
            let mut planned_sum = 0_i32;
            let mut done_sum = 0_i32;

            for &(date, planned, done) in &g.days {
                if date >= window_start {
                    planned_sum += planned;
                    done_sum += done;
                    if let Some(score) = compute_score(planned, done) {
                        sum_scores += score;
                        active_days += 1;
                    }
                }
            }

            let avg_score = if active_days > 0 {
                Some(sum_scores / f64::from(active_days))
            } else {
                None
            };
            let (streak, _) = compute_streaks(&g.days, ctx.local_today);

            GoalStatSummary {
                goal_id: g.goal_id,
                title: g.title,
                color: g.color,
                avg_score,
                planned_minutes: planned_sum,
                done_minutes: done_sum,
                active_days,
                streak,
            }
        })
        .collect();

    Ok(Json(GoalsStatsResponse {
        window_days: effective_window,
        history_limited,
        earliest_available,
        today_date: ctx.local_today,
        today_planned_minutes,
        today_done_minutes,
        today_score,
        current_streak,
        longest_streak,
        goals,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/stats/radar",
    params(RadarStatsQuery),
    responses(
        (status = 200, description = "Per-action completion rates for goal radar chart", body = RadarStatsResponse),
        (status = 400, description = "Invalid parameters"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Action radar requires Premium"),
        (status = 404, description = "Goal not found")
    ),
    security(("bearer_auth" = [])),
    tag = "Stats"
)]
pub async fn get_radar_stats(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<RadarStatsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let ctx = fetch_user_stats_context(&state.pool, auth_user.id).await?;
    if !has_premium(&ctx.user) {
        return Err(ApiError::LimitReached {
            code: "PREMIUM_REQUIRED",
            message: "Action radar requires Premium".into(),
        });
    }

    let days = query.days.unwrap_or(30);
    if !(1..=MAX_STATS_RANGE_DAYS as i32).contains(&days) {
        return Err(ApiError::BadRequest(format!(
            "days must be between 1 and {}",
            MAX_STATS_RANGE_DAYS
        )));
    }

    let goal = sqlx::query!(
        "SELECT id, title, color_hex FROM goals WHERE id = $1 AND user_id = $2",
        query.goal_id,
        auth_user.id
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("Goal not found".into()))?;

    let from = ctx.local_today - Duration::days(i64::from(days) - 1);

    let rows = sqlx::query!(
        r#"
        WITH days AS (
            SELECT gs::date AS stat_date
            FROM generate_series($1::date, $2::date, interval '1 day') AS gs
        )
        SELECT
            a.id AS "action_id!",
            a.title AS "title!",
            COUNT(*) FILTER (
                WHERE (a.created_at AT TIME ZONE $5)::date <= d.stat_date
            )::integer AS "days_active!",
            COUNT(*) FILTER (
                WHERE (a.created_at AT TIME ZONE $5)::date <= d.stat_date
                  AND l.status = 'done'
            )::integer AS "days_done!"
        FROM daily_actions a
        CROSS JOIN days d
        LEFT JOIN action_logs l
          ON l.action_id = a.id
         AND l.user_id = $3
         AND l.log_date = d.stat_date
        WHERE a.user_id = $3
          AND a.goal_id = $4
          AND a.is_archived = FALSE
        GROUP BY a.id, a.title, a.created_at
        ORDER BY a.created_at ASC, a.id ASC
        "#,
        from,
        ctx.local_today,
        auth_user.id,
        query.goal_id,
        ctx.tz
    )
    .fetch_all(&state.pool)
    .await?;

    let actions: Vec<RadarActionStat> = rows
        .into_iter()
        .map(|r| {
            let rate = if r.days_active > 0 {
                (f64::from(r.days_done) / f64::from(r.days_active)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            RadarActionStat {
                action_id: r.action_id,
                title: r.title,
                days_active: r.days_active,
                days_done: r.days_done,
                rate,
            }
        })
        .collect();

    let sufficient_actions = actions.len() >= MIN_RADAR_ACTIONS;
    let weakest_action = if sufficient_actions {
        actions
            .iter()
            .min_by(|a, b| {
                a.rate
                    .total_cmp(&b.rate)
                    .then_with(|| b.days_active.cmp(&a.days_active))
                    .then_with(|| a.title.cmp(&b.title))
            })
            .cloned()
    } else {
        None
    };

    Ok(Json(RadarStatsResponse {
        goal_id: goal.id,
        goal_title: goal.title,
        goal_color: goal.color_hex,
        days,
        minimum_actions: MIN_RADAR_ACTIONS as i32,
        sufficient_actions,
        weakest_action,
        actions,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/stats/heatmap",
    params(HeatmapStatsQuery),
    responses(
        (status = 200, description = "Daily heat map intensity levels (0..4) across all goals", body = HeatmapStatsResponse),
        (status = 400, description = "Invalid date range or unknown query parameter"),
        (status = 401, description = "Unauthorized")
    ),
    security(("bearer_auth" = [])),
    tag = "Stats"
)]
pub async fn get_heatmap_stats(
    Extension(state): Extension<Arc<AppState>>,
    auth_user: AuthUser,
    Query(query): Query<HeatmapStatsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let ctx = fetch_user_stats_context(&state.pool, auth_user.id).await?;
    let premium = has_premium(&ctx.user);

    let to = query.to.unwrap_or(ctx.local_today);
    let requested_from = query
        .from
        .unwrap_or_else(|| ctx.local_today - Duration::days(FREE_HISTORY_DAYS - 1));
    validate_date_range(requested_from, to)?;

    let window = apply_history_window(&ctx, premium, requested_from);
    if window.effective_from > to {
        return Ok(Json(HeatmapStatsResponse {
            from: window.effective_from,
            to: to.max(window.effective_from),
            timezone: ctx.tz,
            history_limited: window.history_limited,
            earliest_available: window.earliest_available,
            days: Vec::new(),
        }));
    }

    let rows = sqlx::query!(
        r#"
        WITH days AS (
            SELECT gs::date AS stat_date
            FROM generate_series($1::date, $2::date, interval '1 day') AS gs
        ),
        active_actions AS (
            SELECT
                a.id,
                COALESCE(a.duration_minutes, 20)::integer AS duration_minutes,
                (a.created_at AT TIME ZONE $4)::date AS created_date,
                CASE
                    WHEN a.is_archived OR g.is_archived THEN
                        LEAST(
                            CASE
                                WHEN a.is_archived THEN COALESCE((a.archived_at AT TIME ZONE $4)::date, '-infinity'::date)
                                ELSE 'infinity'::date
                            END,
                            CASE
                                WHEN g.is_archived THEN COALESCE((g.archived_at AT TIME ZONE $4)::date, '-infinity'::date)
                                ELSE 'infinity'::date
                            END
                        )
                    ELSE NULL
                END AS inactive_on_date
            FROM daily_actions a
            INNER JOIN goals g ON g.id = a.goal_id
            WHERE a.user_id = $3
              AND g.user_id = $3
        ),
        day_totals AS (
            SELECT
                d.stat_date,
                COALESCE(SUM(a.duration_minutes), 0)::integer AS planned_minutes,
                COALESCE(
                    SUM(CASE WHEN l.status = 'done' THEN a.duration_minutes ELSE 0 END),
                    0
                )::integer AS done_minutes
            FROM days d
            LEFT JOIN active_actions a
              ON a.created_date <= d.stat_date
             AND (a.inactive_on_date IS NULL OR a.inactive_on_date > d.stat_date)
            LEFT JOIN action_logs l
              ON l.action_id = a.id
             AND l.user_id = $3
             AND l.log_date = d.stat_date
            GROUP BY d.stat_date
        )
        SELECT
            stat_date AS "stat_date!",
            planned_minutes AS "planned_minutes!",
            done_minutes AS "done_minutes!",
            CASE
                WHEN planned_minutes > 0 THEN
                    LEAST(1.0, GREATEST(0.0, done_minutes::double precision / planned_minutes::double precision))
                ELSE NULL
            END AS score,
            CASE
                WHEN planned_minutes <= 0 OR done_minutes <= 0 THEN 0
                WHEN done_minutes * 4 <= planned_minutes THEN 1
                WHEN done_minutes * 2 <= planned_minutes THEN 2
                WHEN done_minutes * 4 <= planned_minutes * 3 THEN 3
                ELSE 4
            END::integer AS "level!"
        FROM day_totals
        ORDER BY stat_date ASC
        "#,
        window.effective_from,
        to,
        auth_user.id,
        ctx.tz
    )
    .fetch_all(&state.pool)
    .await?;

    let days = rows
        .into_iter()
        .map(|r| HeatmapDay {
            date: r.stat_date,
            planned_minutes: r.planned_minutes,
            done_minutes: r.done_minutes,
            score: r.score,
            level: r.level,
        })
        .collect();

    Ok(Json(HeatmapStatsResponse {
        from: window.effective_from,
        to,
        timezone: ctx.tz,
        history_limited: window.history_limited,
        earliest_available: window.earliest_available,
        days,
    }))
}
