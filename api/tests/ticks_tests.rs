use axum::{
    Router,
    body::Body,
    http::{
        Request, StatusCode,
        header::{
            ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
            ACCESS_CONTROL_REQUEST_METHOD, AUTHORIZATION, CONTENT_TYPE, ORIGIN,
        },
    },
};
use chrono::{Duration, NaiveDate, Utc};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::task::JoinSet;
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
        .max_connections(20)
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

async fn create_test_user_with_tz(state: &AppState, timezone: &str) -> (User, String) {
    let email = format!("tick_test_{}@example.com", Uuid::new_v4());
    let user = sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, full_name, timezone, role, email_verified_at)
        VALUES ($1, 'Tick Tester', $2, 'user', now())
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        email,
        timezone
    )
    .fetch_one(&state.pool)
    .await
    .expect("Failed to create test user");

    let token = jwt::create_access_token(user.id, state.config.jwt_secret.as_bytes(), 900)
        .expect("Failed to create access token");
    (user, token)
}

async fn create_test_action(state: &AppState, user_id: Uuid, coin_reward: i32) -> Uuid {
    let goal_id = sqlx::query_scalar!(
        "INSERT INTO goals (user_id, title) VALUES ($1, 'Test Goal') RETURNING id",
        user_id
    )
    .fetch_one(&state.pool)
    .await
    .expect("Failed to create test goal");

    sqlx::query_scalar!(
        r#"
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
        VALUES ($1, $2, 'Test Action', 30, $3)
        RETURNING id
        "#,
        goal_id,
        user_id,
        coin_reward
    )
    .fetch_one(&state.pool)
    .await
    .expect("Failed to create test action")
}

async fn cleanup_users(pool: &sqlx::PgPool, ids: &[Uuid]) {
    sqlx::query!("DELETE FROM users WHERE id = ANY($1)", ids)
        .execute(pool)
        .await
        .expect("Failed to clean up test users");
}

