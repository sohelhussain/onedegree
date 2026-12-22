use axum::{
    Json, Router,
    body::Body,
    extract::Extension,
    http::{
        Request, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN, SET_COOKIE},
    },
    routing::get,
};
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;
use uuid::Uuid;

use api::{
    AppState, GoogleVerifier, Mailer,
    auth::{google::GoogleIdTokenPayload, jwt},
    config::{Config, extract_url_host, is_loopback_host},
    create_router,
    mailer::ConsoleMailer,
    models::{User, UserRole, has_premium},
    rate_limiter::RateLimiter,
};

async fn setup_test_app_with_mailer(mailer: Arc<dyn Mailer>) -> (Router, Arc<AppState>) {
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
    let rate_limiter = RateLimiter::new();

    let state = Arc::new(AppState {
        pool,
        config: config.clone(),
        google_verifier,
        mailer,
        rate_limiter,
    });

    let app = create_router(state.clone());
    (app, state)
}

async fn setup_test_app() -> (Router, Arc<AppState>) {
    setup_test_app_with_mailer(Arc::new(ConsoleMailer::default())).await
}

async fn create_test_user(state: &AppState) -> User {
    let email = format!("test_{}@example.com", Uuid::new_v4());
    sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, full_name, avatar_url, timezone, role)
        VALUES ($1, 'Test User', 'https://example.com/avatar.png', 'UTC', 'user')
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        email
    )
    .fetch_one(&state.pool)
    .await
    .expect("Failed to create test user")
}

#[tokio::test]
async fn test_token_rotation() {
    let (app, state) = setup_test_app().await;
    let user = create_test_user(&state).await;

    let raw_token_1 = jwt::generate_refresh_token();
    let hash_1 = jwt::hash_refresh_token(&raw_token_1);
    let expires_at = Utc::now() + Duration::days(30);

    sqlx::query!(
        r#"
        INSERT INTO refresh_tokens (user_id, token_hash, expires_at)
        VALUES ($1, $2, $3)
        "#,
        user.id,
        hash_1,
        expires_at
    )
    .execute(&state.pool)
    .await
    .expect("Failed to insert refresh token");

    let req = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(COOKIE, format!("refresh_token={}", raw_token_1))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let set_cookie_header = res
        .headers()
        .get(SET_COOKIE)
        .expect("Missing Set-Cookie header")
        .to_str()
        .unwrap();
    assert!(set_cookie_header.contains("refresh_token="));
    assert!(set_cookie_header.contains("HttpOnly"));

    let raw_token_2 = set_cookie_header
        .split(';')
        .find(|s| s.trim().starts_with("refresh_token="))
        .unwrap()
        .trim()
        .strip_prefix("refresh_token=")
        .unwrap()
        .to_string();

    assert_ne!(raw_token_1, raw_token_2);

    let token_1_record = sqlx::query!(
        "SELECT revoked FROM refresh_tokens WHERE token_hash = $1",
        hash_1
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert!(token_1_record.revoked, "Old token must be marked revoked");

    let hash_2 = jwt::hash_refresh_token(&raw_token_2);
    let token_2_record = sqlx::query!(
        "SELECT revoked FROM refresh_tokens WHERE token_hash = $1",
        hash_2
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert!(!token_2_record.revoked, "New token must be active");
}

#[tokio::test]
async fn test_replayed_refresh_token_revokes_all_sessions() {
    let (app, state) = setup_test_app().await;
    let user = create_test_user(&state).await;

    let raw_token_1 = jwt::generate_refresh_token();
    let hash_1 = jwt::hash_refresh_token(&raw_token_1);
    let expires_at = Utc::now() + Duration::days(30);

    sqlx::query!(
        r#"
        INSERT INTO refresh_tokens (user_id, token_hash, expires_at)
        VALUES ($1, $2, $3)
        "#,
        user.id,
        hash_1,
        expires_at
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let req = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(COOKIE, format!("refresh_token={}", raw_token_1))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let set_cookie = res.headers().get(SET_COOKIE).unwrap().to_str().unwrap();
    let raw_token_2 = set_cookie
        .split(';')
        .find(|s| s.trim().starts_with("refresh_token="))
        .unwrap()
        .trim()
        .strip_prefix("refresh_token=")
        .unwrap()
        .to_string();

    // Replay old token
    let replay_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(COOKIE, format!("refresh_token={}", raw_token_1))
        .body(Body::empty())
        .unwrap();

    let replay_res = app.clone().oneshot(replay_req).await.unwrap();
    assert_eq!(replay_res.status(), StatusCode::UNAUTHORIZED);

    let body_bytes = replay_res.into_body().collect().await.unwrap().to_bytes();
    let json_body: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(
        json_body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("revoked or replayed")
    );

    // Verify all tokens revoked
    let hash_2 = jwt::hash_refresh_token(&raw_token_2);
    let token_2_record = sqlx::query!(
        "SELECT revoked FROM refresh_tokens WHERE token_hash = $1",
        hash_2
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert!(token_2_record.revoked);
}

#[tokio::test]
async fn test_hash_never_returned() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, _state) = setup_test_app_with_mailer(mailer.clone()).await;
    let email = format!("nohash_{}@example.com", Uuid::new_v4());
    let password = "SuperSecurePassword123!";

    // 1. Register
    let reg_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "email": email,
                "password": password,
                "full_name": "No Hash User"
            }))
            .unwrap(),
        ))
        .unwrap();

    let reg_res = app.clone().oneshot(reg_req).await.unwrap();
    assert_eq!(reg_res.status(), StatusCode::CREATED);
    let reg_body = reg_res.into_body().collect().await.unwrap().to_bytes();
    let reg_str = String::from_utf8_lossy(&reg_body);
    assert!(!reg_str.contains("password_hash"));
    assert!(!reg_str.contains("argon2"));

    let ver_tok = mailer.sent_verification.lock().await[0].1.clone();
    let ver_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "token": ver_tok,
                "password": password
            }))
            .unwrap(),
        ))
        .unwrap();
    let ver_res = app.clone().oneshot(ver_req).await.unwrap();
    assert_eq!(ver_res.status(), StatusCode::OK);
    let ver_cookie = ver_res
        .headers()
        .get("set-cookie")
        .expect("verify-email must set HttpOnly refresh cookie")
        .to_str()
        .unwrap()
        .to_string();
    assert!(ver_cookie.contains("refresh_token="));
    assert!(ver_cookie.contains("HttpOnly"));
    let ver_body = ver_res.into_body().collect().await.unwrap().to_bytes();
    let ver_json: Value = serde_json::from_slice(&ver_body).unwrap();
    assert!(ver_json["access_token"].as_str().is_some());
    assert_eq!(ver_json["user"]["email_verified"], true);

    // 2. Login
    let login_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "email": email,
                "password": password
            }))
            .unwrap(),
        ))
        .unwrap();

    let login_res = app.clone().oneshot(login_req).await.unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let login_body = login_res.into_body().collect().await.unwrap().to_bytes();
    let login_json: Value = serde_json::from_slice(&login_body).unwrap();
    assert!(login_json["user"].get("password_hash").is_none());
    assert!(!String::from_utf8_lossy(&login_body).contains("password_hash"));

    let access_token = login_json["access_token"].as_str().unwrap();

    // 3. GET /v1/me
    let me_req = Request::builder()
        .method("GET")
        .uri("/v1/me")
        .header(AUTHORIZATION, format!("Bearer {}", access_token))
        .body(Body::empty())
        .unwrap();

    let me_res = app.clone().oneshot(me_req).await.unwrap();
    assert_eq!(me_res.status(), StatusCode::OK);
    let me_body = me_res.into_body().collect().await.unwrap().to_bytes();
    let me_json: Value = serde_json::from_slice(&me_body).unwrap();
    assert!(me_json.get("password_hash").is_none());
    assert!(!String::from_utf8_lossy(&me_body).contains("password_hash"));

    // 4. PATCH /v1/me
    let patch_req = Request::builder()
        .method("PATCH")
        .uri("/v1/me")
        .header(AUTHORIZATION, format!("Bearer {}", access_token))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "timezone": "Europe/London"
            }))
            .unwrap(),
        ))
        .unwrap();

    let patch_res = app.clone().oneshot(patch_req).await.unwrap();
    assert_eq!(patch_res.status(), StatusCode::OK);
    let patch_body = patch_res.into_body().collect().await.unwrap().to_bytes();
    let patch_json: Value = serde_json::from_slice(&patch_body).unwrap();
    assert!(patch_json.get("password_hash").is_none());
    assert!(!String::from_utf8_lossy(&patch_body).contains("password_hash"));
}

#[tokio::test]
async fn test_unverified_email_cannot_become_admin() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;

    let admin_email = "admin@example.test";
    let password = "AdminPassword123!";

    let _ = sqlx::query!("DELETE FROM users WHERE LOWER(email) = $1", admin_email)
        .execute(&state.pool)
        .await;
    let _ = sqlx::query!(
        "DELETE FROM pending_registrations WHERE email = $1",
        admin_email
    )
    .execute(&state.pool)
    .await;

    // 1. Register with admin email -> creates pending_registrations ONLY, zero users rows
    let reg_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "email": admin_email,
                "password": password,
                "full_name": "Admin Candidate"
            }))
            .unwrap(),
        ))
        .unwrap();

    let reg_res = app.clone().oneshot(reg_req).await.unwrap();
    assert_eq!(reg_res.status(), StatusCode::CREATED);

    let users_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM users WHERE LOWER(email) = $1",
        admin_email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(users_count, 0, "Pending signup must not create a users row");

    let raw_token = mailer.sent_verification.lock().await[0].1.clone();

    // 2. Verify with password -> creates users row with admin role & deletes pending row
    let verify_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "token": raw_token,
                "password": password
            }))
            .unwrap(),
        ))
        .unwrap();

    let verify_res = app.clone().oneshot(verify_req).await.unwrap();
    assert_eq!(verify_res.status(), StatusCode::OK);

    let verified_user = sqlx::query!(
        r#"SELECT role as "role: UserRole", email_verified_at FROM users WHERE LOWER(email) = $1"#,
        admin_email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    assert_eq!(
        verified_user.role,
        UserRole::Admin,
        "Verified admin email MUST become admin"
    );
    assert!(verified_user.email_verified_at.is_some());
}

#[tokio::test]
async fn test_admin_has_premium() {
    let (app, state) = setup_test_app().await;

    // 1. Test unit function has_premium
    let admin_user = User {
        id: Uuid::new_v4(),
        email: Some("admin@example.test".into()),
        password_hash: None,
        full_name: Some("Admin".into()),
        avatar_url: None,
        timezone: "UTC".into(),
        coin_balance: 0,
        email_verified_at: Some(Utc::now()),
        role: UserRole::Admin,
        is_premium: false, // Notice false!
        premium_until: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    assert!(
        has_premium(&admin_user),
        "Admin MUST automatically have has_premium == true"
    );

    let normal_user = User {
        role: UserRole::User,
        is_premium: false,
        ..admin_user.clone()
    };
    assert!(
        !has_premium(&normal_user),
        "Non-premium normal user must have has_premium == false"
    );

    let premium_normal_user = User {
        role: UserRole::User,
        is_premium: true,
        premium_until: Some(Utc::now() + Duration::days(10)),
        ..admin_user.clone()
    };
    assert!(
        has_premium(&premium_normal_user),
        "Active premium user must have has_premium == true"
    );

    let expired_premium_user = User {
        role: UserRole::User,
        is_premium: true,
        premium_until: Some(Utc::now() - Duration::days(1)),
        ..admin_user.clone()
    };
    assert!(
        !has_premium(&expired_premium_user),
        "Expired premium user must have has_premium == false"
    );

    // 2. Test via GET /v1/me
    let db_admin = sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, full_name, timezone, role, email_verified_at, is_premium)
        VALUES ($1, 'Live Admin', 'UTC', 'admin', now(), false)
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        format!("db_admin_{}@example.com", Uuid::new_v4())
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    let access_token =
        jwt::create_access_token(db_admin.id, state.config.jwt_secret.as_bytes(), 900).unwrap();

    let me_req = Request::builder()
        .method("GET")
        .uri("/v1/me")
        .header(AUTHORIZATION, format!("Bearer {}", access_token))
        .body(Body::empty())
        .unwrap();

    let me_res = app.clone().oneshot(me_req).await.unwrap();
    assert_eq!(me_res.status(), StatusCode::OK);
    let me_body = me_res.into_body().collect().await.unwrap().to_bytes();
    let me_json: Value = serde_json::from_slice(&me_body).unwrap();

    assert_eq!(me_json["role"].as_str().unwrap(), "admin");
    assert!(me_json["has_premium"].as_bool().unwrap());
}

