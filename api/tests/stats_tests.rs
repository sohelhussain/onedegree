use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header::AUTHORIZATION},
};
use chrono::{Duration, NaiveDate};
use http_body_util::BodyExt;
use serde_json::Value;
use std::sync::Arc;
use std::time::Instant;
use tower::ServiceExt;
use uuid::Uuid;

use api::{
    AppState, GoogleVerifier,
    auth::jwt,
    config::{Config, extract_url_host, is_loopback_host},
    create_router,
    mailer::ConsoleMailer,
    models::{User, UserRole},
    rate_limiter::RateLimiter,
};

async fn setup_test_app() -> (Router, Arc<AppState>) {
    dotenvy::dotenv().ok();

    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let db_host = extract_url_host(&db_url).expect("Valid DATABASE_URL host");
    assert!(
        is_loopback_host(&db_host),
        "Tests refuse non-local DATABASE_URL host '{}'",
        db_host
    );

    let config = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("test".to_string()),
        "DATABASE_URL" => Some(db_url.clone()),
        "CORS_ORIGIN" => Some("http://localhost:3000".to_string()),
        "MAILER" => Some("console".to_string()),
        "ADMIN_EMAILS" => Some("admin@example.test".to_string()),
        _ => std::env::var(k).ok(),
    })
    .expect("Valid test configuration");

    let pool = sqlx::postgres::PgPoolOptions::new()
        .min_connections(0)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("Failed to connect to local test database");

    let mut migrator = sqlx::migrate!("./migrations");
    migrator.set_ignore_missing(true);
    migrator
        .run(&pool)
        .await
        .expect("Failed to run migrations in test");

    let google_verifier = GoogleVerifier::with_jwks_url(
        config.google_client_id.clone(),
        config.google_jwks_url.clone(),
    );
    let state = Arc::new(AppState {
        pool,
        config,
        google_verifier,
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });

    let app = create_router(state.clone());
    (app, state)
}

async fn create_test_user(
    state: &AppState,
    role: UserRole,
    is_premium: bool,
    timezone: &str,
    days_ago_created: i64,
) -> (User, String, NaiveDate) {
    let email = format!("stats_test_{}@example.com", Uuid::new_v4());
    let user = sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, full_name, timezone, role, is_premium, email_verified_at, created_at)
        VALUES ($1, 'Stats Tester', $2, $3, $4, now(), now() - make_interval(days => $5::int))
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        email,
        timezone,
        role as UserRole,
        is_premium,
        days_ago_created as i32
    )
    .fetch_one(&state.pool)
    .await
    .expect("Failed to create test user");

    let local_today: NaiveDate = sqlx::query_scalar!(
        "SELECT (now() AT TIME ZONE COALESCE(NULLIF($1::text, ''), 'UTC'))::date",
        timezone
    )
    .fetch_one(&state.pool)
    .await
    .expect("Failed to query local_today")
    .expect("local_today present");

    let token = jwt::create_access_token(user.id, state.config.jwt_secret.as_bytes(), 900)
        .expect("Failed to create access token");
    (user, token, local_today)
}

async fn insert_goal(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    title: &str,
    color_hex: &str,
    created_days_ago: i32,
    archived_days_ago: Option<i32>,
) -> Uuid {
    sqlx::query_scalar!(
        r#"
        INSERT INTO goals (user_id, title, color_hex, start_date, created_at, is_archived, archived_at)
        VALUES (
            $1,
            $2,
            $3,
            (now() - make_interval(days => $4::int))::date,
            now() - make_interval(days => $4::int),
            $5::int IS NOT NULL,
            CASE WHEN $5::int IS NOT NULL THEN now() - make_interval(days => $5::int) ELSE NULL END
        )
        RETURNING id
        "#,
        user_id,
        title,
        color_hex,
        created_days_ago,
        archived_days_ago
    )
    .fetch_one(pool)
    .await
    .expect("Failed to insert goal")
}