async fn json_body(res: axum::response::Response) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn test_50_parallel_ticks_pay_only_once() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user_with_tz(&state, "UTC").await;
    let action_id = create_test_action(&state, user.id, 15).await;

    let mut set = JoinSet::new();
    for _ in 0..50 {
        let app_clone = app.clone();
        let token_clone = token.clone();
        set.spawn(async move {
            let req = Request::builder()
                .method("PUT")
                .uri(format!("/v1/actions/{action_id}/tick"))
                .header(AUTHORIZATION, format!("Bearer {token_clone}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "status": "done" }).to_string()))
                .unwrap();
            app_clone.oneshot(req).await.unwrap()
        });
    }

    while let Some(res) = set.join_next().await {
        let resp = res.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    let balance = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", user.id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(balance, 15, "50 parallel ticks must pay only once");

    let tx_count = sqlx::query_scalar!(
        "SELECT COUNT(*)::bigint FROM coin_transactions WHERE user_id = $1 AND ref_type = 'habit_tick'",
        user.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(tx_count, Some(1));

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_backdated_future_window_and_undo_allows_negative_balance() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user_with_tz(&state, "UTC").await;
    let action_id = create_test_action(&state, user.id, 20).await;

    let today: NaiveDate = Utc::now().date_naive();
    let future = today + Duration::days(1);
    let back_3 = today - Duration::days(3);
    let back_8 = today - Duration::days(8);

    // Future date rejected
    let fut_req = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_id}/tick"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "date": future.to_string(), "status": "done" }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(fut_req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // >7 days old rejected
    let old_req = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_id}/tick"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "date": back_8.to_string(), "status": "done" }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(old_req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // Backdated within 7 days gives 0 coins
    let back_req = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_id}/tick"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "date": back_3.to_string(), "status": "done" }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(back_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let back_body = json_body(res).await;
    assert_eq!(back_body["coins_earned"], 0);
    assert_eq!(back_body["coin_balance"], 0);

    // Today tick pays 20 coins
    let today_req = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_id}/tick"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "status": "done" }).to_string()))
        .unwrap();
    let res = app.clone().oneshot(today_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["coin_balance"], 20);

    // Simulate user spending all 20 coins so balance is 0, then undo -> negative balance allowed (-20)
    sqlx::query!("UPDATE users SET coin_balance = 0 WHERE id = $1", user.id)
        .execute(&state.pool)
        .await
        .unwrap();

    let undo_req = Request::builder()
        .method("DELETE")
        .uri(format!("/v1/actions/{action_id}/tick?date={today}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(undo_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let undo_body = json_body(res).await;
    assert_eq!(undo_body["coins_reversed"], 20);
    assert_eq!(undo_body["coin_balance"], -20);

    // Ledger contains both habit_tick and habit_reversal
    let ledger_req = Request::builder()
        .method("GET")
        .uri("/v1/coins/ledger")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let ledger = json_body(app.clone().oneshot(ledger_req).await.unwrap()).await;
    let types: Vec<&str> = ledger
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["ref_type"].as_str().unwrap())
        .collect();
    assert!(types.contains(&"habit_tick"));
    assert!(types.contains(&"habit_reversal"));

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_timezone_change_cannot_give_second_today_and_idor_rejected() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user_with_tz(&state, "Pacific/Honolulu").await;
    let (other_user, other_token) = create_test_user_with_tz(&state, "UTC").await;
    let action_1 = create_test_action(&state, user.id, 10).await;
    let action_2 = create_test_action(&state, user.id, 10).await;

    // Earn coins in Pacific/Honolulu today
    let req1 = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_1}/tick"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "status": "done" }).to_string()))
        .unwrap();
    let res1 = app.clone().oneshot(req1).await.unwrap();
    assert_eq!(res1.status(), StatusCode::OK);
    assert_eq!(json_body(res1).await["coins_earned"], 10);

    // Shift timezone forward to Pacific/Kiritimati (UTC+14, next calendar day)
    let tz_req = Request::builder()
        .method("PATCH")
        .uri("/v1/me")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "timezone": "Pacific/Kiritimati" }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(tz_req).await.unwrap().status(),
        StatusCode::OK
    );

    // Ticking action_2 in the new timezone's "today" within 24h must award 0 coins
    let req2 = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_2}/tick"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "status": "done" }).to_string()))
        .unwrap();
    let res2 = app.clone().oneshot(req2).await.unwrap();
    assert_eq!(res2.status(), StatusCode::OK);
    let body2 = json_body(res2).await;
    assert_eq!(body2["coins_earned"], 0);
    assert_eq!(body2["coin_balance"], 10);

    // IDOR: other_user cannot tick user's action
    let idor_req = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_1}/tick"))
        .header(AUTHORIZATION, format!("Bearer {other_token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "status": "done" }).to_string()))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(idor_req).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

    // Extra field rejected
    let extra_req = Request::builder()
        .method("PUT")
        .uri(format!("/v1/actions/{action_1}/tick"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "status": "done", "coins_earned": 9999 }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(extra_req).await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    cleanup_users(&state.pool, &[user.id, other_user.id]).await;
}

#[tokio::test]
async fn test_cors_preflight_allows_put_for_ticks() {
    let (app, _state) = setup_test_app().await;
    let id = Uuid::new_v4();

    let cases = [
        ("GET", "/v1/goals".to_string()),
        ("POST", "/v1/goals".to_string()),
        ("PATCH", format!("/v1/goals/{id}")),
        ("POST", format!("/v1/goals/{id}/archive")),
        ("PUT", format!("/v1/actions/{id}/tick")),
        ("DELETE", format!("/v1/actions/{id}/tick")),
        ("GET", "/v1/todos".to_string()),
        ("POST", "/v1/todos".to_string()),
        ("PATCH", format!("/v1/todos/{id}")),
        ("POST", format!("/v1/todos/{id}/complete")),
        ("DELETE", format!("/v1/todos/{id}")),
        ("GET", "/v1/coins/ledger".to_string()),
        ("PATCH", "/v1/me".to_string()),
    ];

    for (method, path) in cases {
        let allowed_req = Request::builder()
            .method("OPTIONS")
            .uri(&path)
            .header(ORIGIN, "http://localhost:3000")
            .header(ACCESS_CONTROL_REQUEST_METHOD, method)
            .body(Body::empty())
            .unwrap();

        let res = app.clone().oneshot(allowed_req).await.unwrap();
        assert_eq!(
            res.status(),
            StatusCode::OK,
            "Allowed preflight failed for {method} {path}"
        );
        assert_eq!(
            res.headers()
                .get(ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("http://localhost:3000"),
            "Missing allow-origin for {method} {path}"
        );
        let allow_methods = res
            .headers()
            .get(ACCESS_CONTROL_ALLOW_METHODS)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            allow_methods.contains(method),
            "CORS preflight must allow {method} on {path}, got '{allow_methods}'"
        );

        let evil_req = Request::builder()
            .method("OPTIONS")
            .uri(&path)
            .header(ORIGIN, "https://evil.example.com")
            .header(ACCESS_CONTROL_REQUEST_METHOD, method)
            .body(Body::empty())
            .unwrap();

        let evil_res = app.clone().oneshot(evil_req).await.unwrap();
        assert!(
            evil_res
                .headers()
                .get(ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none(),
            "Foreign origin must receive no CORS allow-origin header for {method} {path}"
        );
    }
}

#[tokio::test]
async fn test_upsert_tick_bounds_notes_to_500_chars() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user_with_tz(&state, "UTC").await;
    let action_id = create_test_action(&state, user.id, 10).await;

    let too_long = "n".repeat(501);
    let res_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/v1/actions/{action_id}/tick"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "status": "done", "notes": too_long }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_bad.status(), StatusCode::BAD_REQUEST);

    let exact_ok = "n".repeat(500);
    let res_ok = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/v1/actions/{action_id}/tick"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "status": "done", "notes": exact_ok }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_ok.status(), StatusCode::OK);

    cleanup_users(&state.pool, &[user.id]).await;
}