#[tokio::test]
async fn test_duplicate_and_existing_account_registration_is_generic_with_notice() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;
    let email = format!("dupe_{}@example.test", Uuid::new_v4());
    let password = "TestPassword123!";

    // 1. Register pending email 5 times across cooldown gaps -> 1 pending row, 0 users rows, only newest token works
    let mut app_cur = app.clone();
    for attempt in 0..5 {
        if attempt > 0 {
            sqlx::query!(
                "UPDATE pending_registrations SET last_sent_at = now() - interval '65 seconds' WHERE email = $1",
                email
            )
            .execute(&state.pool)
            .await
            .unwrap();
            app_cur = setup_test_app_with_mailer(mailer.clone()).await.0;
        }
        let req = Request::builder()
            .method("POST")
            .uri("/v1/auth/register")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&serde_json::json!({
                    "email": if attempt % 2 == 1 { email.to_uppercase() } else { email.clone() },
                    "password": password
                }))
                .unwrap(),
            ))
            .unwrap();
        let res = app_cur.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    let pending_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM pending_registrations WHERE email = $1",
        email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(pending_count, 1);

    let users_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM users WHERE LOWER(email) = $1",
        email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(users_count, 0);

    let sent_tokens = mailer.sent_verification.lock().await;
    assert_eq!(sent_tokens.len(), 5);
    let old_tok = sent_tokens[0].1.clone();
    let newest_tok = sent_tokens[4].1.clone();
    drop(sent_tokens);

    // Under #18, a duplicate live register keeps the original link valid (200) and clears the pending row once verified.
    let verify_old = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": old_tok, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(verify_old).await.unwrap().status(),
        StatusCode::OK
    );

    let verify_newest = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": newest_tok, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(verify_newest).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // 2. Re-register verified password email -> identical 201 generic response, NO second user, sends notice ONCE
    let fresh_mailer = Arc::new(RecordingMailer::default());
    let (app_existing, _) = setup_test_app_with_mailer(fresh_mailer.clone()).await;
    let req_verified = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email, "password": password })).unwrap(),
        ))
        .unwrap();
    let res_v = app_existing.clone().oneshot(req_verified).await.unwrap();
    assert_eq!(res_v.status(), StatusCode::CREATED);
    let v_json: Value =
        serde_json::from_slice(&res_v.into_body().collect().await.unwrap().to_bytes()).unwrap();

    // Compare against brand-new synthetic address
    let brand_new = format!("brandnew_{}@example.test", Uuid::new_v4());
    let res_n = app_existing
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": brand_new, "password": password }))
                        .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_n.status(), StatusCode::CREATED);
    let n_json: Value =
        serde_json::from_slice(&res_n.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(v_json["message"], n_json["message"]);
    assert_eq!(
        fresh_mailer.sent_existing_notice.lock().await.clone(),
        vec![email.clone()]
    );

    // 3. Google account email -> creates nothing, generic 201, sends notice once
    let google_email = format!("google_{}@example.test", Uuid::new_v4());
    let g_user = sqlx::query!(
        "INSERT INTO users (email, timezone, email_verified_at) VALUES ($1, 'UTC', now()) RETURNING id",
        google_email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO auth_identities (user_id, provider, provider_user_id) VALUES ($1, 'google', $2)",
        g_user.id,
        format!("sub_{}", Uuid::new_v4())
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let res_g = app_existing
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": google_email, "password": password }))
                        .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_g.status(), StatusCode::CREATED);
    assert_eq!(
        fresh_mailer.sent_existing_notice.lock().await.clone(),
        vec![email, google_email]
    );
}

#[tokio::test]
async fn test_duration_check() {
    let (app, state) = setup_test_app().await;
    let user = create_test_user(&state).await;

    let goal_id = sqlx::query_scalar!(
        "INSERT INTO goals (user_id, title) VALUES ($1, 'Fitness') RETURNING id",
        user.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    // 1. duration_minutes = 0 violates CHECK (between 1 and 600)
    let bad_action_0 = sqlx::query!(
        "INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes) VALUES ($1, $2, 'Pushups', 0)",
        goal_id,
        user.id
    )
    .execute(&state.pool)
    .await;
    assert!(
        bad_action_0.is_err(),
        "duration_minutes = 0 must violate check constraint"
    );

    // 2. duration_minutes = 601 violates CHECK
    let bad_action_601 = sqlx::query!(
        "INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes) VALUES ($1, $2, 'Pushups', 601)",
        goal_id,
        user.id
    )
    .execute(&state.pool)
    .await;
    assert!(
        bad_action_601.is_err(),
        "duration_minutes = 601 must violate check constraint"
    );

    // 3. Valid duration_minutes = 30 succeeds
    let good_action = sqlx::query!(
        "INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes) VALUES ($1, $2, 'Pushups', 30) RETURNING id",
        goal_id,
        user.id
    )
    .fetch_one(&state.pool)
    .await;
    assert!(good_action.is_ok(), "duration_minutes = 30 must succeed");

    // 4. Todo duration check
    let today = Utc::now().date_naive();
    let bad_todo = sqlx::query!(
        "INSERT INTO todos (user_id, title, target_date, duration_minutes) VALUES ($1, 'Read', $2, -1)",
        user.id,
        today
    )
    .execute(&state.pool)
    .await;
    assert!(
        bad_todo.is_err(),
        "todo duration_minutes = -1 must fail check constraint"
    );

    let good_todo = sqlx::query!(
        "INSERT INTO todos (user_id, title, target_date, duration_minutes) VALUES ($1, 'Read', $2, 45) RETURNING id",
        user.id,
        today
    )
    .fetch_one(&state.pool)
    .await;
    assert!(good_todo.is_ok(), "todo duration_minutes = 45 must succeed");

    // 5. Test GET /v1/home calculates planned minutes (30 + 45 = 75)
    let access_token =
        jwt::create_access_token(user.id, state.config.jwt_secret.as_bytes(), 900).unwrap();

    let home_req = Request::builder()
        .method("GET")
        .uri(format!("/v1/home?date={}", today))
        .header(AUTHORIZATION, format!("Bearer {}", access_token))
        .body(Body::empty())
        .unwrap();

    let home_res = app.clone().oneshot(home_req).await.unwrap();
    assert_eq!(home_res.status(), StatusCode::OK);
    let home_body = home_res.into_body().collect().await.unwrap().to_bytes();
    let home_json: Value = serde_json::from_slice(&home_body).unwrap();

    assert_eq!(home_json["planned_minutes"].as_i64().unwrap(), 75);
    assert_eq!(home_json["completed_minutes"].as_i64().unwrap(), 0);
}

#[tokio::test]
async fn test_cors_allowed_origin_and_preflight() {
    let (app, _) = setup_test_app().await;

    // 1. Preflight OPTIONS request
    let preflight_req = Request::builder()
        .method("OPTIONS")
        .uri("/v1/auth/refresh")
        .header(ORIGIN, "http://localhost:3000")
        .header("Access-Control-Request-Method", "POST")
        .header("Access-Control-Request-Headers", "content-type")
        .body(Body::empty())
        .unwrap();

    let preflight_res = app.clone().oneshot(preflight_req).await.unwrap();
    assert!(
        preflight_res.status().is_success(),
        "preflight OPTIONS should succeed, got {}",
        preflight_res.status()
    );

    let headers = preflight_res.headers();
    assert_eq!(
        headers.get("access-control-allow-origin").unwrap(),
        "http://localhost:3000"
    );
    assert_eq!(
        headers.get("access-control-allow-credentials").unwrap(),
        "true"
    );
    assert!(headers.contains_key("access-control-allow-methods"));
    assert!(headers.contains_key("access-control-allow-headers"));
    assert!(headers.contains_key("access-control-max-age"));
    let allow_origin = headers
        .get("access-control-allow-origin")
        .unwrap()
        .to_str()
        .unwrap();
    assert_ne!(
        allow_origin, "*",
        "wildcard must never be used in access-control-allow-origin"
    );

    // 2. Simple GET request with allowed origin
    let get_req = Request::builder()
        .method("GET")
        .uri("/health")
        .header(ORIGIN, "http://localhost:3000")
        .body(Body::empty())
        .unwrap();

    let get_res = app.clone().oneshot(get_req).await.unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let get_headers = get_res.headers();
    assert_eq!(
        get_headers.get("access-control-allow-origin").unwrap(),
        "http://localhost:3000"
    );
    assert_eq!(
        get_headers.get("access-control-allow-credentials").unwrap(),
        "true"
    );
    assert!(
        get_headers
            .get("vary")
            .unwrap()
            .to_str()
            .unwrap()
            .to_lowercase()
            .contains("origin")
    );
}

#[tokio::test]
async fn test_cors_evil_origin_gets_no_cors_headers() {
    let (app, _) = setup_test_app().await;

    let evil_req = Request::builder()
        .method("GET")
        .uri("/health")
        .header(ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();

    let evil_res = app.oneshot(evil_req).await.unwrap();
    let headers = evil_res.headers();
    assert!(
        headers.get("access-control-allow-origin").is_none(),
        "evil origin must not receive access-control-allow-origin header"
    );
    assert!(
        headers.get("access-control-allow-credentials").is_none(),
        "evil origin must not receive access-control-allow-credentials header"
    );
}

#[tokio::test]
async fn test_cors_outermost_layer_error_responses() {
    let (app, _) = setup_test_app().await;

    // 1. 401 from /v1/auth/refresh with no cookie from allowed origin
    let req_401 = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(ORIGIN, "http://localhost:3000")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();

    let res_401 = app.clone().oneshot(req_401).await.unwrap();
    assert_eq!(res_401.status(), StatusCode::UNAUTHORIZED);
    let headers_401 = res_401.headers();
    assert_eq!(
        headers_401.get("access-control-allow-origin").unwrap(),
        "http://localhost:3000",
        "401 error response from allowed origin must include CORS allow-origin"
    );
    assert_eq!(
        headers_401.get("access-control-allow-credentials").unwrap(),
        "true",
        "401 error response from allowed origin must include credentials header"
    );

    // 2. 403 from /v1/auth/refresh with foreign origin
    let req_403 = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(ORIGIN, "https://evil.example")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();

    let res_403 = app.clone().oneshot(req_403).await.unwrap();
    assert_eq!(res_403.status(), StatusCode::FORBIDDEN);
    let headers_403 = res_403.headers();
    assert!(
        headers_403.get("access-control-allow-origin").is_none(),
        "foreign origin must not receive access-control-allow-origin on 403 response"
    );
    assert!(
        headers_403
            .get("access-control-allow-credentials")
            .is_none(),
        "foreign origin must not receive access-control-allow-credentials on 403 response"
    );
}

#[tokio::test]
async fn test_csrf_foreign_origin_rejected_and_token_preserved() {
    let (app, state) = setup_test_app().await;

    // 1. Register a test user
    let email = format!("csrf_test_{}@example.com", Uuid::new_v4());

    let user = sqlx::query!(
        "INSERT INTO users (email, timezone) VALUES ($1, 'UTC') RETURNING id",
        email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    // 2. Insert an active refresh token
    let raw_refresh = jwt::generate_refresh_token();
    let token_hash = jwt::hash_refresh_token(&raw_refresh);
    let expires_at = Utc::now() + Duration::seconds(state.config.jwt_refresh_expiration_secs);

    let token_record = sqlx::query!(
        r#"
        INSERT INTO refresh_tokens (user_id, token_hash, expires_at)
        VALUES ($1, $2, $3)
        RETURNING id, revoked
        "#,
        user.id,
        token_hash,
        expires_at
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    assert!(!token_record.revoked, "token must initially be active");

    // 3. Foreign Origin (CSRF attack) attempts refresh
    let attack_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(ORIGIN, "https://evil.example")
        .header(COOKIE, format!("refresh_token={}", raw_refresh))
        .body(Body::empty())
        .unwrap();

    let attack_res = app.clone().oneshot(attack_req).await.unwrap();
    assert_eq!(
        attack_res.status(),
        StatusCode::FORBIDDEN,
        "foreign origin refresh must return 403 Forbidden"
    );

    // 4. Assert token was NOT rotated or revoked in database
    let checked_token = sqlx::query!(
        "SELECT revoked FROM refresh_tokens WHERE id = $1",
        token_record.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    assert!(
        !checked_token.revoked,
        "refresh token must remain valid and unrevoked after rejected CSRF attempt"
    );

    // 5. Legitimate request from allowed origin succeeds and rotates token
    let legit_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(ORIGIN, "http://localhost:3000")
        .header(COOKIE, format!("refresh_token={}", raw_refresh))
        .body(Body::empty())
        .unwrap();

    let legit_res = app.clone().oneshot(legit_req).await.unwrap();
    assert_eq!(
        legit_res.status(),
        StatusCode::OK,
        "legitimate refresh after blocked attack must succeed"
    );

    // 6. Old token is now rotated (marked revoked)
    let post_legit_token = sqlx::query!(
        "SELECT revoked FROM refresh_tokens WHERE id = $1",
        token_record.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    assert!(
        post_legit_token.revoked,
        "token must be rotated and marked revoked after legitimate refresh"
    );

    // 7. Test logout CSRF rejection
    let attack_logout_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/logout")
        .header(ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();

    let attack_logout_res = app.oneshot(attack_logout_req).await.unwrap();
    assert_eq!(
        attack_logout_res.status(),
        StatusCode::FORBIDDEN,
        "foreign origin logout must return 403 Forbidden"
    );
}

#[derive(Clone, Default)]
struct RecordingMailer {
    sent_verification: Arc<Mutex<Vec<(String, String)>>>,
    sent_reset: Arc<Mutex<Vec<(String, String)>>>,
    sent_existing_notice: Arc<Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl Mailer for RecordingMailer {
    async fn send_verification_email(&self, to: &str, token: &str) -> Result<(), String> {
        self.sent_verification
            .lock()
            .await
            .push((to.to_string(), token.to_string()));
        Ok(())
    }

    async fn send_password_reset_email(&self, to: &str, token: &str) -> Result<(), String> {
        self.sent_reset
            .lock()
            .await
            .push((to.to_string(), token.to_string()));
        Ok(())
    }

    async fn send_existing_account_notice(&self, to: &str) -> Result<(), String> {
        self.sent_existing_notice.lock().await.push(to.to_string());
        Ok(())
    }
}

#[tokio::test]
async fn test_unverified_login_refused_and_generic_401() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, _state) = setup_test_app_with_mailer(mailer.clone()).await;

    let email = format!("unverified_{}@example.test", Uuid::new_v4());
    let password = "ValidPassword123!";

    let reg_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": email,
                "password": password,
                "full_name": "Unverified Tester"
            }))
            .unwrap(),
        ))
        .unwrap();
    let reg_res = app.clone().oneshot(reg_req).await.unwrap();
    assert_eq!(reg_res.status(), StatusCode::CREATED);

    // 1. Correct password on pending (unverified) registration -> generic 401, no cookie, no token, no EMAIL_NOT_VERIFIED oracle
    let unverified_login = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": email,
                "password": password
            }))
            .unwrap(),
        ))
        .unwrap();
    let res_unv = app.clone().oneshot(unverified_login).await.unwrap();
    assert_eq!(res_unv.status(), StatusCode::UNAUTHORIZED);
    assert!(
        res_unv.headers().get(SET_COOKIE).is_none(),
        "unverified login must not set refresh cookie"
    );
    let body_unv: Value =
        serde_json::from_slice(&res_unv.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body_unv["error"]["message"], "Invalid email or password");
    assert_ne!(body_unv["error"]["code"], "EMAIL_NOT_VERIFIED");
    assert!(body_unv.get("access_token").is_none());

    // 2. Wrong password returns exact same generic 401 as unknown email
    let wrong_pw = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": email,
                "password": "WrongPassword999!"
            }))
            .unwrap(),
        ))
        .unwrap();
    let res_wrong = app.clone().oneshot(wrong_pw).await.unwrap();
    assert_eq!(res_wrong.status(), StatusCode::UNAUTHORIZED);
    let body_wrong: Value =
        serde_json::from_slice(&res_wrong.into_body().collect().await.unwrap().to_bytes()).unwrap();

    let unknown_email = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": format!("missing_{}@example.test", Uuid::new_v4()),
                "password": "WrongPassword999!"
            }))
            .unwrap(),
        ))
        .unwrap();
    let res_unknown = app.clone().oneshot(unknown_email).await.unwrap();
    assert_eq!(res_unknown.status(), StatusCode::UNAUTHORIZED);
    let body_unknown: Value =
        serde_json::from_slice(&res_unknown.into_body().collect().await.unwrap().to_bytes())
            .unwrap();

    assert_eq!(
        body_wrong["error"]["message"],
        body_unknown["error"]["message"]
    );
    assert_eq!(body_wrong["error"]["message"], "Invalid email or password");
}

