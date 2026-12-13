use axum::{
    Router,
    body::Body,
    http::{
        Method, Request, StatusCode,
        header::{
            ACCESS_CONTROL_REQUEST_HEADERS, ACCESS_CONTROL_REQUEST_METHOD, AUTHORIZATION,
            CONTENT_TYPE, ORIGIN,
        },
    },
};
use chrono::{Duration, Utc};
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
        .expect("Failed to run test migrations");

    let mailer = Arc::new(ConsoleMailer::default());
    let google_verifier = GoogleVerifier::with_jwks_url(
        config.google_client_id.clone(),
        config.google_jwks_url.clone(),
    );

    let state = Arc::new(AppState {
        pool,
        config,
        google_verifier,
        mailer,
        rate_limiter: RateLimiter::new(),
    });

    (create_router(state.clone()), state)
}

async fn create_test_user(
    state: &AppState,
    prefix: &str,
    role: UserRole,
    is_premium: bool,
    coin_balance: i32,
) -> (User, String) {
    let email = format!("{prefix}-{}@example.test", Uuid::new_v4());
    let user = sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, full_name, timezone, role, is_premium, coin_balance, email_verified_at)
        VALUES ($1, 'Rewards Tester', 'UTC', $2, $3, $4, now())
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        email,
        role as UserRole,
        is_premium,
        coin_balance
    )
    .fetch_one(&state.pool)
    .await
    .expect("Insert test user");

    let token = jwt::create_access_token(
        user.id,
        state.config.jwt_secret.as_bytes(),
        state.config.jwt_access_expiration_secs,
    )
    .expect("JWT token");
    (user, token)
}

