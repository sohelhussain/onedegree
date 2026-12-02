use axum::{
    Router,
    body::Body,
    http::{
        Request, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE},
    },
};
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::Arc;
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
        "ADMIN_EMAILS" => Some("admin_test@example.test".to_string()),
        _ => std::env::var(k).ok(),
    })
    .expect("Valid test configuration");

    let pool = sqlx::postgres::PgPoolOptions::new()
        .min_connections(0)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .max_connections(10)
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

async fn create_test_user(state: &AppState) -> (User, String) {
    let email = format!("todo_test_{}@example.com", Uuid::new_v4());
    let user = sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, full_name, timezone, role, email_verified_at)
        VALUES ($1, 'Todo Tester', 'UTC', 'user', now())
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        email
    )
    .fetch_one(&state.pool)
    .await
    .expect("Failed to create test user");

    let token = jwt::create_access_token(user.id, state.config.jwt_secret.as_bytes(), 900)
        .expect("Failed to create access token");
    (user, token)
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
async fn test_100_todos_daily_limit_and_delete_does_not_reset_coin_cap() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user(&state).await;

    let mut todo_ids = Vec::with_capacity(100);
    for i in 1..=100 {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/todos")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "title": format!("Todo {i}") }).to_string()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        todo_ids.push(json_body(res).await["id"].as_str().unwrap().to_string());
    }

    // 101st todo on the same day is rejected
    let req101 = Request::builder()
        .method("POST")
        .uri("/v1/todos")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "title": "Todo 101" }).to_string()))
        .unwrap();
    assert_eq!(app.clone().oneshot(req101).await.unwrap().status(), StatusCode::FORBIDDEN);

    // Complete first 4: first 3 earn 5 coins each (15 total), 4th earns 0
    for (idx, id) in todo_ids.iter().take(4).enumerate() {
        let comp_req = Request::builder()
            .method("POST")
            .uri(format!("/v1/todos/{id}/complete"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(comp_req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = json_body(res).await;
        let expected_earned = if idx < 3 { 5 } else { 0 };
        assert_eq!(body["todo"]["coins_earned"], expected_earned);
    }

    // Delete the 4 completed todos, add a new one, and complete it -> cap still enforced (0 coins)
    for id in todo_ids.iter().take(4) {
        let del_req = Request::builder()
            .method("DELETE")
            .uri(format!("/v1/todos/{id}"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(del_req).await.unwrap().status(), StatusCode::NO_CONTENT);
    }

    let add_after_del = Request::builder()
        .method("POST")
        .uri("/v1/todos")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "title": "After delete" }).to_string()))
        .unwrap();
    let res = app.clone().oneshot(add_after_del).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let new_id = json_body(res).await["id"].as_str().unwrap().to_string();

    let comp_new = Request::builder()
        .method("POST")
        .uri(format!("/v1/todos/{new_id}/complete"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(comp_new).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["todo"]["coins_earned"], 0);
    assert_eq!(body["coin_balance"], 15);
    assert_eq!(body["paid_today_count"], 3);

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_loop_todo_repeats_even_if_missed_and_stops_when_disabled() {
    let (app, state) = setup_test_app().await;
    let (user_a, token_a) = create_test_user(&state).await;
    let (user_b, token_b) = create_test_user(&state).await;

    let today = Utc::now().date_naive();
    let tomorrow = today + Duration::days(1);
    let day_after = today + Duration::days(2);

    // Create a looped todo for today (do NOT complete it today)
    let create_req = Request::builder()
        .method("POST")
        .uri("/v1/todos")
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "title": "Meeting with CEO",
                "target_date": today.to_string(),
                "duration_minutes": 90,
                "is_loop": true
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(create_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = json_body(res).await;
    let root_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["is_loop"], true);

    // Query tomorrow: looped todo appears automatically even though today's wasn't completed
    let list_tomorrow = Request::builder()
        .method("GET")
        .uri(format!("/v1/todos?date={tomorrow}"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(list_tomorrow).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let tomorrow_body = json_body(res).await;
    let tomorrow_todos = tomorrow_body["todos"].as_array().unwrap();
    assert_eq!(tomorrow_todos.len(), 1);
    assert_eq!(tomorrow_todos[0]["title"], "Meeting with CEO");
    let tomorrow_id = tomorrow_todos[0]["id"].as_str().unwrap().to_string();

    // Turn off loop on tomorrow's item -> day_after should have 0 todos
    let stop_loop = Request::builder()
        .method("PATCH")
        .uri(format!("/v1/todos/{tomorrow_id}"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "is_loop": false }).to_string()))
        .unwrap();
    assert_eq!(app.clone().oneshot(stop_loop).await.unwrap().status(), StatusCode::OK);

    let list_day_after = Request::builder()
        .method("GET")
        .uri(format!("/v1/todos?date={day_after}"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(list_day_after).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["todos"].as_array().unwrap().len(), 0);

    // IDOR: user_b cannot complete or delete user_a's todo
    let idor_comp = Request::builder()
        .method("POST")
        .uri(format!("/v1/todos/{root_id}/complete"))
        .header(AUTHORIZATION, format!("Bearer {token_b}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.clone().oneshot(idor_comp).await.unwrap().status(), StatusCode::NOT_FOUND);

    // Extra field rejected
    let extra_req = Request::builder()
        .method("POST")
        .uri("/v1/todos")
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "title": "Hack", "coins_earned": 500 }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(extra_req).await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    cleanup_users(&state.pool, &[user_a.id, user_b.id]).await;
}