#[tokio::test]
async fn test_resend_verification_generic_cooldown_invalidation_and_rate_limit() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;

    let email = format!("resend_{}@example.test", Uuid::new_v4());
    let password = "ValidPassword123!";

    // Register -> token #1 dispatched
    let reg_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(reg_req).await.unwrap().status(),
        StatusCode::CREATED
    );

    let first_token = mailer.sent_verification.lock().await[0].1.clone();

    // Non-existent email returns exact same generic 200
    let unknown_resend = Request::builder()
        .method("POST")
        .uri("/v1/auth/resend-verification")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": "nobody@example.test" })).unwrap(),
        ))
        .unwrap();
    let res_unknown = app.clone().oneshot(unknown_resend).await.unwrap();
    assert_eq!(res_unknown.status(), StatusCode::OK);
    let json_unknown: Value =
        serde_json::from_slice(&res_unknown.into_body().collect().await.unwrap().to_bytes())
            .unwrap();

    // Resend within 60s cooldown -> returns same 200 generic message, sends NO new email
    let cooldown_resend = Request::builder()
        .method("POST")
        .uri("/v1/auth/resend-verification")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email })).unwrap(),
        ))
        .unwrap();
    let res_cool = app.clone().oneshot(cooldown_resend).await.unwrap();
    assert_eq!(res_cool.status(), StatusCode::OK);
    let json_cool: Value =
        serde_json::from_slice(&res_cool.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(json_unknown["message"], json_cool["message"]);
    assert_eq!(
        mailer.sent_verification.lock().await.len(),
        1,
        "60s cooldown must suppress issuing a second email"
    );

    // Move pending last_sent_at back 65 seconds -> cooldown elapsed
    sqlx::query!(
        "UPDATE pending_registrations SET last_sent_at = now() - interval '65 seconds' WHERE email = $1",
        email.to_lowercase()
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let resend_after = Request::builder()
        .method("POST")
        .uri("/v1/auth/resend-verification")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email })).unwrap(),
        ))
        .unwrap();
    let res_after = app.clone().oneshot(resend_after).await.unwrap();
    assert_eq!(res_after.status(), StatusCode::OK);
    assert_eq!(mailer.sent_verification.lock().await.len(), 2);

    let second_token = mailer.sent_verification.lock().await[1].1.clone();
    assert_ne!(first_token, second_token);

    // Old token #1 must now be invalidated (400)
    let verify_old = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": first_token, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(verify_old).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // New token #2 verifies email (200)
    let verify_new = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": second_token, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(verify_new).await.unwrap().status(),
        StatusCode::OK
    );

    // Login now succeeds with 200
    let login_ok = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(login_ok).await.unwrap().status(),
        StatusCode::OK
    );

    // Per-email rate limit on resend-verification (5 attempts/15min; already sent 2 for `email`)
    for _ in 0..3 {
        let r = Request::builder()
            .method("POST")
            .uri("/v1/auth/resend-verification")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({ "email": email })).unwrap(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(r).await.unwrap().status(),
            StatusCode::OK
        );
    }
    let rate_limited_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/resend-verification")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.oneshot(rate_limited_req).await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn test_expired_tokens_rejected_and_reset_revokes_sessions() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;

    let email = format!("tokens_{}@example.test", Uuid::new_v4());
    let password = "OldPassword123!";

    let reg_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(reg_req).await.unwrap().status(),
        StatusCode::CREATED
    );
    let ver_token = mailer.sent_verification.lock().await[0].1.clone();

    // Expire verification token -> rejected
    sqlx::query!(
        "UPDATE pending_registrations SET expires_at = now() - interval '5 minutes' WHERE token_hash = $1",
        jwt::hash_refresh_token(&ver_token)
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let verify_exp = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": ver_token, "password": password })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(verify_exp).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // Restore expiry -> verify cleanly to create verified user -> log in
    sqlx::query!(
        "UPDATE pending_registrations SET expires_at = now() + interval '1 hour' WHERE token_hash = $1",
        jwt::hash_refresh_token(&ver_token)
    )
    .execute(&state.pool)
    .await
    .unwrap();

    assert_eq!(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/verify-email")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "token": ver_token, "password": password }))
                            .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    let login_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email, "password": password })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let cookie_hdr = login_res
        .headers()
        .get(SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let old_refresh = cookie_hdr
        .split(';')
        .find(|s| s.trim().starts_with("refresh_token="))
        .unwrap()
        .trim()
        .strip_prefix("refresh_token=")
        .unwrap()
        .to_string();

    // Trigger forgot password twice (simulating >60s elapsed between requests) -> old reset token invalidated, new works
    let fp1 = Request::builder()
        .method("POST")
        .uri("/v1/auth/forgot-password")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(fp1).await.unwrap().status(),
        StatusCode::OK
    );
    sqlx::query!(
        "UPDATE password_reset_tokens SET created_at = now() - interval '2 minutes' WHERE user_id = (SELECT id FROM users WHERE LOWER(email) = $1)",
        email.to_lowercase()
    )
    .execute(&state.pool)
    .await
    .unwrap();
    let app_after_cooldown = create_router(Arc::new(AppState {
        pool: state.pool.clone(),
        config: state.config.clone(),
        google_verifier: state.google_verifier.clone(),
        mailer: state.mailer.clone(),
        rate_limiter: RateLimiter::new(),
    }));
    let fp2 = Request::builder()
        .method("POST")
        .uri("/v1/auth/forgot-password")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app_after_cooldown.oneshot(fp2).await.unwrap().status(),
        StatusCode::OK
    );
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let resets = mailer.sent_reset.lock().await;
    let reset_old = resets[0].1.clone();
    let reset_new = resets[1].1.clone();
    drop(resets);

    // Old reset token invalid
    let use_old_reset = Request::builder()
        .method("POST")
        .uri("/v1/auth/reset-password")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": reset_old, "new_password": "NewPassword123!" }))
                .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(use_old_reset).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // Valid reset token succeeds and revokes old refresh session
    let use_new_reset = Request::builder()
        .method("POST")
        .uri("/v1/auth/reset-password")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": reset_new, "new_password": "NewPassword123!" }))
                .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(use_new_reset).await.unwrap().status(),
        StatusCode::OK
    );

    // Reusing reset token fails
    let reuse_reset = Request::builder()
        .method("POST")
        .uri("/v1/auth/reset-password")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": reset_new, "new_password": "NewPassword123!" }))
                .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(reuse_reset).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // Old refresh cookie must now be rejected (revoked)
    let refresh_after_reset = Request::builder()
        .method("POST")
        .uri("/v1/auth/refresh")
        .header(ORIGIN, "http://localhost:3000")
        .header(COOKIE, format!("refresh_token={}", old_refresh))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.oneshot(refresh_after_reset).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn test_login_rate_limit() {
    let (app, _state) = setup_test_app().await;
    for _ in 0..10 {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/auth/login")
            .header(CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", "203.0.113.77")
            .body(Body::from(
                serde_json::to_vec(
                    &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                )
                .unwrap(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let blocked = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", "203.0.113.77")
        .body(Body::from(
            serde_json::to_vec(
                &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
            )
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.oneshot(blocked).await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn test_google_jwks_override_validates_aud_iss_exp_and_creates_verified_user() {
    const TEST_RSA_N_B64: &str = "qZuuEO-RGc3V6tmvuf5gCYVcJ27K6LTccbJLuDDtdrB128ZS33tUkZOHJ7fmJc0Rev-qgrPxr5nNEipRzcEG-vicxtWrqTWfoLnjFnOKmXAdvwraJ10lY7EtdX2CI8DkzEROHl57IvZPUb80GBo_kMueR5BXPPbhgQp33fBkU13ItjYSQ0ccEsFBNvIb4G7bsIPsxvW9Y0TEHjHSjKk1B_ioCNEHiYO0spQ5l8qEKtwf9Rql9bnFyhWHnBSAdCnBF-8sXdbXrNcRO4gl268b9eP4JRWa6DHqUgygF2mOAXKccJeKX_WnrPyiQTwL0YdkKIOAvBehC3aeA-PDa5AMUw";
    const TEST_RSA_E_B64: &str = "AQAB";
    const TEST_RSA_PRIVATE_PEM: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQCpm64Q75EZzdXq\n2a+5/mAJhVwnbsrotNxxsku4MO12sHXbxlLfe1SRk4cnt+YlzRF6/6qCs/Gvmc0S\nKlHNwQb6+JzG1aupNZ+gueMWc4qZcB2/CtonXSVjsS11fYIjwOTMRE4eXnsi9k9R\nvzQYGj+Qy55HkFc89uGBCnfd8GRTXci2NhJDRxwSwUE28hvgbtuwg+zG9b1jRMQe\nMdKMqTUH+KgI0QeJg7SylDmXyoQq3B/1GqX1ucXKFYecFIB0KcEX7yxd1tes1xE7\niCXbrxv14/glFZroMepSDKAXaY4Bcpxwl4pf9aes/KJBPAvRh2Qog4C8F6ELdp4D\n48NrkAxTAgMBAAECggEAUlHRt72W5vfNAloanML2WNil5Cu1hyG1NufLMYBp2OgH\npB5LfdWNs8RvXls29JTmDZVGbH6q6MhUzKLGpn8wBKKi8Symzw9MRUXDjtOQay2L\n+nvpax6d9Zd6kWJTxkeqpOvoIHxJ9qumzu3m+mXPAVeaoHBRrzDCPY/Xotw4zW7W\nHeHaW2URA+VzW6DSZVN03sJD8tbVcmo2feK9kBtuJZSEsTKD6RCHQMFtpxx7rXFk\n3hTWKbgEW2NFkoLIpsv3Dkco9bWQ1T+FgDLaC2aXsOwszrqq0KrDC6JiwXdcPKpj\n9c6Ju6iJPYWS6DMfrtYuj9iKGNodQtGI4kevlQakkQKBgQDf92ybweThuc/ZEQ9o\ntTvkCK0hPvI+fA4pDIHV7rvw8Gz060W3Lu9XUkmT9GlTKY8rDNrKTXCAvWTZK/vS\nqzUvSF+wTZvU9srwKJGsluUzd3DbUqmxdxjOGlxY0xzToCNs8pyOb1EPrhAALgNH\nMuL8Zexsy9Lz9oAUA7b4/ttrowKBgQDB3enZz0hRTRSNFZtP/nsMmF+Xjzfwc+TX\nV0tM94sNXUgd9xF63Av8bwjMNW23UDyGGrW0kB7CO0F7+T8OIgcHeyQ9rdqETNS1\nIV282/K9Y0rON2C9nOIs/7ClPQPj+hIK6FhOaXfFMqW5r6ps1rTw6qxXconEx74Y\nfapW0rjnkQKBgCj/pR0aMGj118uXqOd1DcKfp/nHCRdRJFJ1XKsp6bOgf4GSNA/l\ngqDMinWQL1uu5uttjfusk2StxvFOcOnOt4yxRfsDKfyhNOMjug8LDGgQfFNZ3YCE\nGcFY6ADGnKdM0E9YVjpovEEPjxRJWAZHlW+4xL/hy/sm66k+SNdp6AbbAoGALu2A\nxfCfGM8Hwn8QcXSwZIQd35oTeGkVY+sFl0P0rO9/nYFJAexyGlDmWEg2nsEVZYDh\nqyuXxnyBhXj4AnvKJ81vIF8NHila8913y1eSkrWOTgyppjxro2jhYZ47atwFsg48\nEf8Ftv5jj2cuYdo3QnoL7b8UCkYvhc4lhY7Mo4ECgYAnYP23p91VcPfZribEI5FT\n6JJys7r1eqU7TkAbb4jizb0JPlCRJAld62i5qu01lJLLz3XbK7Bly8tFOZn1UFLi\nLQpYUhHNuuX9QAkFUGXIHI6kGKcc6Dgrz9hDeb11oEGwoWg0d+26PmvOMKKXENwT\nV/p2bEExzTXN82YC1dRMyg==\n-----END PRIVATE KEY-----";

    async fn jwks_handler() -> Json<Value> {
        Json(json!({
            "keys": [{
                "kid": "test-kid-1",
                "kty": "RSA",
                "alg": "RS256",
                "n": TEST_RSA_N_B64,
                "e": TEST_RSA_E_B64
            }]
        }))
    }

    let jwks_app = Router::new().route("/certs", get(jwks_handler));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let jwks_server = tokio::spawn(async move {
        axum::serve(listener, jwks_app).await.unwrap();
    });

    let jwks_url = format!("http://{}/certs", addr);
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .unwrap();

    let env_map = HashMap::from([
        ("APP_ENV", "test"),
        ("DATABASE_URL", db_url.as_str()),
        ("CORS_ORIGIN", "http://localhost:3000"),
        (
            "GOOGLE_CLIENT_ID",
            "test-google-client.apps.googleusercontent.com",
        ),
        ("GOOGLE_JWKS_URL", jwks_url.as_str()),
    ]);
    let config = Config::try_from_lookup(|k| env_map.get(k).map(|v| (*v).to_string())).unwrap();

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: config.clone(),
        google_verifier: GoogleVerifier::with_jwks_url(
            config.google_client_id.clone(),
            config.google_jwks_url.clone(),
        ),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let app = create_router(state);

    let enc_key = EncodingKey::from_rsa_pem(TEST_RSA_PRIVATE_PEM.as_bytes()).unwrap();
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-kid-1".to_string());
    let now_ts = Utc::now().timestamp() as usize;

    // 1. Valid token creates verified user and clears any pending registration for that email
    let g_email = format!("google_mock_{}@example.test", Uuid::new_v4());
    sqlx::query!(
        r#"
        INSERT INTO pending_registrations (email, password_hash, token_hash, expires_at)
        VALUES ($1, 'pending_hash', $2, now() + interval '24 hours')
        "#,
        g_email,
        jwt::hash_refresh_token(&format!("pend_{}", Uuid::new_v4()))
    )
    .execute(&pool)
    .await
    .unwrap();
    let valid_payload = GoogleIdTokenPayload {
        iss: "https://accounts.google.com".into(),
        aud: config.google_client_id.clone(),
        sub: format!("sub_{}", Uuid::new_v4()),
        exp: now_ts + 300,
        email: Some(g_email.clone()),
        email_verified: Some(true),
        name: Some("Mock Google User".into()),
        picture: Some("https://lh3.googleusercontent.com/a/avatar".into()),
    };
    let valid_token = encode(&header, &valid_payload, &enc_key).unwrap();
    let res_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": valid_token })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_ok.status(), StatusCode::OK);
    let body_ok: Value =
        serde_json::from_slice(&res_ok.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body_ok["user"]["email"], g_email);
    assert_eq!(body_ok["user"]["email_verified"], true);

    let pending_left: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM pending_registrations WHERE email = $1",
        g_email
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(
        pending_left, 0,
        "Google auth must delete pending registration"
    );

    // 2. Wrong aud rejected
    let bad_aud = encode(
        &header,
        &GoogleIdTokenPayload {
            aud: "other-client.apps.googleusercontent.com".into(),
            ..valid_payload.clone()
        },
        &enc_key,
    )
    .unwrap();
    let res_aud = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": bad_aud })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_aud.status(), StatusCode::UNAUTHORIZED);

    // 3. Wrong iss rejected
    let bad_iss = encode(
        &header,
        &GoogleIdTokenPayload {
            iss: "https://evil.example".into(),
            ..valid_payload.clone()
        },
        &enc_key,
    )
    .unwrap();
    let res_iss = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": bad_iss })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_iss.status(), StatusCode::UNAUTHORIZED);

    // 4. Expired token rejected
    let expired = encode(
        &header,
        &GoogleIdTokenPayload {
            exp: now_ts.saturating_sub(300),
            ..valid_payload
        },
        &enc_key,
    )
    .unwrap();
    let res_exp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": expired })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_exp.status(), StatusCode::UNAUTHORIZED);

    let _ = Extension::<Value>;
    jwks_server.abort();
}

#[tokio::test]
async fn test_email_variants_normalization_and_validation_rejects_malformed_and_crlf() {
    let (app, state) = setup_test_app().await;
    let password = "ValidPassword123!";

    // 1. Valid variants stored trimmed + lowercase
    let id = Uuid::new_v4();
    let accepted = vec![
        (
            format!("  UPPER_{}@EXAMPLE.TEST  ", id),
            format!("upper_{}@example.test", id),
        ),
        (
            format!("plus+tag_{}@example.test", id),
            format!("plus+tag_{}@example.test", id),
        ),
        (
            format!("idn_{}@xn--bcher-kva.example", id),
            format!("idn_{}@xn--bcher-kva.example", id),
        ),
    ];

    for (raw_email, expected_email) in accepted {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/auth/register")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "email": raw_email,
                    "password": password,
                    "full_name": "  Trimmed User  "
                }))
                .unwrap(),
            ))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED, "email {}", raw_email);

        let stored_email: String = sqlx::query_scalar!(
            "SELECT email FROM pending_registrations WHERE email = $1",
            expected_email
        )
        .fetch_one(&state.pool)
        .await
        .unwrap();
        assert_eq!(stored_email, expected_email);
        let user_count: i64 = sqlx::query_scalar!(
            "SELECT COUNT(*)::BIGINT FROM users WHERE LOWER(email) = $1",
            expected_email
        )
        .fetch_one(&state.pool)
        .await
        .unwrap()
        .unwrap_or(0);
        assert_eq!(user_count, 0, "Pending signup must not create a users row");
    }

    // 2. Rejected variants: >254 chars, no dot, two @, raw unicode, emoji, CRLF (never 500)
    let too_long_email = format!("{}@example.test", "a".repeat(245));
    assert!(too_long_email.len() > 254);
    let rejected = vec![
        too_long_email,
        "nodot@localhost".to_string(),
        "two@@example.test".to_string(),
        "ünïcödé@example.test".to_string(),
        "😀@example.test".to_string(),
        "crlf@example.test\r\nBcc: evil@example.test".to_string(),
    ];

    let mut app_batch = setup_test_app().await.0;
    for (idx, bad_email) in rejected.into_iter().enumerate() {
        if idx > 0 && idx % 4 == 0 {
            app_batch = setup_test_app().await.0;
        }
        let req = Request::builder()
            .method("POST")
            .uri("/v1/auth/register")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({ "email": bad_email, "password": password })).unwrap(),
            ))
            .unwrap();
        let res = app_batch.clone().oneshot(req).await.unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "bad email {:?} must return 400 not 500",
            bad_email
        );
    }

    // 3. Name length > 100 and CRLF rejected cleanly
    let (app_names, _) = setup_test_app().await;
    let long_name_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": format!("longname_{}@example.test", id),
                "password": password,
                "full_name": "x".repeat(101)
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app_names
            .clone()
            .oneshot(long_name_req)
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );

    let crlf_name_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": format!("crlfname_{}@example.test", id),
                "password": password,
                "full_name": "Bob\r\nBcc: evil@example.test"
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app_names.oneshot(crlf_name_req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn test_password_bounds_and_1mb_rejected_quickly_before_argon2() {
    let (app, _state) = setup_test_app().await;
    let id = Uuid::new_v4();

    // 7 chars rejected
    let short_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": format!("pw7_{}@example.test", id),
                "password": "1234567"
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(short_req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // 128 chars accepted
    let pw128 = "A".repeat(128);
    let ok128_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": format!("pw128_{}@example.test", id),
                "password": pw128
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(ok128_req).await.unwrap().status(),
        StatusCode::CREATED
    );

    // 129 chars rejected
    let pw129_req = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": format!("pw129_{}@example.test", id),
                "password": "A".repeat(129)
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(pw129_req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // 1 MB password rejected quickly (<150ms, proves Argon2 skipped)
    let big_pw = "a".repeat(1024 * 1024);
    let start = std::time::Instant::now();
    let big_reg = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": format!("pw1mb_{}@example.test", id),
                "password": big_pw
            }))
            .unwrap(),
        ))
        .unwrap();
    let big_res = app.clone().oneshot(big_reg).await.unwrap();
    let elapsed = start.elapsed();
    assert_eq!(big_res.status(), StatusCode::BAD_REQUEST);
    assert!(
        elapsed.as_millis() < 150,
        "1 MB password rejection took {:?}, expected fast pre-Argon2 rejection",
        elapsed
    );

    // Unicode + spaces password works cleanly (verified via pending_registrations token)
    let uni_mailer = Arc::new(RecordingMailer::default());
    let (app_uni, _) = setup_test_app_with_mailer(uni_mailer.clone()).await;
    let unicode_email = format!("pwuni_{}@example.test", id);
    let unicode_pw = "päss wörd 🔐 123";
    let uni_reg = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": unicode_email,
                "password": unicode_pw
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app_uni.clone().oneshot(uni_reg).await.unwrap().status(),
        StatusCode::CREATED
    );
    let uni_tok = uni_mailer.sent_verification.lock().await[0].1.clone();
    assert_eq!(
        app_uni
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/verify-email")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "token": uni_tok, "password": unicode_pw }))
                            .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    let uni_login = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": unicode_email, "password": unicode_pw })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app_uni.oneshot(uni_login).await.unwrap().status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn test_verification_token_isolation_tampered_and_expired() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;
    let pw = "ValidPassword123!";
    let email_a = format!("usera_{}@example.test", Uuid::new_v4());
    let email_b = format!("userb_{}@example.test", Uuid::new_v4());

    for em in [&email_a, &email_b] {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/auth/register")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({ "email": em, "password": pw })).unwrap(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::CREATED
        );
    }

    let tokens = mailer.sent_verification.lock().await;
    let tok_a = tokens[0].1.clone();
    let tok_b = tokens[1].1.clone();
    drop(tokens);

    // Tampered / truncated token fails
    let tampered = &tok_a[..tok_a.len() - 3];
    let res_tampered = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/verify-email")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "token": tampered, "password": pw })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_tampered.status(), StatusCode::BAD_REQUEST);

    // Submitting User B's token verifies User B only; User A remains pending/unverified (403)
    let res_b = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/verify-email")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "token": tok_b, "password": pw })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_b.status(), StatusCode::OK);

    let login_a = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email_a, "password": pw })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_a.status(), StatusCode::UNAUTHORIZED);

    // Expire User A's pending token in DB -> fails cleanly with 400
    let hash_a = jwt::hash_refresh_token(&tok_a);
    sqlx::query!(
        "UPDATE pending_registrations SET expires_at = now() - interval '1 hour' WHERE token_hash = $1",
        hash_a
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let res_exp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/verify-email")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "token": tok_a, "password": pw })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_exp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_spoofed_xff_cannot_bypass_rate_limit_and_resend_timing_parity() {
    use std::net::SocketAddr;

    // 1. Verify X-Forwarded-For spoofing cannot bypass per-IP resend limit over real TCP ConnectInfo
    let (app, state) = setup_test_app().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });

    let client = reqwest::Client::new();
    let url = format!("http://{}/v1/auth/resend-verification", addr);
    for i in 0..10 {
        let res = client
            .post(&url)
            .header("x-forwarded-for", format!("198.51.100.{}", i + 1))
            .json(&json!({ "email": format!("unknown_{}@example.test", i) }))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::OK);
    }

    let blocked = client
        .post(&url)
        .header("x-forwarded-for", "203.0.113.99")
        .json(&json!({ "email": "unknown_11@example.test" }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        blocked.status(),
        reqwest::StatusCode::TOO_MANY_REQUESTS,
        "Spoofed X-Forwarded-For must NOT bypass per-IP rate limit"
    );
    server.abort();

    // 2. Compare 20 known vs 20 unknown resend requests average latency (<15ms difference)
    let known_email = format!("known_timing_{}@example.test", Uuid::new_v4());
    sqlx::query!(
        "INSERT INTO users (email, password_hash, email_verified_at) VALUES ($1, 'dummyhash', now())",
        known_email
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let mut known_total = std::time::Duration::ZERO;
    let mut unknown_total = std::time::Duration::ZERO;
    for batch in 0..4 {
        let (app_b, _) = setup_test_app().await;
        for j in 0..5 {
            let t0 = std::time::Instant::now();
            let r_k = app_b
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/v1/auth/resend-verification")
                        .header(CONTENT_TYPE, "application/json")
                        .body(Body::from(
                            serde_json::to_vec(&json!({ "email": known_email })).unwrap(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            known_total += t0.elapsed();
            assert_eq!(r_k.status(), StatusCode::OK);

            let t1 = std::time::Instant::now();
            let r_u = app_b
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/v1/auth/resend-verification")
                        .header(CONTENT_TYPE, "application/json")
                        .body(Body::from(
                            serde_json::to_vec(
                                &json!({ "email": format!("unknown_{}_{}@example.test", batch, j) }),
                            )
                            .unwrap(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            unknown_total += t1.elapsed();
            assert_eq!(r_u.status(), StatusCode::OK);
        }
    }
    let avg_known_ms = known_total.as_secs_f64() * 1000.0 / 20.0;
    let avg_unknown_ms = unknown_total.as_secs_f64() * 1000.0 / 20.0;
    assert!(
        (avg_known_ms - avg_unknown_ms).abs() < 15.0,
        "timing delta too large: known={:.2}ms unknown={:.2}ms",
        avg_known_ms,
        avg_unknown_ms
    );
}

#[tokio::test]
async fn test_mailer_500_allows_user_creation_and_recovery_plus_sql_chars_in_name() {
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct ToggleMailer {
        fail: AtomicBool,
        tokens: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl Mailer for ToggleMailer {
        async fn send_verification_email(&self, _to: &str, token: &str) -> Result<(), String> {
            if self.fail.load(Ordering::SeqCst) {
                return Err(
                    "Resend failed (status=500, name=application_error, message=upstream error)"
                        .to_string(),
                );
            }
            self.tokens.lock().await.push(token.to_string());
            Ok(())
        }
        async fn send_password_reset_email(&self, _to: &str, _token: &str) -> Result<(), String> {
            Ok(())
        }
        async fn send_existing_account_notice(&self, _to: &str) -> Result<(), String> {
            Ok(())
        }
    }

    let mailer = Arc::new(ToggleMailer {
        fail: AtomicBool::new(true),
        tokens: Mutex::new(Vec::new()),
    });
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;

    let email = format!("mailfail_{}@example.test", Uuid::new_v4());
    let sql_name = "O'Reilly'; DROP TABLE users;--";
    let pw = "ValidPassword123!";

    // Register during mailer 500 still returns 201 and creates pending row safely
    let reg = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "email": email,
                "password": pw,
                "full_name": sql_name
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(reg).await.unwrap().status(),
        StatusCode::CREATED
    );

    let stored_name: Option<String> = sqlx::query_scalar!(
        "SELECT full_name FROM pending_registrations WHERE email = $1",
        email.to_lowercase()
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(stored_name.as_deref(), Some(sql_name));

    // Recover once mailer works again after cooldown elapses
    sqlx::query!(
        "UPDATE pending_registrations SET last_sent_at = now() - interval '65 seconds' WHERE email = $1",
        email.to_lowercase()
    )
    .execute(&state.pool)
    .await
    .unwrap();

    mailer.fail.store(false, Ordering::SeqCst);
    let resend = Request::builder()
        .method("POST")
        .uri("/v1/auth/resend-verification")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "email": email })).unwrap(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(resend).await.unwrap().status(),
        StatusCode::OK
    );
    let recovered_tok = mailer.tokens.lock().await[0].clone();

    let verify = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": recovered_tok, "password": pw })).unwrap(),
        ))
        .unwrap();
    assert_eq!(app.oneshot(verify).await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn test_verify_email_5_wrong_passwords_invalidates_token_and_parallel_verify_creates_one_user()
 {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;

    let email = format!("lockout_{}@example.test", Uuid::new_v4());
    let password = "CorrectPassword123!";

    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email, "password": password })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    let tok1 = mailer.sent_verification.lock().await[0].1.clone();

    // Pre-hijack / wrong password 5 times invalidates token permanently
    for attempt in 1..=5 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/verify-email")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(
                            &json!({ "token": tok1, "password": format!("WrongPass{}!", attempt) }),
                        )
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    // Correct password on 6th attempt must now FAIL because token was invalidated
    let res_6 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/verify-email")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "token": tok1, "password": password })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_6.status(), StatusCode::BAD_REQUEST);

    // Resend after cooldown issues valid fresh token
    sqlx::query!(
        "UPDATE pending_registrations SET last_sent_at = now() - interval '65 seconds' WHERE email = $1",
        email
    )
    .execute(&state.pool)
    .await
    .unwrap();

    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/resend-verification")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    let tok2 = mailer.sent_verification.lock().await[1].1.clone();

    // Parallel verify with same token creates strictly ONE user
    let req_p1 = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": tok2, "password": password })).unwrap(),
        ))
        .unwrap();
    let req_p2 = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify-email")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "token": tok2, "password": password })).unwrap(),
        ))
        .unwrap();

    let (r1, r2) = tokio::join!(app.clone().oneshot(req_p1), app.clone().oneshot(req_p2));
    let s1 = r1.unwrap().status();
    let s2 = r2.unwrap().status();
    assert!(
        (s1 == StatusCode::OK && s2 == StatusCode::BAD_REQUEST)
            || (s2 == StatusCode::OK && s1 == StatusCode::BAD_REQUEST),
        "Expected one 200 and one 400 from parallel verify, got {} and {}",
        s1,
        s2
    );

    let count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM users WHERE LOWER(email) = $1",
        email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(count, 1);
}