async fn insert_action(
    pool: &sqlx::PgPool,
    goal_id: Uuid,
    user_id: Uuid,
    title: &str,
    duration_minutes: i16,
    created_days_ago: i32,
    archived_days_ago: Option<i32>,
) -> Uuid {
    sqlx::query_scalar!(
        r#"
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at, is_archived, archived_at)
        VALUES (
            $1,
            $2,
            $3,
            $4,
            10,
            now() - make_interval(days => $5::int),
            $6::int IS NOT NULL,
            CASE WHEN $6::int IS NOT NULL THEN now() - make_interval(days => $6::int) ELSE NULL END
        )
        RETURNING id
        "#,
        goal_id,
        user_id,
        title,
        duration_minutes,
        created_days_ago,
        archived_days_ago
    )
    .fetch_one(pool)
    .await
    .expect("Failed to insert action")
}

async fn insert_tick(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    action_id: Uuid,
    log_date: NaiveDate,
    status: &str,
) {
    sqlx::query!(
        r#"
        INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
        VALUES ($1, $2, $3, $4, 10)
        ON CONFLICT (action_id, log_date) DO UPDATE SET status = EXCLUDED.status
        "#,
        user_id,
        action_id,
        log_date,
        status
    )
    .execute(pool)
    .await
    .expect("Failed to insert tick");
}

async fn cleanup_users(pool: &sqlx::PgPool, ids: &[Uuid]) {
    sqlx::query!("DELETE FROM users WHERE id = ANY($1)", ids)
        .execute(pool)
        .await
        .expect("Failed to clean up test users");
}

async fn get_json(app: &Router, uri: &str, token: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

#[tokio::test]
async fn test_stats_user_isolation_and_404_on_foreign_goal() {
    let (app, state) = setup_test_app().await;
    let (user_a, _, today_a) = create_test_user(&state, UserRole::User, true, "UTC", 30).await;
    let (user_b, token_b, _) = create_test_user(&state, UserRole::User, true, "UTC", 30).await;

    let goal_a = insert_goal(&state.pool, user_a.id, "Secret Goal", "#10b981", 10, None).await;
    let action_a = insert_action(
        &state.pool,
        goal_a,
        user_a.id,
        "Secret Action",
        30,
        10,
        None,
    )
    .await;
    insert_tick(&state.pool, user_a.id, action_a, today_a, "done").await;

    let (status, _) = get_json(&app, &format!("/v1/stats/daily?goal_id={goal_a}"), &token_b).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = get_json(&app, &format!("/v1/stats/radar?goal_id={goal_a}"), &token_b).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, goals_body) = get_json(&app, "/v1/stats/goals", &token_b).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(goals_body["goals"].as_array().unwrap().len(), 0);
    assert_eq!(goals_body["today_done_minutes"], 0);

    let (status, heatmap_body) = get_json(&app, "/v1/stats/heatmap", &token_b).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        heatmap_body["days"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["done_minutes"] == 0)
    );

    cleanup_users(&state.pool, &[user_a.id, user_b.id]).await;
}