async fn create_goal_with_action(app: &Router, token: &str, title: &str, coin_reward: i32) -> Uuid {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/goals")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "title": title,
                        "actions": [{ "title": "Daily step", "duration_minutes": 15, "coin_reward": coin_reward }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    Uuid::parse_str(body["actions"][0]["id"].as_str().unwrap()).unwrap()
}

async fn send_json(
    app: &Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(AUTHORIZATION, format!("Bearer {token}"));
    let req_body = match body {
        Some(v) => {
            builder = builder.header(CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app
        .clone()
        .oneshot(builder.body(req_body).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let parsed = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, parsed)
}

async fn send_redeem(
    app: &Router,
    reward_id: Uuid,
    token: &str,
    idem_key: Option<&str>,
    raw_body: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(format!("/v1/rewards/{reward_id}/redeem"))
        .header(AUTHORIZATION, format!("Bearer {token}"));
    if let Some(k) = idem_key {
        builder = builder.header("Idempotency-Key", k);
    }
    let body = match raw_body {
        Some(b) => {
            builder = builder.header(CONTENT_TYPE, "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    let resp = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

#[tokio::test]
async fn test_rewards_cors_preflight_all_routes_and_foreign_origin() {
    let (app, _state) = setup_test_app().await;
    let dummy_id = Uuid::new_v4();
    let cases = [
        ("GET", "/v1/rewards".to_string(), "authorization"),
        (
            "POST",
            "/v1/rewards".to_string(),
            "authorization,content-type",
        ),
        (
            "PATCH",
            format!("/v1/rewards/{dummy_id}"),
            "authorization,content-type",
        ),
        (
            "POST",
            format!("/v1/rewards/{dummy_id}/archive"),
            "authorization",
        ),
        (
            "POST",
            format!("/v1/rewards/{dummy_id}/redeem"),
            "authorization,idempotency-key",
        ),
        (
            "GET",
            "/v1/rewards/redemptions".to_string(),
            "authorization",
        ),
        (
            "GET",
            "/v1/rewards/price-suggestion".to_string(),
            "authorization",
        ),
    ];

    for (req_method, path, req_headers) in &cases {
        let allowed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri(path)
                    .header(ORIGIN, "http://localhost:3000")
                    .header(ACCESS_CONTROL_REQUEST_METHOD, *req_method)
                    .header(ACCESS_CONTROL_REQUEST_HEADERS, *req_headers)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            allowed.status().is_success(),
            "Allowed preflight failed for {req_method} {path}: {}",
            allowed.status()
        );
        assert_eq!(
            allowed
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("http://localhost:3000")
        );
        assert_eq!(
            allowed
                .headers()
                .get("access-control-allow-credentials")
                .and_then(|v| v.to_str().ok()),
            Some("true")
        );
        let allow_methods = allowed
            .headers()
            .get("access-control-allow-methods")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            allow_methods.contains(req_method),
            "Missing {req_method} in Allow-Methods '{allow_methods}' for {path}"
        );
        let allow_headers = allowed
            .headers()
            .get("access-control-allow-headers")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        for expected_hdr in req_headers.split(',') {
            assert!(
                allow_headers.contains(expected_hdr),
                "Missing '{expected_hdr}' in Allow-Headers '{allow_headers}' for {req_method} {path}"
            );
        }

        let foreign = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri(path)
                    .header(ORIGIN, "https://evil.example")
                    .header(ACCESS_CONTROL_REQUEST_METHOD, *req_method)
                    .header(ACCESS_CONTROL_REQUEST_HEADERS, *req_headers)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            foreign
                .headers()
                .get("access-control-allow-origin")
                .is_none(),
            "Foreign origin leaked Allow-Origin on {req_method} {path}"
        );
        assert!(
            foreign
                .headers()
                .get("access-control-allow-credentials")
                .is_none(),
            "Foreign origin leaked Allow-Credentials on {req_method} {path}"
        );
    }
}

#[tokio::test]
async fn test_rewards_free_limit_5_and_premium_admin_unlimited() {
    let (app, state) = setup_test_app().await;
    let (free_u, free_tok) = create_test_user(&state, "rew-free", UserRole::User, false, 0).await;
    let (prem_u, prem_tok) = create_test_user(&state, "rew-prem", UserRole::User, true, 0).await;
    let (admin_u, admin_tok) =
        create_test_user(&state, "rew-admin", UserRole::Admin, false, 0).await;

    let mut first_id = None;
    for i in 1..=5 {
        let (status, body) = send_json(
            &app,
            "POST",
            "/v1/rewards",
            &free_tok,
            Some(json!({ "name": format!("Reward {i}"), "category": "fun", "price": 15 })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        if first_id.is_none() {
            first_id = Some(Uuid::parse_str(body["id"].as_str().unwrap()).unwrap());
        }
    }

    let (status6, body6) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &free_tok,
        Some(json!({ "name": "Reward 6", "category": "food", "price": 15 })),
    )
    .await;
    assert_eq!(status6, StatusCode::FORBIDDEN);
    assert_eq!(body6["error"]["code"], "REWARD_LIMIT_REACHED");

    // Archiving one sets both is_archived and archived_at, and frees a slot for the free user
    let arch_id = first_id.unwrap();
    let (arch_status, arch_body) = send_json(
        &app,
        "POST",
        &format!("/v1/rewards/{arch_id}/archive"),
        &free_tok,
        None,
    )
    .await;
    assert_eq!(arch_status, StatusCode::OK);
    assert!(arch_body["archived_at"].is_string());

    let arch_row = sqlx::query!(
        "SELECT is_archived, archived_at FROM rewards WHERE id = $1",
        arch_id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert!(arch_row.is_archived);
    assert!(arch_row.archived_at.is_some());

    let (status_after, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &free_tok,
        Some(json!({ "name": "Reward 6 replacement", "category": "rest", "price": 20 })),
    )
    .await;
    assert_eq!(status_after, StatusCode::CREATED);

    // Premium and Admin users can create >5 rewards
    for (tok, label) in [(&prem_tok, "Prem"), (&admin_tok, "Admin")] {
        for i in 1..=6 {
            let (st, _) = send_json(
                &app,
                "POST",
                "/v1/rewards",
                tok,
                Some(json!({ "name": format!("{label} Reward {i}"), "category": "custom", "price": 25 })),
            )
            .await;
            assert_eq!(st, StatusCode::CREATED);
        }
    }

    sqlx::query!(
        "DELETE FROM users WHERE id IN ($1, $2, $3)",
        free_u.id,
        prem_u.id,
        admin_u.id
    )
    .execute(&state.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn test_rewards_validation_bounds_xss_and_unknown_fields() {
    let (app, state) = setup_test_app().await;
    let (u, tok) = create_test_user(&state, "rew-val", UserRole::User, false, 100).await;

    // No actions -> minimum is 10
    let (st_low0, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok,
        Some(json!({ "name": "Too cheap", "category": "food", "price": 9 })),
    )
    .await;
    assert_eq!(st_low0, StatusCode::BAD_REQUEST);

    // Add action with 15 coins -> 1.5 * 15 = 22.5 -> ceil_5 = 25 minimum
    create_goal_with_action(&app, &tok, "Fit", 15).await;

    let (st_low1, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok,
        Some(json!({ "name": "Below 25", "category": "food", "price": 20 })),
    )
    .await;
    assert_eq!(st_low1, StatusCode::BAD_REQUEST);

    // Price above 50000 rejected
    let (st_high, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok,
        Some(json!({ "name": "Too costly", "category": "shopping", "price": 50001 })),
    )
    .await;
    assert_eq!(st_high, StatusCode::BAD_REQUEST);

    // Control characters and >60 chars rejected
    let (st_ctrl, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok,
        Some(json!({ "name": "Bad\nName", "category": "fun", "price": 25 })),
    )
    .await;
    assert_eq!(st_ctrl, StatusCode::BAD_REQUEST);

    let (st_long, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok,
        Some(json!({ "name": "a".repeat(61), "category": "fun", "price": 25 })),
    )
    .await;
    assert_eq!(st_long, StatusCode::BAD_REQUEST);

    // Extra field on create rejected (deny_unknown_fields)
    let (st_extra_create, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok,
        Some(json!({ "name": "Legit", "category": "fun", "price": 25, "extra": true })),
    )
    .await;
    assert_eq!(st_extra_create, StatusCode::UNPROCESSABLE_ENTITY);

    // HTML in name stored verbatim as plain text
    let xss_name = r#"<img src=x onerror="alert(1)"> Coffee"#;
    let (st_xss, body_xss) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok,
        Some(json!({ "name": format!("  {xss_name}  "), "category": "food", "price": 25 })),
    )
    .await;
    assert_eq!(st_xss, StatusCode::CREATED);
    assert_eq!(body_xss["name"], xss_name);
    let rid = Uuid::parse_str(body_xss["id"].as_str().unwrap()).unwrap();

    // Extra field on edit rejected; invalid edit price below minimum rejected
    let (st_extra_edit, _) = send_json(
        &app,
        "PATCH",
        &format!("/v1/rewards/{rid}"),
        &tok,
        Some(json!({ "name": "Coffee", "user_id": u.id })),
    )
    .await;
    assert_eq!(st_extra_edit, StatusCode::UNPROCESSABLE_ENTITY);

    let (st_edit_low, _) = send_json(
        &app,
        "PATCH",
        &format!("/v1/rewards/{rid}"),
        &tok,
        Some(json!({ "price": 24 })),
    )
    .await;
    assert_eq!(st_edit_low, StatusCode::BAD_REQUEST);

    // Redeem with request body (price or empty object) rejected
    let key1 = Uuid::new_v4().to_string();
    let (st_body_price, _) =
        send_redeem(&app, rid, &tok, Some(&key1), Some(r#"{"price":1}"#)).await;
    assert_eq!(st_body_price, StatusCode::BAD_REQUEST);

    let key2 = Uuid::new_v4().to_string();
    let (st_body_empty_json, _) = send_redeem(&app, rid, &tok, Some(&key2), Some("{}")).await;
    assert_eq!(st_body_empty_json, StatusCode::BAD_REQUEST);

    // Body > 1 KB on redeem is rejected with 413 Payload Too Large before reading into handler
    let key_large = Uuid::new_v4().to_string();
    let large_body = format!(r#"{{"pad":"{}"}}"#, "x".repeat(1500));
    let (st_large_body, _) =
        send_redeem(&app, rid, &tok, Some(&key_large), Some(&large_body)).await;
    assert_eq!(st_large_body, StatusCode::PAYLOAD_TOO_LARGE);
    let bal_after_large = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", u.id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(bal_after_large, 100);

    // Missing or invalid Idempotency-Key rejected
    let (st_no_key, _) = send_redeem(&app, rid, &tok, None, None).await;
    assert_eq!(st_no_key, StatusCode::BAD_REQUEST);
    let (st_bad_key, _) = send_redeem(&app, rid, &tok, Some("not-a-uuid"), None).await;
    assert_eq!(st_bad_key, StatusCode::BAD_REQUEST);

    // CORS preflight allows Idempotency-Key
    let preflight = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::OPTIONS)
                .uri(format!("/v1/rewards/{rid}/redeem"))
                .header(ORIGIN, "http://localhost:3000")
                .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
                .header(
                    ACCESS_CONTROL_REQUEST_HEADERS,
                    "authorization,idempotency-key",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(preflight.status().is_success());
    let allow_headers = preflight
        .headers()
        .get("access-control-allow-headers")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    assert!(allow_headers.contains("idempotency-key"));

    sqlx::query!("DELETE FROM users WHERE id = $1", u.id)
        .execute(&state.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_rewards_price_suggestion_math() {
    let (app, state) = setup_test_app().await;
    let (u, tok) = create_test_user(&state, "rew-sug", UserRole::User, false, 0).await;

    // 1. No actions, no data -> minimum=10, avg=0, all suggestions clamped to 10
    let (st1, s1) = send_json(&app, "GET", "/v1/rewards/price-suggestion", &tok, None).await;
    assert_eq!(st1, StatusCode::OK);
    assert_eq!(s1["minimum"], 10);
    assert_eq!(s1["used_fallback"], true);
    assert_eq!(s1["small"], 10);
    assert_eq!(s1["medium"], 10);
    assert_eq!(s1["big"], 10);

    // 2. Planned = 20, <3 days data -> minimum = 30, avg = 12 (60%), small=35, medium=70, big=240
    create_goal_with_action(&app, &tok, "Study", 20).await;
    let (st2, s2) = send_json(&app, "GET", "/v1/rewards/price-suggestion", &tok, None).await;
    assert_eq!(st2, StatusCode::OK);
    assert_eq!(s2["minimum"], 30);
    assert_eq!(s2["used_fallback"], true);
    assert!((s2["average_daily_coins"].as_f64().unwrap() - 12.0).abs() < 1e-6);
    assert_eq!(s2["small"], 35);
    assert_eq!(s2["medium"], 70);
    assert_eq!(s2["big"], 240);

    // 3. Seed 4 days in last 14 days totaling 280 earned -> avg = 280/14 = 20 -> small=60, medium=120, big=400
    for day_offset in [1_i64, 2, 4, 6] {
        let ts = Utc::now() - Duration::days(day_offset);
        let award_date = ts.date_naive();
        sqlx::query!(
            r#"
            INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description, created_at)
            VALUES ($1, 70, 'habit_tick', $2, $3, 'Seeded credit', $4)
            "#,
            u.id,
            Uuid::new_v4(),
            award_date,
            ts
        )
        .execute(&state.pool)
        .await
        .unwrap();
    }
    // Also insert a debit (reward_redeem) and an old credit (>14 days ago) — neither should count in 14d credit average
    let old_ts = Utc::now() - Duration::days(20);
    sqlx::query!(
        r#"
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description, created_at)
        VALUES ($1, 500, 'todo_completed', $2, $3, 'Old credit', $4)
        "#,
        u.id,
        Uuid::new_v4(),
        old_ts.date_naive(),
        old_ts
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let (st3, s3) = send_json(&app, "GET", "/v1/rewards/price-suggestion", &tok, None).await;
    assert_eq!(st3, StatusCode::OK);
    assert_eq!(s3["used_fallback"], false);
    assert_eq!(s3["days_with_data"], 4);
    assert!((s3["average_daily_coins"].as_f64().unwrap() - 20.0).abs() < 1e-6);
    assert_eq!(s3["small"], 60);
    assert_eq!(s3["medium"], 120);
    assert_eq!(s3["big"], 400);

    sqlx::query!("DELETE FROM users WHERE id = $1", u.id)
        .execute(&state.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_rewards_user_isolation_archive_price_edit_and_negative_balance() {
    let (app, state) = setup_test_app().await;
    let (ua, tok_a) = create_test_user(&state, "rew-a", UserRole::User, false, 100).await;
    sqlx::query!(
        r#"
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
        VALUES ($1, 100, 'habit_tick', $2, CURRENT_DATE, 'Initial balance ua')
        "#,
        ua.id,
        Uuid::new_v4()
    )
    .execute(&state.pool)
    .await
    .unwrap();
    let (ub, tok_b) = create_test_user(&state, "rew-b", UserRole::User, false, 100).await;

    let (st, created) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok_a,
        Some(json!({ "name": "Gelato", "category": "food", "price": 30 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let rid = Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();

    // User B cannot see, edit, archive, or redeem User A's reward
    let (_, list_b) = send_json(&app, "GET", "/v1/rewards", &tok_b, None).await;
    assert_eq!(list_b["rewards"].as_array().unwrap().len(), 0);

    let (st_patch_b, _) = send_json(
        &app,
        "PATCH",
        &format!("/v1/rewards/{rid}"),
        &tok_b,
        Some(json!({ "price": 40 })),
    )
    .await;
    assert_eq!(st_patch_b, StatusCode::NOT_FOUND);

    let (st_arch_b, _) = send_json(
        &app,
        "POST",
        &format!("/v1/rewards/{rid}/archive"),
        &tok_b,
        None,
    )
    .await;
    assert_eq!(st_arch_b, StatusCode::NOT_FOUND);

    let (st_redeem_b, _) =
        send_redeem(&app, rid, &tok_b, Some(&Uuid::new_v4().to_string()), None).await;
    assert_eq!(st_redeem_b, StatusCode::NOT_FOUND);

    // User A redeems at price 30 -> cost_at_time = 30
    let (st_red1, red1) =
        send_redeem(&app, rid, &tok_a, Some(&Uuid::new_v4().to_string()), None).await;
    assert_eq!(st_red1, StatusCode::OK);
    assert_eq!(red1["redemption"]["cost_at_time"], 30);
    assert_eq!(red1["coin_balance"], 70);

    // Edit price to 50 -> applies to next redeem; old redemption still shows 30
    let (st_edit, _) = send_json(
        &app,
        "PATCH",
        &format!("/v1/rewards/{rid}"),
        &tok_a,
        Some(json!({ "price": 50 })),
    )
    .await;
    assert_eq!(st_edit, StatusCode::OK);

    let (st_red2, red2) =
        send_redeem(&app, rid, &tok_a, Some(&Uuid::new_v4().to_string()), None).await;
    assert_eq!(st_red2, StatusCode::OK);
    assert_eq!(red2["redemption"]["cost_at_time"], 50);
    assert_eq!(red2["coin_balance"], 20);

    // Archive reward -> cannot be redeemed, disappears from active list, redemptions preserved forever
    let (st_arch_a, _) = send_json(
        &app,
        "POST",
        &format!("/v1/rewards/{rid}/archive"),
        &tok_a,
        None,
    )
    .await;
    assert_eq!(st_arch_a, StatusCode::OK);

    let (st_red_arch, _) =
        send_redeem(&app, rid, &tok_a, Some(&Uuid::new_v4().to_string()), None).await;
    assert_eq!(st_red_arch, StatusCode::NOT_FOUND);

    let (_, list_a) = send_json(&app, "GET", "/v1/rewards", &tok_a, None).await;
    assert_eq!(list_a["rewards"].as_array().unwrap().len(), 0);

    let (_, hist) = send_json(&app, "GET", "/v1/rewards/redemptions", &tok_a, None).await;
    let items = hist["redemptions"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["cost_at_time"], 50);
    assert_eq!(items[1]["cost_at_time"], 30);

    let ua_cached = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", ua.id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    let ua_ledger = sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(amount), 0)::integer as "sum!" FROM coin_transactions WHERE user_id = $1"#,
        ua.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(ua_cached, 20);
    assert_eq!(ua_ledger, 20);

    // Negative balance user (e.g. undo reversal) cannot redeem
    let (u_neg, tok_neg) = create_test_user(&state, "rew-neg", UserRole::User, false, -15).await;
    let (_, neg_rew) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok_neg,
        Some(json!({ "name": "Nap", "category": "rest", "price": 10 })),
    )
    .await;
    let neg_rid = Uuid::parse_str(neg_rew["id"].as_str().unwrap()).unwrap();
    let (st_neg_red, neg_body) = send_redeem(
        &app,
        neg_rid,
        &tok_neg,
        Some(&Uuid::new_v4().to_string()),
        None,
    )
    .await;
    assert_eq!(st_neg_red, StatusCode::CONFLICT);
    assert_eq!(neg_body["error"]["code"], "INSUFFICIENT_COINS");
    assert_eq!(neg_body["error"]["coins_needed"], 25);

    let neg_bal_after =
        sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", u_neg.id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    let neg_redemptions_count = sqlx::query_scalar!(
        r#"SELECT COUNT(*)::bigint as "c!" FROM reward_redemptions WHERE user_id = $1"#,
        u_neg.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(neg_bal_after, -15);
    assert_eq!(neg_redemptions_count, 0);

    sqlx::query!(
        "DELETE FROM users WHERE id IN ($1, $2, $3)",
        ua.id,
        ub.id,
        u_neg.id
    )
    .execute(&state.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn test_rewards_parallel_redeems_idempotency_and_ledger_invariant() {
    let (app, state) = setup_test_app().await;

    // A) 50 PARALLEL redeems with SAME idempotency key -> charged exactly once (150 -> 120)
    let (u_same, tok_same) =
        create_test_user(&state, "rew-par-same", UserRole::User, false, 150).await;
    sqlx::query!(
        r#"
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
        VALUES ($1, 150, 'habit_tick', $2, CURRENT_DATE, 'Initial balance A')
        "#,
        u_same.id,
        Uuid::new_v4()
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let (_, r30) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok_same,
        Some(json!({ "name": "Movie", "category": "fun", "price": 30 })),
    )
    .await;
    let rid_same = Uuid::parse_str(r30["id"].as_str().unwrap()).unwrap();

    let same_key = Uuid::new_v4().to_string();
    let mut set_same = JoinSet::new();
    for _ in 0..50 {
        let app_c = app.clone();
        let tok_c = tok_same.clone();
        let key_c = same_key.clone();
        set_same
            .spawn(async move { send_redeem(&app_c, rid_same, &tok_c, Some(&key_c), None).await });
    }
    let mut fresh_count = 0;
    let mut replayed_count = 0;
    while let Some(res) = set_same.join_next().await {
        let (st, body) = res.unwrap();
        assert_eq!(st, StatusCode::OK);
        if body["replayed"] == json!(false) {
            fresh_count += 1;
        } else if body["replayed"] == json!(true) {
            replayed_count += 1;
        }
    }
    assert_eq!(fresh_count, 1);
    assert_eq!(replayed_count, 49);

    let bal_same = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", u_same.id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    let sum_same = sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(amount), 0)::integer as "sum!" FROM coin_transactions WHERE user_id = $1"#,
        u_same.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(bal_same, 120);
    assert_eq!(sum_same, 120);

    // B) 50 parallel redeems with DIFFERENT keys when balance (120) buys exactly 1 of a 90-coin reward
    let (u_one, tok_one) =
        create_test_user(&state, "rew-par-one", UserRole::User, false, 120).await;
    sqlx::query!(
        r#"
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
        VALUES ($1, 120, 'habit_tick', $2, CURRENT_DATE, 'Initial balance B')
        "#,
        u_one.id,
        Uuid::new_v4()
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let (_, r90) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok_one,
        Some(json!({ "name": "Jacket", "category": "shopping", "price": 90 })),
    )
    .await;
    let rid_90 = Uuid::parse_str(r90["id"].as_str().unwrap()).unwrap();

    let mut set_one = JoinSet::new();
    for _ in 0..50 {
        let app_c = app.clone();
        let tok_c = tok_one.clone();
        set_one.spawn(async move {
            send_redeem(
                &app_c,
                rid_90,
                &tok_c,
                Some(&Uuid::new_v4().to_string()),
                None,
            )
            .await
        });
    }
    let mut ok_one = 0;
    let mut conflict_one = 0;
    while let Some(res) = set_one.join_next().await {
        let (st, body) = res.unwrap();
        match st {
            StatusCode::OK => ok_one += 1,
            StatusCode::CONFLICT => {
                assert_eq!(body["error"]["code"], "INSUFFICIENT_COINS");
                conflict_one += 1;
            }
            other => panic!("Unexpected status {other}: {body}"),
        }
    }
    assert_eq!(ok_one, 1);
    assert_eq!(conflict_one, 49);

    let bal_one = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", u_one.id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    let sum_one = sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(amount), 0)::integer as "sum!" FROM coin_transactions WHERE user_id = $1"#,
        u_one.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(bal_one, 30);
    assert_eq!(sum_one, 30);

    // C) 50 parallel redeems with DIFFERENT keys when balance (90) buys exactly 3 of a 30-coin reward
    let (u_three, tok_three) =
        create_test_user(&state, "rew-par-three", UserRole::User, false, 90).await;
    sqlx::query!(
        r#"
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, award_date, description)
        VALUES ($1, 90, 'todo_completed', $2, CURRENT_DATE, 'Initial balance C')
        "#,
        u_three.id,
        Uuid::new_v4()
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let (_, r30_three) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok_three,
        Some(json!({ "name": "Latte", "category": "food", "price": 30 })),
    )
    .await;
    let rid_30_three = Uuid::parse_str(r30_three["id"].as_str().unwrap()).unwrap();

    let mut set_three = JoinSet::new();
    for _ in 0..50 {
        let app_c = app.clone();
        let tok_c = tok_three.clone();
        set_three.spawn(async move {
            send_redeem(
                &app_c,
                rid_30_three,
                &tok_c,
                Some(&Uuid::new_v4().to_string()),
                None,
            )
            .await
        });
    }
    let mut ok_three = 0;
    let mut conflict_three = 0;
    while let Some(res) = set_three.join_next().await {
        let (st, body) = res.unwrap();
        match st {
            StatusCode::OK => ok_three += 1,
            StatusCode::CONFLICT => {
                assert_eq!(body["error"]["code"], "INSUFFICIENT_COINS");
                conflict_three += 1;
            }
            other => panic!("Unexpected status {other}: {body}"),
        }
    }
    assert_eq!(ok_three, 3);
    assert_eq!(conflict_three, 47);

    let bal_three = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", u_three.id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    let sum_three = sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(amount), 0)::integer as "sum!" FROM coin_transactions WHERE user_id = $1"#,
        u_three.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(bal_three, 0);
    assert_eq!(sum_three, 0);

    let redeem_ledger_count = sqlx::query_scalar!(
        r#"SELECT COUNT(*)::bigint as "c!" FROM coin_transactions WHERE user_id = $1 AND ref_type = 'reward_redeem'"#,
        u_three.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(redeem_ledger_count, 3);

    sqlx::query!(
        "DELETE FROM users WHERE id IN ($1, $2, $3)",
        u_same.id,
        u_one.id,
        u_three.id
    )
    .execute(&state.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn test_rewards_rate_limiter_60_per_min() {
    let (app, state) = setup_test_app().await;
    let (u1, tok1) = create_test_user(&state, "rew-rl1", UserRole::User, true, 1000).await;
    let (u2, tok2) = create_test_user(&state, "rew-rl2", UserRole::User, true, 1000).await;

    let mut first_rid = None;
    for i in 1..=60 {
        let (st, body) = send_json(
            &app,
            "POST",
            "/v1/rewards",
            &tok1,
            Some(json!({ "name": format!("RL {i}"), "category": "custom", "price": 10 })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        if first_rid.is_none() {
            first_rid = Some(Uuid::parse_str(body["id"].as_str().unwrap()).unwrap());
        }
    }
    let (st_61_create, _) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok1,
        Some(json!({ "name": "RL 61", "category": "custom", "price": 10 })),
    )
    .await;
    assert_eq!(st_61_create, StatusCode::TOO_MANY_REQUESTS);

    // Separate user is unaffected
    let (st_u2, body_u2) = send_json(
        &app,
        "POST",
        "/v1/rewards",
        &tok2,
        Some(json!({ "name": "U2 reward", "category": "fun", "price": 10 })),
    )
    .await;
    assert_eq!(st_u2, StatusCode::CREATED);
    assert!(body_u2["id"].is_string());

    // Redeem rate limit: 60 per minute per user
    let rid = first_rid.unwrap();
    for _ in 1..=60 {
        let (st, _) = send_redeem(&app, rid, &tok1, Some(&Uuid::new_v4().to_string()), None).await;
        assert_eq!(st, StatusCode::OK);
    }
    let (st_61_redeem, _) =
        send_redeem(&app, rid, &tok1, Some(&Uuid::new_v4().to_string()), None).await;
    assert_eq!(st_61_redeem, StatusCode::TOO_MANY_REQUESTS);

    sqlx::query!("DELETE FROM users WHERE id IN ($1, $2)", u1.id, u2.id)
        .execute(&state.pool)
        .await
        .unwrap();
}