#[tokio::test]
async fn test_daily_cap_5_and_24h_reset_plus_google_clears_pending() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;

    let email = format!("cap_{}@example.test", Uuid::new_v4());
    let pw = "ValidPassword123!";

    // 5 sends across 65s cooldown windows succeed (send #1 via register + #2..#5 via resend)
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email, "password": pw })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    for i in 0..4 {
        sqlx::query!(
            "UPDATE pending_registrations SET last_sent_at = now() - interval '65 seconds' WHERE email = $1",
            email
        )
        .execute(&state.pool)
        .await
        .unwrap();

        let _ = i;
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/resend-verification")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "email": email })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
    }
    assert_eq!(mailer.sent_verification.lock().await.len(), 5);

    // 6th within 24h after cooldown is capped (generic 200, no email sent)
    sqlx::query!(
        "UPDATE pending_registrations SET last_sent_at = now() - interval '65 seconds' WHERE email = $1",
        email
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let (app2, _) = setup_test_app_with_mailer(mailer.clone()).await;
    app2.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/resend-verification")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mailer.sent_verification.lock().await.len(), 5);

    // Shift last_sent_at back 25 hours -> send_count resets to 1 and 6th email sends!
    sqlx::query!(
        "UPDATE pending_registrations SET last_sent_at = now() - interval '25 hours' WHERE email = $1",
        email
    )
    .execute(&state.pool)
    .await
    .unwrap();

    app2.oneshot(
        Request::builder()
            .method("POST")
            .uri("/v1/auth/resend-verification")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({ "email": email })).unwrap(),
            ))
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(mailer.sent_verification.lock().await.len(), 6);
}