#[tokio::test]
async fn test_stats_free_limits_clamping_and_403_bodies() {
    let (app, state) = setup_test_app().await;
    let (free_user, free_token, today) =
        create_test_user(&state, UserRole::User, false, "UTC", 420).await;
    let (premium_user, premium_token, _) =
        create_test_user(&state, UserRole::User, true, "UTC", 420).await;
    let (admin_user, admin_token, _) =
        create_test_user(&state, UserRole::Admin, false, "UTC", 420).await;

    for (uid, d_days) in [
        (free_user.id, 420),
        (premium_user.id, 420),
        (admin_user.id, 420),
    ] {
        let g = insert_goal(&state.pool, uid, "Long Goal", "#10b981", d_days, None).await;
        let a = insert_action(&state.pool, g, uid, "Action 1", 30, d_days, None).await;
        insert_tick(&state.pool, uid, a, today - Duration::days(390), "done").await;
        insert_tick(&state.pool, uid, a, today - Duration::days(10), "done").await;
    }

    let free_goal_id: Uuid =
        sqlx::query_scalar!("SELECT id FROM goals WHERE user_id = $1", free_user.id)
            .fetch_one(&state.pool)
            .await
            .unwrap();

    // 1. All-goals /v1/stats/daily returns 403 PREMIUM_REQUIRED with zero stats data in body
    let (status, all_goals_err) = get_json(&app, "/v1/stats/daily", &free_token).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(all_goals_err["error"]["code"], "PREMIUM_REQUIRED");
    let obj = all_goals_err.as_object().unwrap();
    assert_eq!(obj.len(), 1);
    assert!(obj.contains_key("error"));
    let body_text = all_goals_err.to_string();
    assert!(!body_text.contains("planned_minutes"));
    assert!(!body_text.contains("done_minutes"));
    assert!(!body_text.contains("\"days\""));
    assert!(!body_text.contains("\"goals\""));

    // 2. Radar returns 403 PREMIUM_REQUIRED with zero stats data in body
    let (status, radar_err) = get_json(
        &app,
        &format!("/v1/stats/radar?goal_id={free_goal_id}"),
        &free_token,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(radar_err["error"]["code"], "PREMIUM_REQUIRED");
    let radar_obj = radar_err.as_object().unwrap();
    assert_eq!(radar_obj.len(), 1);
    assert!(radar_obj.contains_key("error"));
    let radar_text = radar_err.to_string();
    assert!(!radar_text.contains("actions"));
    assert!(!radar_text.contains("weakest_action"));
    assert!(!radar_text.contains("days_done"));

    // 3. Free request reaching before 365-day window is clamped with history_limited=true and earliest_available
    let earliest_expected = (today - Duration::days(364)).to_string();
    let req_from = (today - Duration::days(380)).to_string();
    let req_to = (today - Duration::days(20)).to_string();
    let (status, clamped_daily) = get_json(
        &app,
        &format!("/v1/stats/daily?goal_id={free_goal_id}&from={req_from}&to={req_to}"),
        &free_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(clamped_daily["history_limited"], true);
    assert_eq!(clamped_daily["earliest_available"], earliest_expected);
    assert_eq!(clamped_daily["from"], earliest_expected);
    assert!(
        clamped_daily["days"].as_array().unwrap().first().unwrap()["date"] == earliest_expected
    );

    let (status, clamped_heatmap) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={req_from}&to={req_to}"),
        &free_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(clamped_heatmap["history_limited"], true);
    assert_eq!(clamped_heatmap["earliest_available"], earliest_expected);
    assert_eq!(clamped_heatmap["from"], earliest_expected);

    // Entirely before window -> empty days, history_limited=true
    let old_from = (today - Duration::days(410)).to_string();
    let old_to = (today - Duration::days(380)).to_string();
    let (status, empty_heatmap) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={old_from}&to={old_to}"),
        &free_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty_heatmap["history_limited"], true);
    assert_eq!(empty_heatmap["earliest_available"], earliest_expected);
    assert_eq!(empty_heatmap["days"].as_array().unwrap().len(), 0);

    // 4. Premium & Admin access All-goals, old history without clamping, and Radar
    let (status, prem_daily) = get_json(&app, "/v1/stats/daily", &premium_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(prem_daily["history_limited"], false);
    assert_eq!(prem_daily["goals"].as_array().unwrap().len(), 1);

    let (status, prem_old_heatmap) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={old_from}&to={old_to}"),
        &premium_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(prem_old_heatmap["history_limited"], false);
    let old_days = prem_old_heatmap["days"].as_array().unwrap();
    assert_eq!(old_days.len(), 31);
    assert!(old_days.iter().any(|d| d["level"] == 4));

    let (status, admin_daily) = get_json(&app, "/v1/stats/daily", &admin_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_daily["history_limited"], false);

    let (status, admin_old_heatmap) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={old_from}&to={old_to}"),
        &admin_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_old_heatmap["history_limited"], false);
    assert_eq!(admin_old_heatmap["from"], old_from);
    assert_eq!(admin_old_heatmap["to"], old_to);
    let admin_old_days = admin_old_heatmap["days"].as_array().unwrap();
    assert_eq!(admin_old_days.len(), 31);
    assert!(admin_old_days.iter().any(|d| d["level"] == 4));

    let admin_goal_id: Uuid =
        sqlx::query_scalar!("SELECT id FROM goals WHERE user_id = $1", admin_user.id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    let (status, admin_radar) = get_json(
        &app,
        &format!("/v1/stats/radar?goal_id={admin_goal_id}"),
        &admin_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_radar["sufficient_actions"], false);

    cleanup_users(&state.pool, &[free_user.id, premium_user.id, admin_user.id]).await;
}

#[tokio::test]
async fn test_stats_validation_and_deny_unknown_fields() {
    let (app, state) = setup_test_app().await;
    let (user, token, today) = create_test_user(&state, UserRole::User, true, "UTC", 400).await;
    let goal_id = insert_goal(&state.pool, user.id, "Test Goal", "#10b981", 10, None).await;

    // > 366 days rejected (367 inclusive days = to - 366)
    let from_367 = (today - Duration::days(366)).to_string();
    let to_str = today.to_string();
    let (status, _) = get_json(
        &app,
        &format!("/v1/stats/daily?from={from_367}&to={to_str}"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={from_367}&to={to_str}"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Exactly 366 days allowed (to - 365 ..= to)
    let from_366 = (today - Duration::days(365)).to_string();
    let (status, ok_366) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={from_366}&to={to_str}"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ok_366["days"].as_array().unwrap().len(), 366);

    // Unknown fields rejected on all 4 endpoints
    for uri in [
        "/v1/stats/daily?unknown_field=1".to_string(),
        "/v1/stats/goals?unknown_field=1".to_string(),
        format!("/v1/stats/radar?goal_id={goal_id}&unknown_field=1"),
        "/v1/stats/heatmap?unknown_field=1".to_string(),
    ] {
        let (status, _) = get_json(&app, &uri, &token).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "expected 400 for {uri}");
    }

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_stats_math_tz_archived_created_edited_rest_streak_and_radar() {
    let (app, state) = setup_test_app().await;
    let tz = "America/Los_Angeles";
    let (user, token, local_today) = create_test_user(&state, UserRole::User, true, tz, 30).await;

    let goal_id = insert_goal(&state.pool, user.id, "Consistency", "#3b82f6", 20, None).await;

    // Action A (40m): created 6 days ago, active every day including today
    let action_a = insert_action(&state.pool, goal_id, user.id, "Core Habit", 40, 6, None).await;
    // Action B (20m): created 6 days ago, archived 1 day ago (active on -6..-2, NOT on -1 or today)
    let action_b = insert_action(&state.pool, goal_id, user.id, "Old Habit", 20, 6, Some(1)).await;
    // Action C (20m): created 2 days ago (active only from -2..=today)
    let _action_c = insert_action(&state.pool, goal_id, user.id, "New Habit", 20, 2, None).await;

    // Set up streak with rest day:
    // - We need a day with 0 planned minutes to verify rest-day behavior!
    // Create a second user with exact gap in active actions (archived on -3) or test rest-day cleanly below.
    // First verify score & heatmap & archived cutoff on user:
    // On today - 4: active = A(40) + B(20) = 60 planned. Tick B(20) done -> 20/60 = 0.333 (level 2: 25% < 33% <= 50%)
    insert_tick(
        &state.pool,
        user.id,
        action_b,
        local_today - Duration::days(4),
        "done",
    )
    .await;
    // On today - 5: active = A(40) + B(20) = 60 planned. Tick nothing -> 0/60 = 0.0 (level 0)
    // On today - 2: active = A(40) + B(20) + C(20) = 80 planned. Tick A(40) + B(20) done -> 60/80 = 0.75 (level 3)
    insert_tick(
        &state.pool,
        user.id,
        action_a,
        local_today - Duration::days(2),
        "done",
    )
    .await;
    insert_tick(
        &state.pool,
        user.id,
        action_b,
        local_today - Duration::days(2),
        "done",
    )
    .await;
    // On today - 1: B was archived on (today - 1), so active = A(40) + C(20) = 60 planned. Tick A(40) -> 40/60 = 0.666 (level 3)
    insert_tick(
        &state.pool,
        user.id,
        action_a,
        local_today - Duration::days(1),
        "done",
    )
    .await;
    // On today: active = A(40) + C(20) = 60 planned. Tick A(40) -> 40/60 = 0.666 (level 3)
    insert_tick(&state.pool, user.id, action_a, local_today, "done").await;

    let from_6 = (local_today - Duration::days(6)).to_string();
    let to_0 = local_today.to_string();
    let (status, heatmap) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={from_6}&to={to_0}"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let h_days = heatmap["days"].as_array().unwrap();
    assert_eq!(h_days.len(), 7);
    assert_eq!(h_days[1]["level"], 0); // today - 5: 0/60
    assert_eq!(h_days[2]["planned_minutes"], 60); // today - 4
    assert_eq!(h_days[2]["done_minutes"], 20);
    assert_eq!(h_days[2]["level"], 2);
    assert_eq!(h_days[4]["planned_minutes"], 80); // today - 2: A+B+C active
    assert_eq!(h_days[4]["level"], 3); // 60/80 = 0.75 -> level 3
    assert_eq!(h_days[5]["planned_minutes"], 60); // today - 1: B excluded (archived at today-1)
    assert_eq!(h_days[6]["planned_minutes"], 60); // today: 40+20

    // Radar with 2 active actions (< 3) -> sufficient_actions = false, weakest_action = null
    let (status, radar_two) = get_json(
        &app,
        &format!("/v1/stats/radar?goal_id={goal_id}&days=7"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(radar_two["sufficient_actions"], false);
    assert!(radar_two["weakest_action"].is_null());
    assert_eq!(radar_two["actions"].as_array().unwrap().len(), 2);

    // Add 3rd active action -> sufficient_actions = true and weakest_action identified
    let _action_d =
        insert_action(&state.pool, goal_id, user.id, "Weakest Action", 15, 6, None).await;
    let (status, radar_three) = get_json(
        &app,
        &format!("/v1/stats/radar?goal_id={goal_id}&days=7"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(radar_three["sufficient_actions"], true);
    assert_eq!(radar_three["weakest_action"]["title"], "Weakest Action");

    // Known limitation check: editing action_a duration to 100m updates historical planned/done minutes
    sqlx::query!(
        "UPDATE daily_actions SET duration_minutes = 100 WHERE id = $1",
        action_a
    )
    .execute(&state.pool)
    .await
    .unwrap();
    let (status, daily_after_edit) = get_json(
        &app,
        &format!("/v1/stats/daily?goal_id={goal_id}&from={to_0}&to={to_0}"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(daily_after_edit["days"][0]["planned_minutes"], 135); // 100 + 20 + 15

    // Separate user specifically testing rest-day streak (day with planned_minutes == 0 does not break streak)
    let (rest_user, rest_token, rest_today) =
        create_test_user(&state, UserRole::User, false, "UTC", 10).await;
    let rest_goal = insert_goal(
        &state.pool,
        rest_user.id,
        "Rest Streak",
        "#10b981",
        10,
        None,
    )
    .await;
    // Day -4..-3 had action_old (archived on Day -2)
    let act_old = insert_action(
        &state.pool,
        rest_goal,
        rest_user.id,
        "Before Rest",
        40,
        4,
        Some(2),
    )
    .await;
    // Day -1..0 has action_new (created on Day -1); therefore Day -2 has planned_minutes == 0 (rest day)!
    let act_new = insert_action(
        &state.pool,
        rest_goal,
        rest_user.id,
        "After Rest",
        40,
        1,
        None,
    )
    .await;

    insert_tick(
        &state.pool,
        rest_user.id,
        act_old,
        rest_today - Duration::days(3),
        "done",
    )
    .await; // +1 (100%)
    // Day -2 is rest day (0 planned) -> does not count and does not break
    insert_tick(
        &state.pool,
        rest_user.id,
        act_new,
        rest_today - Duration::days(1),
        "done",
    )
    .await; // +1 (100%)
    // Day 0 (today) has 0/40 so far -> does not break yesterday's active streak!
    let (status, goals_stats) = get_json(&app, "/v1/stats/goals?window=30", &rest_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(goals_stats["today_date"], rest_today.to_string());
    assert_eq!(goals_stats["current_streak"], 2);

    // Completing today advances streak to 3
    insert_tick(&state.pool, rest_user.id, act_new, rest_today, "done").await;
    let (status, goals_stats_after) =
        get_json(&app, "/v1/stats/goals?window=30", &rest_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(goals_stats_after["current_streak"], 3);

    cleanup_users(&state.pool, &[user.id, rest_user.id]).await;
}

#[tokio::test]
async fn test_stats_performance_5_goals_366_days() {
    let (app, state) = setup_test_app().await;
    let (user, token, today) = create_test_user(&state, UserRole::User, true, "UTC", 400).await;

    let mut action_ids_vec = Vec::new();
    for g_idx in 0..5 {
        let gid = insert_goal(
            &state.pool,
            user.id,
            &format!("Perf Goal {g_idx}"),
            "#10b981",
            400,
            None,
        )
        .await;
        for a_idx in 0..4 {
            let aid = insert_action(
                &state.pool,
                gid,
                user.id,
                &format!("Perf Action {g_idx}-{a_idx}"),
                20,
                400,
                None,
            )
            .await;
            action_ids_vec.push(aid);
        }
    }

    let mut bulk_actions = Vec::new();
    let mut bulk_dates = Vec::new();
    let mut bulk_statuses = Vec::new();
    let mut bulk_coins = Vec::new();
    for d in 0..366_i64 {
        let date = today - Duration::days(d);
        for (idx, aid) in action_ids_vec.iter().enumerate() {
            if (d as usize + idx) % 3 != 0 {
                bulk_actions.push(*aid);
                bulk_dates.push(date);
                bulk_statuses.push("done".to_string());
                bulk_coins.push(10);
            }
        }
    }

    sqlx::query!(
        r#"
        INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
        SELECT $1, u.action_id, u.log_date, u.status, u.coins_earned
        FROM UNNEST($2::uuid[], $3::date[], $4::text[], $5::int4[])
             AS u(action_id, log_date, status, coins_earned)
        "#,
        user.id,
        &bulk_actions,
        &bulk_dates,
        &bulk_statuses,
        &bulk_coins
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let from_366 = (today - Duration::days(365)).to_string();
    let to_0 = today.to_string();

    let t0 = Instant::now();
    let (s_daily, daily_body) = get_json(
        &app,
        &format!("/v1/stats/daily?from={from_366}&to={to_0}"),
        &token,
    )
    .await;
    let d_ms = t0.elapsed().as_millis();
    assert_eq!(s_daily, StatusCode::OK);
    assert_eq!(daily_body["goals"].as_array().unwrap().len(), 5);
    assert_eq!(daily_body["days"].as_array().unwrap().len(), 366);

    let t1 = Instant::now();
    let (s_goals, goals_body) = get_json(&app, "/v1/stats/goals?window=30", &token).await;
    let g_ms = t1.elapsed().as_millis();
    assert_eq!(s_goals, StatusCode::OK);
    assert_eq!(goals_body["goals"].as_array().unwrap().len(), 5);

    let t2 = Instant::now();
    let (s_heat, heat_body) = get_json(
        &app,
        &format!("/v1/stats/heatmap?from={from_366}&to={to_0}"),
        &token,
    )
    .await;
    let h_ms = t2.elapsed().as_millis();
    assert_eq!(s_heat, StatusCode::OK);
    assert_eq!(heat_body["days"].as_array().unwrap().len(), 366);

    println!("Perf 5 goals x 366d: daily={d_ms}ms goals={g_ms}ms heatmap={h_ms}ms");
    assert!(d_ms < 2000 && g_ms < 2000 && h_ms < 2000);

    cleanup_users(&state.pool, &[user.id]).await;
}