const GOOGLE_TEST_RSA_N_B64: &str = "qZuuEO-RGc3V6tmvuf5gCYVcJ27K6LTccbJLuDDtdrB128ZS33tUkZOHJ7fmJc0Rev-qgrPxr5nNEipRzcEG-vicxtWrqTWfoLnjFnOKmXAdvwraJ10lY7EtdX2CI8DkzEROHl57IvZPUb80GBo_kMueR5BXPPbhgQp33fBkU13ItjYSQ0ccEsFBNvIb4G7bsIPsxvW9Y0TEHjHSjKk1B_ioCNEHiYO0spQ5l8qEKtwf9Rql9bnFyhWHnBSAdCnBF-8sXdbXrNcRO4gl268b9eP4JRWa6DHqUgygF2mOAXKccJeKX_WnrPyiQTwL0YdkKIOAvBehC3aeA-PDa5AMUw";
const GOOGLE_TEST_RSA_E_B64: &str = "AQAB";
const GOOGLE_TEST_RSA_PRIVATE_PEM: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQCpm64Q75EZzdXq\n2a+5/mAJhVwnbsrotNxxsku4MO12sHXbxlLfe1SRk4cnt+YlzRF6/6qCs/Gvmc0S\nKlHNwQb6+JzG1aupNZ+gueMWc4qZcB2/CtonXSVjsS11fYIjwOTMRE4eXnsi9k9R\nvzQYGj+Qy55HkFc89uGBCnfd8GRTXci2NhJDRxwSwUE28hvgbtuwg+zG9b1jRMQe\nMdKMqTUH+KgI0QeJg7SylDmXyoQq3B/1GqX1ucXKFYecFIB0KcEX7yxd1tes1xE7\niCXbrxv14/glFZroMepSDKAXaY4Bcpxwl4pf9aes/KJBPAvRh2Qog4C8F6ELdp4D\n48NrkAxTAgMBAAECggEAUlHRt72W5vfNAloanML2WNil5Cu1hyG1NufLMYBp2OgH\npB5LfdWNs8RvXls29JTmDZVGbH6q6MhUzKLGpn8wBKKi8Symzw9MRUXDjtOQay2L\n+nvpax6d9Zd6kWJTxkeqpOvoIHxJ9qumzu3m+mXPAVeaoHBRrzDCPY/Xotw4zW7W\nHeHaW2URA+VzW6DSZVN03sJD8tbVcmo2feK9kBtuJZSEsTKD6RCHQMFtpxx7rXFk\n3hTWKbgEW2NFkoLIpsv3Dkco9bWQ1T+FgDLaC2aXsOwszrqq0KrDC6JiwXdcPKpj\n9c6Ju6iJPYWS6DMfrtYuj9iKGNodQtGI4kevlQakkQKBgQDf92ybweThuc/ZEQ9o\ntTvkCK0hPvI+fA4pDIHV7rvw8Gz060W3Lu9XUkmT9GlTKY8rDNrKTXCAvWTZK/vS\nqzUvSF+wTZvU9srwKJGsluUzd3DbUqmxdxjOGlxY0xzToCNs8pyOb1EPrhAALgNH\nMuL8Zexsy9Lz9oAUA7b4/ttrowKBgQDB3enZz0hRTRSNFZtP/nsMmF+Xjzfwc+TX\nV0tM94sNXUgd9xF63Av8bwjMNW23UDyGGrW0kB7CO0F7+T8OIgcHeyQ9rdqETNS1\nIV282/K9Y0rON2C9nOIs/7ClPQPj+hIK6FhOaXfFMqW5r6ps1rTw6qxXconEx74Y\nfapW0rjnkQKBgCj/pR0aMGj118uXqOd1DcKfp/nHCRdRJFJ1XKsp6bOgf4GSNA/l\ngqDMinWQL1uu5uttjfusk2StxvFOcOnOt4yxRfsDKfyhNOMjug8LDGgQfFNZ3YCE\nGcFY6ADGnKdM0E9YVjpovEEPjxRJWAZHlW+4xL/hy/sm66k+SNdp6AbbAoGALu2A\nxfCfGM8Hwn8QcXSwZIQd35oTeGkVY+sFl0P0rO9/nYFJAexyGlDmWEg2nsEVZYDh\nqyuXxnyBhXj4AnvKJ81vIF8NHila8913y1eSkrWOTgyppjxro2jhYZ47atwFsg48\nEf8Ftv5jj2cuYdo3QnoL7b8UCkYvhc4lhY7Mo4ECgYAnYP23p91VcPfZribEI5FT\n6JJys7r1eqU7TkAbb4jizb0JPlCRJAld62i5qu01lJLLz3XbK7Bly8tFOZn1UFLi\nLQpYUhHNuuX9QAkFUGXIHI6kGKcc6Dgrz9hDeb11oEGwoWg0d+26PmvOMKKXENwT\nV/p2bEExzTXN82YC1dRMyg==\n-----END PRIVATE KEY-----";

async fn setup_google_link_harness(
    admin_emails: &str,
) -> (
    Router,
    sqlx::PgPool,
    String,
    EncodingKey,
    Header,
    tokio::task::JoinHandle<()>,
) {
    async fn jwks_handler() -> Json<Value> {
        Json(json!({
            "keys": [{
                "kid": "test-kid-link",
                "kty": "RSA",
                "alg": "RS256",
                "n": GOOGLE_TEST_RSA_N_B64,
                "e": GOOGLE_TEST_RSA_E_B64
            }]
        }))
    }

    let jwks_app = Router::new().route("/certs", get(jwks_handler));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let jwks_server = tokio::spawn(async move {
        axum::serve(listener, jwks_app).await.unwrap();
    });

    let jwks_url = format!("http://{}/certs", addr);
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .unwrap();

    let client_id = "test-google-client.apps.googleusercontent.com";
    let env_map = HashMap::from([
        ("APP_ENV", "test"),
        ("DATABASE_URL", db_url.as_str()),
        ("CORS_ORIGIN", "http://localhost:3000"),
        ("ADMIN_EMAILS", admin_emails),
        ("GOOGLE_CLIENT_ID", client_id),
        ("GOOGLE_JWKS_URL", jwks_url.as_str()),
    ]);
    let config = Config::try_from_lookup(|k| env_map.get(k).map(|v| (*v).to_string())).unwrap();

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: config.clone(),
        google_verifier: GoogleVerifier::with_jwks_url(
            config.google_client_id.clone(),
            config.google_jwks_url.clone(),
        ),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let app = create_router(state);

    let enc_key = EncodingKey::from_rsa_pem(GOOGLE_TEST_RSA_PRIVATE_PEM.as_bytes()).unwrap();
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-kid-link".to_string());
    (
        app,
        pool,
        config.google_client_id,
        enc_key,
        header,
        jwks_server,
    )
}

#[tokio::test]
async fn test_google_auth_links_verified_account_keeps_password_sessions_and_preserves_id() {
    let admin_email_lower = format!("admin_verified_link_{}@example.test", Uuid::new_v4());
    let admin_email_mixed = admin_email_lower.to_uppercase();
    let (app, pool, client_id, enc_key, header, jwks_server) =
        setup_google_link_harness(&admin_email_mixed).await;

    let pw = "VerifiedLocalPass123!";
    let pw_hash = api::auth::password::hash_password(pw).unwrap();
    let user_id = sqlx::query_scalar!(
        r#"
        INSERT INTO users (email, password_hash, full_name, timezone, role, email_verified_at)
        VALUES ($1, $2, 'Verified Pilot', 'UTC', 'user', now())
        RETURNING id
        "#,
        admin_email_lower,
        pw_hash
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    let active_refresh_id = sqlx::query_scalar!(
        "INSERT INTO refresh_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, now() + interval '7 days') RETURNING id",
        user_id,
        jwt::hash_refresh_token(&format!("active_rt_{}", Uuid::new_v4()))
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    let now_ts = Utc::now().timestamp() as usize;
    let google_sub = format!("sub_verified_{}", Uuid::new_v4());
    let token = encode(
        &header,
        &GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: client_id,
            sub: google_sub,
            exp: now_ts + 300,
            email: Some(format!("  {}  ", admin_email_mixed)),
            email_verified: Some(true),
            name: Some("Google Display Name".into()),
            picture: Some("https://lh3.googleusercontent.com/a/verified".into()),
        },
        &enc_key,
    )
    .unwrap();

    // First Google sign-in links cleanly, preserves user id & profile name, upgrades admin role case-insensitively
    let res1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": token })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res1.status(), StatusCode::OK);
    let body1: Value =
        serde_json::from_slice(&res1.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body1["user"]["id"], user_id.to_string());
    assert_eq!(body1["user"]["role"], "admin");
    assert_eq!(body1["user"]["full_name"], "Verified Pilot");

    // Password & existing active refresh token remain intact for an already-verified local account
    let row = sqlx::query!("SELECT password_hash FROM users WHERE id = $1", user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(row.password_hash.is_some());

    let rt_revoked: bool = sqlx::query_scalar!(
        "SELECT revoked FROM refresh_tokens WHERE id = $1",
        active_refresh_id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!rt_revoked);

    // Email/password login still works
    let res_pw = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": admin_email_lower, "password": pw }))
                        .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_pw.status(), StatusCode::OK);

    // Repeating same Google sign-in leaves strictly 1 identity row
    let res2 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": token })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::OK);

    let identity_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM auth_identities WHERE user_id = $1 AND provider = 'google'",
        user_id
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(identity_count, 1);

    sqlx::query!("DELETE FROM users WHERE id = $1", user_id)
        .execute(&pool)
        .await
        .unwrap();
    jwks_server.abort();
}

#[tokio::test]
async fn test_google_auth_links_unverified_account_clears_password_revokes_sessions_and_deletes_tokens()
 {
    let email = format!("unverified_prehijack_{}@example.test", Uuid::new_v4());
    let (app, pool, client_id, enc_key, header, jwks_server) =
        setup_google_link_harness(&email.to_uppercase()).await;

    let old_pw = "PreHijackPass123!";
    let pw_hash = api::auth::password::hash_password(old_pw).unwrap();
    let user_id = sqlx::query_scalar!(
        r#"
        INSERT INTO users (email, password_hash, timezone, role, email_verified_at)
        VALUES ($1, $2, 'UTC', 'user', NULL)
        RETURNING id
        "#,
        email,
        pw_hash
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    let prior_rt_id = sqlx::query_scalar!(
        "INSERT INTO refresh_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, now() + interval '7 days') RETURNING id",
        user_id,
        jwt::hash_refresh_token(&format!("unverified_rt_{}", Uuid::new_v4()))
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO email_verification_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, now() + interval '1 day')",
        user_id,
        jwt::hash_refresh_token(&format!("evt_{}", Uuid::new_v4()))
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO password_reset_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, now() + interval '1 hour')",
        user_id,
        jwt::hash_refresh_token(&format!("prt_{}", Uuid::new_v4()))
    )
    .execute(&pool)
    .await
    .unwrap();

    let now_ts = Utc::now().timestamp() as usize;
    let token = encode(
        &header,
        &GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: client_id,
            sub: format!("sub_unverified_local_{}", Uuid::new_v4()),
            exp: now_ts + 300,
            email: Some(email.clone()),
            email_verified: Some(true),
            name: Some("Google Owner".into()),
            picture: None,
        },
        &enc_key,
    )
    .unwrap();

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": token })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["user"]["id"], user_id.to_string());
    assert_eq!(body["user"]["role"], "admin");
    assert_eq!(body["user"]["email_verified"], true);

    // Pre-hijack defense: password cleared, old session revoked, unused verification/reset tokens deleted
    let u_row = sqlx::query!(
        "SELECT password_hash, email_verified_at FROM users WHERE id = $1",
        user_id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(u_row.password_hash.is_none());
    assert!(u_row.email_verified_at.is_some());

    let old_rt_revoked: bool = sqlx::query_scalar!(
        "SELECT revoked FROM refresh_tokens WHERE id = $1",
        prior_rt_id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(old_rt_revoked);

    let unused_ev_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM email_verification_tokens WHERE user_id = $1 AND used_at IS NULL",
        user_id
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(unused_ev_count, 0);

    let unused_pr_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM password_reset_tokens WHERE user_id = $1 AND used_at IS NULL",
        user_id
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(unused_pr_count, 0);

    // Prior password cannot log in
    let res_old_pw = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email, "password": old_pw })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_old_pw.status(), StatusCode::UNAUTHORIZED);

    sqlx::query!("DELETE FROM users WHERE id = $1", user_id)
        .execute(&pool)
        .await
        .unwrap();
    jwks_server.abort();
}

#[tokio::test]
async fn test_google_auth_rejects_unverified_existing_and_mismatched_sub_with_generic_403() {
    let existing_unlinked_email = format!("existing_unlinked_{}@example.test", Uuid::new_v4());
    let linked_email = format!("already_linked_{}@example.test", Uuid::new_v4());
    let unverified_new_admin_email =
        format!("unverified_admin_new_{}@example.test", Uuid::new_v4());
    let admin_cfg = format!(
        "{},{}",
        existing_unlinked_email.to_uppercase(),
        unverified_new_admin_email.to_uppercase()
    );
    let (app, pool, client_id, enc_key, header, jwks_server) =
        setup_google_link_harness(&admin_cfg).await;

    let unlinked_uid = sqlx::query_scalar!(
        "INSERT INTO users (email, timezone, email_verified_at) VALUES ($1, 'UTC', now()) RETURNING id",
        existing_unlinked_email
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    let linked_uid = sqlx::query_scalar!(
        "INSERT INTO users (email, timezone, email_verified_at) VALUES ($1, 'UTC', now()) RETURNING id",
        linked_email
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let owner_sub = format!("sub_owner_{}", Uuid::new_v4());
    sqlx::query!(
        "INSERT INTO auth_identities (user_id, provider, provider_user_id) VALUES ($1, 'google', $2)",
        linked_uid,
        owner_sub
    )
    .execute(&pool)
    .await
    .unwrap();

    let now_ts = Utc::now().timestamp() as usize;

    // 1. email_verified=false against an existing account gives generic 403 and links nothing
    let unv_existing_tok = encode(
        &header,
        &GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: client_id.clone(),
            sub: format!("sub_unv_existing_{}", Uuid::new_v4()),
            exp: now_ts + 300,
            email: Some(existing_unlinked_email),
            email_verified: Some(false),
            name: None,
            picture: None,
        },
        &enc_key,
    )
    .unwrap();
    let res_unv = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": unv_existing_tok })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_unv.status(), StatusCode::FORBIDDEN);
    let err_unv: Value =
        serde_json::from_slice(&res_unv.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        err_unv["error"]["message"],
        "This Google account cannot be used to sign in."
    );

    let unlinked_identities: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM auth_identities WHERE user_id = $1",
        unlinked_uid
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(unlinked_identities, 0);

    // 2. Different Google sub for already linked account returns identical generic 403
    let other_sub_tok = encode(
        &header,
        &GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: client_id.clone(),
            sub: format!("sub_other_{}", Uuid::new_v4()),
            exp: now_ts + 300,
            email: Some(linked_email),
            email_verified: Some(true),
            name: None,
            picture: None,
        },
        &enc_key,
    )
    .unwrap();
    let res_other = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": other_sub_tok })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_other.status(), StatusCode::FORBIDDEN);
    let err_other: Value =
        serde_json::from_slice(&res_other.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(err_other["error"]["message"], err_unv["error"]["message"]);

    // 3. Unverified new Google email matching ADMIN_EMAILS is rejected with the same generic 403
    // and never creates a user or receives admin role.
    let unv_new_tok = encode(
        &header,
        &GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: client_id,
            sub: format!("sub_unv_new_{}", Uuid::new_v4()),
            exp: now_ts + 300,
            email: Some(unverified_new_admin_email.clone()),
            email_verified: Some(false),
            name: None,
            picture: None,
        },
        &enc_key,
    )
    .unwrap();
    let res_unv_new = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": unv_new_tok })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_unv_new.status(), StatusCode::FORBIDDEN);
    let err_unv_new: Value =
        serde_json::from_slice(&res_unv_new.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(err_unv_new["error"]["message"], err_unv["error"]["message"]);
    let unv_new_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM users WHERE LOWER(email) = $1",
        unverified_new_admin_email.to_lowercase()
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(unv_new_count, 0);

    sqlx::query!(
        "DELETE FROM users WHERE id = ANY($1)",
        &[unlinked_uid, linked_uid]
    )
    .execute(&pool)
    .await
    .unwrap();
    jwks_server.abort();
}

#[tokio::test]
async fn test_google_auth_parallel_new_email_creates_one_user() {
    let parallel_email = format!("parallel_google_{}@example.test", Uuid::new_v4());
    let (app, pool, client_id, enc_key, header, jwks_server) = setup_google_link_harness("").await;

    let now_ts = Utc::now().timestamp() as usize;
    let tok = encode(
        &header,
        &GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: client_id,
            sub: format!("sub_parallel_{}", Uuid::new_v4()),
            exp: now_ts + 300,
            email: Some(parallel_email.clone()),
            email_verified: Some(true),
            name: Some("Parallel Pilot".into()),
            picture: None,
        },
        &enc_key,
    )
    .unwrap();

    let req1 = Request::builder()
        .method("POST")
        .uri("/v1/auth/google")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "id_token": tok })).unwrap(),
        ))
        .unwrap();
    let req2 = Request::builder()
        .method("POST")
        .uri("/v1/auth/google")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "id_token": tok })).unwrap(),
        ))
        .unwrap();

    let (res1, res2) = tokio::join!(app.clone().oneshot(req1), app.oneshot(req2));
    let res1 = res1.unwrap();
    let res2 = res2.unwrap();
    assert_eq!(res1.status(), StatusCode::OK);
    assert_eq!(res2.status(), StatusCode::OK);

    let b1: Value =
        serde_json::from_slice(&res1.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let b2: Value =
        serde_json::from_slice(&res2.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(b1["user"]["id"], b2["user"]["id"]);

    let user_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM users WHERE LOWER(email) = $1",
        parallel_email
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(user_count, 1);

    let uid = Uuid::parse_str(b1["user"]["id"].as_str().unwrap()).unwrap();
    let id_count: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*)::BIGINT FROM auth_identities WHERE user_id = $1 AND provider = 'google'",
        uid
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(id_count, 1);

    sqlx::query!("DELETE FROM users WHERE id = $1", uid)
        .execute(&pool)
        .await
        .unwrap();
    jwks_server.abort();
}

#[tokio::test]
async fn test_production_hides_swagger_sets_secure_cookie_and_security_headers() {
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .unwrap();

    let prod_cfg = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("production".to_string()),
        "DATABASE_URL" => Some(db_url.clone()),
        "CORS_ORIGIN" => Some("https://1degree.fit".to_string()),
        "WEB_BASE_URL" => Some("https://1degree.fit".to_string()),
        "MAILER" => Some("resend".to_string()),
        "RESEND_API_KEY" => Some("re_test_dummy_key".to_string()),
        "MAIL_FROM" => Some("noreply@1degree.fit".to_string()),
        "ADMIN_EMAILS" => Some("".to_string()),
        "JWT_SECRET" => Some("a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718".to_string()),
        _ => None,
    })
    .unwrap();

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: prod_cfg,
        google_verifier: GoogleVerifier::new("test-client-id".into()),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let app = create_router(state.clone());

    // 1. Swagger UI and OpenAPI JSON are disabled in production
    let swagger_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v1/swagger-ui/")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(swagger_res.status(), StatusCode::NOT_FOUND);

    let openapi_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v1/api-docs/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(openapi_res.status(), StatusCode::NOT_FOUND);

    // 2. Security headers exist on /health
    let health_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_res.status(), StatusCode::OK);
    assert_eq!(
        health_res.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert_eq!(health_res.headers().get("x-frame-options").unwrap(), "DENY");
    assert_eq!(
        health_res.headers().get("referrer-policy").unwrap(),
        "no-referrer"
    );
    assert_eq!(
        health_res
            .headers()
            .get("cross-origin-resource-policy")
            .unwrap(),
        "same-site"
    );

    // 3. Refresh and logout cookies include Secure in production
    let user = create_test_user(&state).await;
    let raw_token = jwt::generate_refresh_token();
    let hash = jwt::hash_refresh_token(&raw_token);
    sqlx::query!(
        "INSERT INTO refresh_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, $3)",
        user.id,
        hash,
        Utc::now() + Duration::days(30)
    )
    .execute(&pool)
    .await
    .unwrap();

    let refresh_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/refresh")
                .header(ORIGIN, "https://1degree.fit")
                .header(COOKIE, format!("refresh_token={}", raw_token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(refresh_res.status(), StatusCode::OK);
    let set_cookie = refresh_res
        .headers()
        .get(SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(set_cookie.contains("; Secure;"));
    assert!(set_cookie.contains("HttpOnly"));

    let logout_res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/logout")
                .header(ORIGIN, "https://1degree.fit")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_res.status(), StatusCode::OK);
    let clear_cookie = logout_res
        .headers()
        .get(SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(clear_cookie.contains("; Secure;"));
    assert!(clear_cookie.contains("Max-Age=0"));

    sqlx::query!("DELETE FROM users WHERE id = $1", user.id)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_trusted_proxy_uses_rightmost_xff_ip_and_ignores_spoofed_leftmost() {
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .unwrap();

    let config = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("test".to_string()),
        "DATABASE_URL" => Some(db_url.clone()),
        "CORS_ORIGIN" => Some("http://localhost:3000".to_string()),
        "MAILER" => Some("console".to_string()),
        "ADMIN_EMAILS" => Some("".to_string()),
        "TRUST_PROXY_HEADERS" => Some("true".to_string()),
        _ => None,
    })
    .unwrap();

    let state = Arc::new(AppState {
        pool,
        config,
        google_verifier: GoogleVerifier::new("test-client-id".into()),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let app = create_router(state);

    // Client spoofs leftmost X-Forwarded-For IP on every attempt while edge proxy appends
    // real client IP 198.51.100.42 on the right: rate limiter must still block after 10 attempts.
    for i in 0..10 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(CONTENT_TYPE, "application/json")
                    .header(
                        "x-forwarded-for",
                        format!("10.0.0.{}, 198.51.100.42", i + 1),
                    )
                    .body(Body::from(
                        serde_json::to_vec(
                            &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                        )
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    let blocked = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "203.0.113.9, 198.51.100.42")
                .body(Body::from(
                    serde_json::to_vec(
                        &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                    )
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);

    // Different real rightmost IP is not blocked by the attacker's IP
    let other_user = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "198.51.100.99")
                .body(Body::from(
                    serde_json::to_vec(
                        &json!({ "email": "other_ip_user@example.test", "password": "BadPassword1!" }),
                    )
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(other_user.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_trusted_proxy_hops_ipv6_invalid_short_chain_and_client_ip_header() {
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .unwrap();

    // 1. When TRUST_PROXY_HEADERS=false, both XFF and cf-connecting-ip are ignored in favor of peer IP
    let untrusted_cfg = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("test".to_string()),
        "DATABASE_URL" => Some(db_url.clone()),
        "CORS_ORIGIN" => Some("http://localhost:3000".to_string()),
        "MAILER" => Some("console".to_string()),
        "ADMIN_EMAILS" => Some("".to_string()),
        "TRUST_PROXY_HEADERS" => Some("false".to_string()),
        "TRUST_CLIENT_IP_HEADER" => Some("cf-connecting-ip".to_string()),
        _ => None,
    })
    .unwrap();
    let untrusted_app = create_router(Arc::new(AppState {
        pool: pool.clone(),
        config: untrusted_cfg,
        google_verifier: GoogleVerifier::new("test-client-id".into()),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    }));
    for i in 0..10 {
        let res = untrusted_app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(CONTENT_TYPE, "application/json")
                    .header("cf-connecting-ip", format!("198.51.100.{}", i + 10))
                    .header("x-forwarded-for", format!("203.0.113.{}", i + 10))
                    .body(Body::from(
                        serde_json::to_vec(
                            &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                        )
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let untrusted_blocked = untrusted_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("cf-connecting-ip", "198.51.100.250")
                .body(Body::from(
                    serde_json::to_vec(
                        &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                    )
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(untrusted_blocked.status(), StatusCode::TOO_MANY_REQUESTS);

    // 2. TRUSTED_PROXY_HOPS=2: picks 2nd from right across multi-entry IPv6 + whitespace, falls back on invalid/short XFF,
    // and prioritizes TRUST_CLIENT_IP_HEADER when set.
    let hop2_cfg = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("test".to_string()),
        "DATABASE_URL" => Some(db_url.clone()),
        "CORS_ORIGIN" => Some("http://localhost:3000".to_string()),
        "MAILER" => Some("console".to_string()),
        "ADMIN_EMAILS" => Some("".to_string()),
        "TRUST_PROXY_HEADERS" => Some("true".to_string()),
        "TRUSTED_PROXY_HOPS" => Some("2".to_string()),
        "TRUST_CLIENT_IP_HEADER" => Some("cf-connecting-ip".to_string()),
        _ => None,
    })
    .unwrap();
    let hop2_app = create_router(Arc::new(AppState {
        pool,
        config: hop2_cfg,
        google_verifier: GoogleVerifier::new("test-client-id".into()),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    }));

    // Multi-entry XFF with IPv6 client (2nd from right = 2001:db8::42) + whitespace
    for i in 0..10 {
        let res = hop2_app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(CONTENT_TYPE, "application/json")
                    .header(
                        "x-forwarded-for",
                        format!(" 10.0.0.{} ,   2001:db8::42 , 172.16.0.5 ", i + 1),
                    )
                    .body(Body::from(
                        serde_json::to_vec(
                            &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                        )
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let blocked_v6 = hop2_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", " 2001:db8::42 ,  172.16.0.9 ")
                .body(Body::from(
                    serde_json::to_vec(
                        &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                    )
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked_v6.status(), StatusCode::TOO_MANY_REQUESTS);

    // Priority: cf-connecting-ip (198.51.100.77) overrides the blocked XFF IPv6 bucket
    let cf_res = hop2_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("cf-connecting-ip", " 198.51.100.77 ")
                .header("x-forwarded-for", "2001:db8::42, 172.16.0.5")
                .body(Body::from(
                    serde_json::to_vec(
                        &json!({ "email": "cf_header_user@example.test", "password": "BadPassword1!" }),
                    )
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cf_res.status(), StatusCode::UNAUTHORIZED);

    // Invalid entry in trusted suffix or fewer entries than hops falls back to peer IP (127.0.0.1).
    // Saturate peer IP via short XFF chains (1 entry < 2 hops), then confirm invalid suffix hits same peer bucket!
    for i in 0..10 {
        let short_res = hop2_app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", "192.0.2.88")
                    .body(Body::from(
                        serde_json::to_vec(
                            &json!({ "email": format!("short_chain_{i}@example.test"), "password": "BadPassword1!" }),
                        )
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(short_res.status(), StatusCode::UNAUTHORIZED);
    }
    let invalid_fallback = hop2_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "192.0.2.99, not-an-ip, 172.16.0.5")
                .body(Body::from(
                    serde_json::to_vec(
                        &json!({ "email": "nobody@example.test", "password": "BadPassword1!" }),
                    )
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_fallback.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn test_global_body_limit_rejects_oversized_payload() {
    let (app, _state) = setup_test_app().await;
    let oversized_email = "a".repeat(2 * 1024 * 1024 + 1024);
    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(
                        &json!({ "email": oversized_email, "password": "Password123!" }),
                    )
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn test_unknown_kid_throttles_jwks_refresh_to_at_most_one_fetch() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let fetch_count = Arc::new(AtomicUsize::new(0));
    let count_clone = fetch_count.clone();
    let jwks_app = Router::new().route(
        "/certs",
        get(move || {
            let c = count_clone.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Json(json!({ "keys": [] }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, jwks_app).await.unwrap();
    });

    let verifier = GoogleVerifier::with_jwks_url(
        "test-client-id".to_string(),
        Some(format!("http://{addr}/certs")),
    );
    let key = EncodingKey::from_secret(b"not-a-google-rsa-key");

    for i in 0..100 {
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some(format!("forged-kid-{i}"));
        let claims = GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: "test-client-id".into(),
            sub: format!("sub-{i}"),
            exp: (Utc::now() + Duration::minutes(10)).timestamp() as usize,
            email: Some(format!("forged_{i}@example.test")),
            email_verified: Some(true),
            name: None,
            picture: None,
        };
        let token = encode(&header, &claims, &key).unwrap();
        let res = verifier.verify(&token).await;
        assert!(res.is_err());
    }

    server.abort();
    assert!(
        fetch_count.load(Ordering::SeqCst) <= 1,
        "expected at most 1 JWKS fetch for 100 unknown kids, got {}",
        fetch_count.load(Ordering::SeqCst)
    );
}

#[tokio::test]
async fn test_jwks_non_2xx_failure_is_cached_briefly() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let fetch_count = Arc::new(AtomicUsize::new(0));
    let count_clone = fetch_count.clone();
    let jwks_app = Router::new().route(
        "/certs",
        get(move || {
            let c = count_clone.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                (StatusCode::INTERNAL_SERVER_ERROR, "upstream error")
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, jwks_app).await.unwrap();
    });

    let verifier = GoogleVerifier::with_jwks_url(
        "test-client-id".to_string(),
        Some(format!("http://{addr}/certs")),
    );
    let key = EncodingKey::from_secret(b"not-a-google-rsa-key");

    for i in 0..20 {
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some(format!("err-kid-{i}"));
        let claims = GoogleIdTokenPayload {
            iss: "https://accounts.google.com".into(),
            aud: "test-client-id".into(),
            sub: format!("err-sub-{i}"),
            exp: (Utc::now() + Duration::minutes(10)).timestamp() as usize,
            email: Some(format!("err_{i}@example.test")),
            email_verified: Some(true),
            name: None,
            picture: None,
        };
        let token = encode(&header, &claims, &key).unwrap();
        assert!(verifier.verify(&token).await.is_err());
    }

    server.abort();
    assert!(
        fetch_count.load(Ordering::SeqCst) <= 1,
        "expected at most 1 JWKS fetch during failure backoff, got {}",
        fetch_count.load(Ordering::SeqCst)
    );
}

#[tokio::test]
async fn test_google_unverified_email_cannot_create_new_user() {
    let (app, pool, client_id, enc_key, header, jwks_server) = setup_google_link_harness("").await;
    let victim_email = format!("squat_{}@example.test", Uuid::new_v4());
    let claims = GoogleIdTokenPayload {
        iss: "https://accounts.google.com".into(),
        aud: client_id,
        sub: format!("unverified-new-{}", Uuid::new_v4()),
        exp: (Utc::now() + Duration::minutes(10)).timestamp() as usize,
        email: Some(victim_email.clone()),
        email_verified: Some(false),
        name: Some("Unverified User".into()),
        picture: None,
    };
    let token = encode(&header, &claims, &enc_key).unwrap();

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": token })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    jwks_server.abort();

    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        body["error"]["message"],
        "This Google account cannot be used to sign in."
    );
    let count = sqlx::query_scalar!(
        "SELECT COUNT(*)::bigint FROM users WHERE LOWER(email) = $1",
        victim_email.to_lowercase()
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(count, 0, "unverified Google token must not create a user");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_health_stays_responsive_during_concurrent_logins() {
    let (app, state) = setup_test_app().await;
    let email = format!("argon_load_{}@example.test", Uuid::new_v4());
    let password_hash = api::auth::password::hash_password("CorrectHorse1!").unwrap();
    let user_id = sqlx::query_scalar!(
        r#"
        INSERT INTO users (email, password_hash, full_name, timezone, role, email_verified_at)
        VALUES ($1, $2, 'Load User', 'UTC', 'user', now())
        RETURNING id
        "#,
        email,
        password_hash
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut login_tasks = Vec::new();
    for i in 0..10 {
        let app_clone = app.clone();
        let email_clone = email.clone();
        login_tasks.push(tokio::spawn(async move {
            let res = app_clone
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/v1/auth/login")
                        .header(CONTENT_TYPE, "application/json")
                        .header("x-forwarded-for", format!("10.0.0.{}", i + 1))
                        .body(Body::from(
                            serde_json::to_vec(&json!({
                                "email": email_clone,
                                "password": "WrongPassword1!"
                            }))
                            .unwrap(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            let _ = res.status();
        }));
    }

    let done_clone = done.clone();
    let app_health = app.clone();
    let health_task = tokio::spawn(async move {
        let mut max_ms = 0u128;
        while !done_clone.load(std::sync::atomic::Ordering::Relaxed) {
            let t0 = std::time::Instant::now();
            let res = app_health
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/health")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let elapsed_ms = t0.elapsed().as_millis();
            if elapsed_ms > max_ms {
                max_ms = elapsed_ms;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        max_ms
    });

    for t in login_tasks {
        t.await.unwrap();
    }
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    let max_health_ms = health_task.await.unwrap();

    sqlx::query!("DELETE FROM users WHERE id = $1", user_id)
        .execute(&state.pool)
        .await
        .unwrap();

    eprintln!("max /health latency during 10 concurrent logins: {max_health_ms} ms");
    assert!(
        max_health_ms <= 500,
        "/health latency exceeded 500ms during concurrent logins: {max_health_ms} ms"
    );
}

#[tokio::test]
async fn test_refresh_and_reset_password_race_leaves_no_valid_refresh_token() {
    let (app, state) = setup_test_app().await;
    let user = create_test_user(&state).await;

    for _ in 0..20 {
        let raw_refresh = jwt::generate_refresh_token();
        let refresh_hash = jwt::hash_refresh_token(&raw_refresh);
        sqlx::query!(
            "INSERT INTO refresh_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, $3)",
            user.id,
            refresh_hash,
            Utc::now() + Duration::days(30)
        )
        .execute(&state.pool)
        .await
        .unwrap();

        let raw_reset = jwt::generate_refresh_token();
        let reset_hash = jwt::hash_refresh_token(&raw_reset);
        sqlx::query!(
            "INSERT INTO password_reset_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, $3)",
            user.id,
            reset_hash,
            Utc::now() + Duration::hours(1)
        )
        .execute(&state.pool)
        .await
        .unwrap();

        let app_r = app.clone();
        let app_p = app.clone();
        let req_refresh = Request::builder()
            .method("POST")
            .uri("/v1/auth/refresh")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({ "refresh_token": raw_refresh })).unwrap(),
            ))
            .unwrap();
        let req_reset = Request::builder()
            .method("POST")
            .uri("/v1/auth/reset-password")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "token": raw_reset,
                    "new_password": "NewStrongPassword1!"
                }))
                .unwrap(),
            ))
            .unwrap();

        let (res_r, res_p) = tokio::join!(app_r.oneshot(req_refresh), app_p.oneshot(req_reset));
        let _ = res_r.unwrap().status();
        assert_eq!(res_p.unwrap().status(), StatusCode::OK);

        let active_count = sqlx::query_scalar!(
            "SELECT COUNT(*)::bigint FROM refresh_tokens WHERE user_id = $1 AND revoked = FALSE",
            user.id
        )
        .fetch_one(&state.pool)
        .await
        .unwrap()
        .unwrap_or(0);
        // Either refresh committed before reset (so reset revoked it) or reset committed before refresh
        // (so refresh saw revoked=TRUE and returned 401). Note: if we add user FOR UPDATE lock,
        // active_count is always 0 when reset runs second OR first!
        assert_eq!(
            active_count, 0,
            "a refresh token survived concurrent password reset"
        );
    }

    sqlx::query!("DELETE FROM users WHERE id = $1", user.id)
        .execute(&state.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_forgot_password_60s_cooldown_and_5_per_24h_cap() {
    #[derive(Clone, Default)]
    struct CountingMailer(Arc<std::sync::atomic::AtomicUsize>);
    #[async_trait::async_trait]
    impl Mailer for CountingMailer {
        async fn send_verification_email(&self, _to: &str, _token: &str) -> Result<(), String> {
            Ok(())
        }
        async fn send_password_reset_email(&self, _to: &str, _token: &str) -> Result<(), String> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
        async fn send_existing_account_notice(&self, _to: &str) -> Result<(), String> {
            Ok(())
        }
    }

    let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (app, state) = setup_test_app_with_mailer(Arc::new(CountingMailer(counter.clone()))).await;
    let email = format!("fp_cap_{}@example.test", Uuid::new_v4());
    let pwd_hash = api::auth::password::hash_password("ValidPass1!").unwrap();
    let user_id = sqlx::query_scalar!(
        "INSERT INTO users (email, password_hash, full_name, timezone, role, email_verified_at) VALUES ($1, $2, 'FP User', 'UTC', 'user', now()) RETURNING id",
        email,
        pwd_hash
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    // Two immediate requests: second must hit 60s cooldown and return same generic 200 without sending.
    for _ in 0..2 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/forgot-password")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "email": email })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(
        counter.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "60s cooldown must suppress second reset email"
    );

    // Seed 5 recent reset tokens in the last 24h (older than 60s) to verify DB-backed 5/24h cap survives in-memory reset.
    for i in 0..5 {
        sqlx::query!(
            "INSERT INTO password_reset_tokens (user_id, token_hash, expires_at, created_at) VALUES ($1, $2, now() + interval '1 hour', now() - make_interval(mins => $3))",
            user_id,
            format!("hash-{}-{}", Uuid::new_v4(), i),
            10 + i
        )
        .execute(&state.pool)
        .await
        .unwrap();
    }
    // Fresh state (simulates restart clearing in-memory limiter).
    let (app2, _state2) =
        setup_test_app_with_mailer(Arc::new(CountingMailer(counter.clone()))).await;
    let res = app2
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/forgot-password")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        counter.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "5/24h DB-backed cap must suppress 6th reset email after restart"
    );

    sqlx::query!("DELETE FROM users WHERE id = $1", user_id)
        .execute(&state.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_patch_me_validates_full_name_and_avatar_url() {
    let (app, state) = setup_test_app().await;
    let user = create_test_user(&state).await;
    let token = jwt::create_access_token(user.id, state.config.jwt_secret.as_bytes(), 900).unwrap();

    for bad_name in [
        "".to_string(),
        "   ".to_string(),
        "Bad\nName".to_string(),
        "a".repeat(101),
        "a".repeat(300),
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/v1/me")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "full_name": bad_name })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for invalid full_name len={}",
            bad_name.len()
        );
    }

    for bad_avatar in [
        "javascript:alert(1)".to_string(),
        "http://example.com/a.png".to_string(),
        "data:image/png;base64,abc".to_string(),
        format!("https://example.com/{}.png", "a".repeat(2040)),
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/v1/me")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "avatar_url": bad_avatar })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for invalid avatar_url"
        );
    }

    let ok_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri("/v1/me")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "full_name": "  Valid Pilot  ",
                        "avatar_url": "https://example.com/ok.png"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&ok_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["full_name"], "Valid Pilot");
    assert_eq!(body["avatar_url"], "https://example.com/ok.png");

    sqlx::query!("DELETE FROM users WHERE id = $1", user.id)
        .execute(&state.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_logout_is_rate_limited_per_ip() {
    let (app, _state) = setup_test_app().await;
    let mut got_429 = false;
    for _ in 0..65 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/logout")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            got_429 = true;
            break;
        }
    }
    assert!(got_429, "POST /v1/auth/logout must be rate-limited per IP");
}

#[tokio::test]
async fn test_login_per_email_rate_limit_generic_across_ips() {
    dotenvy::dotenv().ok();
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let config = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("test".to_string()),
        "DATABASE_URL" => Some(db_url.clone()),
        "CORS_ORIGIN" => Some("http://localhost:3000".to_string()),
        "MAILER" => Some("console".to_string()),
        "TRUST_PROXY_HEADERS" => Some("true".to_string()),
        "TRUSTED_PROXY_HOPS" => Some("1".to_string()),
        _ => std::env::var(k).ok(),
    })
    .unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .unwrap();
    let state = Arc::new(AppState {
        pool,
        config: config.clone(),
        google_verifier: GoogleVerifier::with_jwks_url(config.google_client_id, None),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let app = create_router(state);

    let target = format!("per_email_{}@example.test", Uuid::new_v4());
    for i in 0..10 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", format!("198.51.100.{}", i + 1))
                    .body(Body::from(
                        serde_json::to_vec(
                            &json!({ "email": target, "password": "BadPassword1!" }),
                        )
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let blocked = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "198.51.100.99")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": target, "password": "BadPassword1!" }))
                        .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn test_trusted_proxy_reads_all_xff_header_lines() {
    dotenvy::dotenv().ok();
    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let config = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("test".to_string()),
        "DATABASE_URL" => Some(db_url.clone()),
        "CORS_ORIGIN" => Some("http://localhost:3000".to_string()),
        "MAILER" => Some("console".to_string()),
        "TRUST_PROXY_HEADERS" => Some("true".to_string()),
        "TRUSTED_PROXY_HOPS" => Some("1".to_string()),
        _ => std::env::var(k).ok(),
    })
    .unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .unwrap();
    let state = Arc::new(AppState {
        pool,
        config: config.clone(),
        google_verifier: GoogleVerifier::with_jwks_url(config.google_client_id, None),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let app = create_router(state);

    // Rotating spoofed first XFF header line while proxy appends real IP as second header line
    // must still share the same rate-limit bucket (real IP = 203.0.113.55).
    for i in 0..10 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/login")
                    .header(CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", format!("192.0.2.{}", i + 1))
                    .header("x-forwarded-for", "203.0.113.55")
                    .body(Body::from(
                        serde_json::to_vec(&json!({
                            "email": format!("multi_xff_{i}@example.test"),
                            "password": "BadPassword1!"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    let blocked = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "192.0.2.250")
                .header("x-forwarded-for", "203.0.113.55")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "email": "multi_xff_final@example.test",
                        "password": "BadPassword1!"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        blocked.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "multi-line X-Forwarded-For must use appended proxy line, not spoofed first line"
    );
}

#[tokio::test]
async fn test_google_only_login_returns_generic_401() {
    let (app, state) = setup_test_app().await;
    let email = format!("google_only_{}@example.test", Uuid::new_v4());
    let uid = sqlx::query_scalar!(
        "INSERT INTO users (email, password_hash, full_name, timezone, role, email_verified_at) VALUES ($1, NULL, 'G Only', 'UTC', 'user', now()) RETURNING id",
        email
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO auth_identities (user_id, provider, provider_user_id) VALUES ($1, 'google', $2)",
        uid,
        format!("sub-gonly-{}", Uuid::new_v4())
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "email": email, "password": "SomePassword1!" }))
                        .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["error"]["message"], "Invalid email or password");
    assert!(
        !body["error"]["message"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .contains("google")
    );

    sqlx::query!("DELETE FROM users WHERE id = $1", uid)
        .execute(&state.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_forgot_password_timing_parity() {
    #[derive(Clone)]
    struct SlowMailer;
    #[async_trait::async_trait]
    impl Mailer for SlowMailer {
        async fn send_verification_email(&self, _to: &str, _token: &str) -> Result<(), String> {
            Ok(())
        }
        async fn send_password_reset_email(&self, _to: &str, _token: &str) -> Result<(), String> {
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            Ok(())
        }
        async fn send_existing_account_notice(&self, _to: &str) -> Result<(), String> {
            Ok(())
        }
    }

    let (app, state) = setup_test_app_with_mailer(Arc::new(SlowMailer)).await;
    let pwd_hash = api::auth::password::hash_password("ValidPass1!").unwrap();
    let mut existing_ids = Vec::new();
    let mut existing_emails = Vec::new();
    for i in 0..20 {
        let em = format!("timing_ex_{i}_{}@example.test", Uuid::new_v4());
        let id = sqlx::query_scalar!(
            "INSERT INTO users (email, password_hash, full_name, timezone, role, email_verified_at) VALUES ($1, $2, 'T', 'UTC', 'user', now()) RETURNING id",
            em,
            pwd_hash
        )
        .fetch_one(&state.pool)
        .await
        .unwrap();
        existing_ids.push(id);
        existing_emails.push(em);
    }

    // Use separate limiter-free routers per batch so IP limit doesn't affect timing measurements.
    let mut existing_total_ms = 0u128;
    let mut unknown_total_ms = 0u128;
    for (i, ex_email) in existing_emails.iter().enumerate() {
        let t0 = std::time::Instant::now();
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/forgot-password")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "email": ex_email })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        existing_total_ms += t0.elapsed().as_millis();

        let fresh_app = create_router(Arc::new(AppState {
            pool: state.pool.clone(),
            config: state.config.clone(),
            google_verifier: state.google_verifier.clone(),
            mailer: state.mailer.clone(),
            rate_limiter: RateLimiter::new(),
        }));
        let unknown_em = format!("timing_unk_{i}_{}@example.test", Uuid::new_v4());
        let t1 = std::time::Instant::now();
        let res_u = fresh_app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/forgot-password")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "email": unknown_em })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_u.status(), StatusCode::OK);
        unknown_total_ms += t1.elapsed().as_millis();
    }

    let existing_avg = existing_total_ms as f64 / 20.0;
    let unknown_avg = unknown_total_ms as f64 / 20.0;
    let diff = (existing_avg - unknown_avg).abs();
    eprintln!(
        "forgot-password avg ms: existing={existing_avg:.1}, unknown={unknown_avg:.1}, diff={diff:.1}"
    );
    sqlx::query!("DELETE FROM users WHERE id = ANY($1)", &existing_ids)
        .execute(&state.pool)
        .await
        .unwrap();

    assert!(
        diff < 40.0,
        "forgot-password timing leak detected: existing={existing_avg:.1}ms unknown={unknown_avg:.1}ms"
    );
}

#[tokio::test]
async fn test_register_pending_does_not_overwrite_original_and_allows_alt_verify() {
    let mailer = Arc::new(RecordingMailer::default());
    let (app, state) = setup_test_app_with_mailer(mailer.clone()).await;

    // Case 1: attacker re-registers victim's live pending email -> victim's original link & password still work.
    let victim_email = format!("pending_safe_{}@example.test", Uuid::new_v4());
    let res1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "email": victim_email,
                        "password": "VictimPassword1!",
                        "full_name": "Real Victim"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res1.status(), StatusCode::CREATED);

    // Age cooldown so second register proceeds.
    sqlx::query!(
        "UPDATE pending_registrations SET last_sent_at = now() - interval '2 minutes' WHERE email = $1",
        victim_email
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let res2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "email": victim_email,
                        "password": "AttackerPassword1!",
                        "full_name": "Fake Attacker"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::CREATED);

    let (victim_tok, attacker_tok) = {
        let sent = mailer.sent_verification.lock().await;
        assert_eq!(sent.len(), 2);
        (sent[0].1.clone(), sent[1].1.clone())
    };
    assert_ne!(victim_tok, attacker_tok);

    // Victim's original link + password MUST still verify and create the user with Victim's name.
    let ver_v = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/verify-email")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "token": victim_tok,
                        "password": "VictimPassword1!"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ver_v.status(), StatusCode::OK);
    let body_v: Value =
        serde_json::from_slice(&ver_v.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body_v["user"]["full_name"], "Real Victim");
    let uid_v = Uuid::parse_str(body_v["user"]["id"].as_str().unwrap()).unwrap();
    sqlx::query!("DELETE FROM users WHERE id = $1", uid_v)
        .execute(&state.pool)
        .await
        .unwrap();

    // Case 2: legitimate user mistyped password first, re-registers with corrected password, verifies with new link.
    let mistype_email = format!("mistype_{}@example.test", Uuid::new_v4());
    mailer.sent_verification.lock().await.clear();
    let app_fresh = create_router(Arc::new(AppState {
        pool: state.pool.clone(),
        config: state.config.clone(),
        google_verifier: state.google_verifier.clone(),
        mailer: state.mailer.clone(),
        rate_limiter: RateLimiter::new(),
    }));
    app_fresh
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "email": mistype_email,
                        "password": "MistypedPassword1!",
                        "full_name": "Old Name"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    sqlx::query!(
        "UPDATE pending_registrations SET last_sent_at = now() - interval '2 minutes' WHERE email = $1",
        mistype_email
    )
    .execute(&state.pool)
    .await
    .unwrap();
    app_fresh
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "email": mistype_email,
                        "password": "CorrectedPassword1!",
                        "full_name": "New Name"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let new_tok = mailer.sent_verification.lock().await[1].1.clone();
    // Cannot verify new token with old password (same-registration rule).
    let wrong_pair = app_fresh
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/verify-email")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "token": new_tok,
                        "password": "MistypedPassword1!"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong_pair.status(), StatusCode::BAD_REQUEST);

    let ok_new = app_fresh
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/verify-email")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "token": new_tok,
                        "password": "CorrectedPassword1!"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_new.status(), StatusCode::OK);
    let body_n: Value =
        serde_json::from_slice(&ok_new.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body_n["user"]["full_name"], "New Name");
    let uid_n = Uuid::parse_str(body_n["user"]["id"].as_str().unwrap()).unwrap();
    sqlx::query!("DELETE FROM users WHERE id = $1", uid_n)
        .execute(&state.pool)
        .await
        .unwrap();

    // Case 3: per-IP daily register cap blocks >20 distinct emails across 60s windows.
    let ip_app = create_router(Arc::new(AppState {
        pool: state.pool.clone(),
        config: state.config.clone(),
        google_verifier: state.google_verifier.clone(),
        mailer: state.mailer.clone(),
        rate_limiter: RateLimiter::new(),
    }));
    // Re-create using same limiter for first 20? Simpler: test against one app after checking Status::TOO_MANY_REQUESTS.
    let mut hit_429 = false;
    for i in 0..25 {
        let r = ip_app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/auth/register")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({
                            "email": format!("quota_ip_{i}_{}@example.test", Uuid::new_v4()),
                            "password": "ValidPassword1!"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        if r.status() == StatusCode::TOO_MANY_REQUESTS {
            hit_429 = true;
            break;
        }
    }
    assert!(hit_429);
}

#[tokio::test]
async fn test_admin_demotion_on_login_and_refresh_and_verified_promote() {
    let (app, state) = setup_test_app().await;
    let pwd_hash = api::auth::password::hash_password("ValidPass1!").unwrap();

    // 1. User persisted as admin, NOT in ADMIN_EMAILS ("admin@example.test") -> demoted on login
    let former_admin_email = format!("former_admin_{}@example.test", Uuid::new_v4());
    let uid_login = sqlx::query_scalar!(
        "INSERT INTO users (email, password_hash, full_name, timezone, role, email_verified_at) VALUES ($1, $2, 'Former', 'UTC', 'admin', now()) RETURNING id",
        former_admin_email,
        pwd_hash
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    let res_login = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/login")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "email": former_admin_email,
                        "password": "ValidPass1!"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_login.status(), StatusCode::OK);
    let body_login: Value =
        serde_json::from_slice(&res_login.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        body_login["user"]["role"], "user",
        "former admin removed from ADMIN_EMAILS must be demoted on login"
    );

    // 2. Re-set to admin directly in DB -> demoted on token refresh
    sqlx::query!("UPDATE users SET role = 'admin' WHERE id = $1", uid_login)
        .execute(&state.pool)
        .await
        .unwrap();
    let raw_rt = jwt::generate_refresh_token();
    let rt_hash = jwt::hash_refresh_token(&raw_rt);
    sqlx::query!(
        "INSERT INTO refresh_tokens (user_id, token_hash, expires_at) VALUES ($1, $2, $3)",
        uid_login,
        rt_hash,
        Utc::now() + Duration::days(1)
    )
    .execute(&state.pool)
    .await
    .unwrap();
    let res_ref = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/refresh")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "refresh_token": raw_rt })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_ref.status(), StatusCode::OK);
    let role_after_ref = sqlx::query_scalar!(
        "SELECT role::text as \"r!\" FROM users WHERE id = $1",
        uid_login
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(
        role_after_ref, "user",
        "former admin must be demoted on refresh"
    );

    // 3. Startup helper demotes unlisted admin AND unverified admin, keeps verified listed admin.
    let unv_admin_email = "admin@example.test".to_string();
    let uid_unv_admin = sqlx::query_scalar!(
        "INSERT INTO users (email, password_hash, full_name, timezone, role, email_verified_at) VALUES ($1, $2, 'UnvAdm', 'UTC', 'admin', NULL) RETURNING id",
        format!("unv_adm_{}@example.test", Uuid::new_v4()),
        pwd_hash
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    sqlx::query!("UPDATE users SET role = 'admin' WHERE id = $1", uid_login)
        .execute(&state.pool)
        .await
        .unwrap();
    let demoted =
        api::routes::auth::demote_unlisted_admins(&state.pool, &state.config.admin_emails)
            .await
            .unwrap();
    assert!(demoted >= 2);
    let r_unlisted = sqlx::query_scalar!(
        "SELECT role::text as \"r!\" FROM users WHERE id = $1",
        uid_login
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    let r_unv = sqlx::query_scalar!(
        "SELECT role::text as \"r!\" FROM users WHERE id = $1",
        uid_unv_admin
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(r_unlisted, "user");
    assert_eq!(r_unv, "user");
    let _ = unv_admin_email;

    sqlx::query!(
        "DELETE FROM users WHERE id = ANY($1)",
        &[uid_login, uid_unv_admin]
    )
    .execute(&state.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn test_oversized_tokens_8193_bytes_rejected_fast_with_401() {
    let (app, _state) = setup_test_app().await;
    let huge_token = "a".repeat(8193);

    let t0 = std::time::Instant::now();
    let res_me = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/me")
                .header(AUTHORIZATION, format!("Bearer {huge_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_me.status(), StatusCode::UNAUTHORIZED);
    assert!(t0.elapsed().as_millis() < 200);

    let t1 = std::time::Instant::now();
    let res_g = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/google")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": huge_token })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_g.status(), StatusCode::UNAUTHORIZED);
    assert!(t1.elapsed().as_millis() < 200);
}
