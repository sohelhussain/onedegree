use axum::{
    Router,
    body::Body,
    http::{
        Request, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE},
    },
};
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

async fn create_test_user(state: &AppState, role: UserRole, is_premium: bool) -> (User, String) {
    let email = format!("goal_test_{}@example.com", Uuid::new_v4());
    let user = sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, full_name, timezone, role, is_premium, email_verified_at)
        VALUES ($1, 'Goal Tester', 'UTC', $2, $3, now())
        RETURNING id, email, password_hash, full_name, avatar_url, timezone, coin_balance,
                  email_verified_at, role as "role: UserRole", is_premium, premium_until,
                  created_at, updated_at
        "#,
        email,
        role as UserRole,
        is_premium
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
async fn test_goal_and_action_crud_defaults_and_bounds() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user(&state, UserRole::User, false).await;

    // Create goal with two actions in one call (one default coins = minutes/2, one explicit)
    let create_req = Request::builder()
        .method("POST")
        .uri("/v1/goals")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "title": "Ship 1degree",
                "description": "Daily coding",
                "actions": [
                    { "title": "Deep work", "duration_minutes": 90 },
                    { "title": "Quick review", "duration_minutes": 1, "coin_reward": 5 }
                ]
            })
            .to_string(),
        ))
        .unwrap();

    let res = app.clone().oneshot(create_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = json_body(res).await;
    let goal_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["actions"].as_array().unwrap().len(), 2);
    assert_eq!(created["actions"][0]["coin_reward"], 45); // 90 / 2
    assert_eq!(created["actions"][1]["coin_reward"], 5);
    assert_eq!(created["progress"]["total_actions"], 2);
    assert_eq!(created["progress"]["planned_minutes_today"], 91);

    let action_id = created["actions"][0]["id"].as_str().unwrap().to_string();

    // Edit goal
    let edit_goal_req = Request::builder()
        .method("PATCH")
        .uri(format!("/v1/goals/{goal_id}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "title": "Ship 1degree v1" }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(edit_goal_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["title"], "Ship 1degree v1");

    // Edit action minutes and coins
    let edit_action_req = Request::builder()
        .method("PATCH")
        .uri(format!("/v1/actions/{action_id}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "duration_minutes": 120, "coin_reward": 50 }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(edit_action_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let edited_action = json_body(res).await;
    assert_eq!(edited_action["duration_minutes"], 120);
    assert_eq!(edited_action["coin_reward"], 50);

    // Reject out-of-bounds minutes (0, 601) and coins (0, 51)
    for bad in [
        json!({ "duration_minutes": 0 }),
        json!({ "duration_minutes": 601 }),
        json!({ "coin_reward": 0 }),
        json!({ "coin_reward": 51 }),
    ] {
        let bad_req = Request::builder()
            .method("PATCH")
            .uri(format!("/v1/actions/{action_id}"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(bad.to_string()))
            .unwrap();
        let res = app.clone().oneshot(bad_req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    // List goals with progress
    let list_req = Request::builder()
        .method("GET")
        .uri("/v1/goals")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(list_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let list = json_body(res).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["progress"]["planned_minutes_today"], 121);

    // Archive goal (never deleted)
    let archive_req = Request::builder()
        .method("POST")
        .uri(format!("/v1/goals/{goal_id}/archive"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(archive_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["is_archived"], true);

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_security_idor_and_extra_fields_rejected() {
    let (app, state) = setup_test_app().await;
    let (user_a, token_a) = create_test_user(&state, UserRole::User, false).await;
    let (user_b, token_b) = create_test_user(&state, UserRole::User, false).await;

    // User B creates a goal + action
    let create_req = Request::builder()
        .method("POST")
        .uri("/v1/goals")
        .header(AUTHORIZATION, format!("Bearer {token_b}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "title": "B Secret Goal",
                "actions": [{ "title": "B Action", "duration_minutes": 30 }]
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(create_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let b_goal = json_body(res).await;
    let b_goal_id = b_goal["id"].as_str().unwrap();
    let b_action_id = b_goal["actions"][0]["id"].as_str().unwrap();

    // User A cannot read B's goal via GET /v1/goals
    let list_a = Request::builder()
        .method("GET")
        .uri("/v1/goals")
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(list_a).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await.as_array().unwrap().len(), 0);

    // User A cannot edit B's goal
    let edit_b = Request::builder()
        .method("PATCH")
        .uri(format!("/v1/goals/{b_goal_id}"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "title": "Hacked" }).to_string()))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(edit_b).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

    // User A cannot archive B's goal
    let arch_b = Request::builder()
        .method("POST")
        .uri(format!("/v1/goals/{b_goal_id}/archive"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(arch_b).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

    // User A cannot add an action to B's goal
    let add_b = Request::builder()
        .method("POST")
        .uri(format!("/v1/goals/{b_goal_id}/actions"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "title": "Injected", "duration_minutes": 10 }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(add_b).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

    // User A cannot edit or archive B's action
    let edit_act_b = Request::builder()
        .method("PATCH")
        .uri(format!("/v1/actions/{b_action_id}"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "duration_minutes": 20 }).to_string()))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(edit_act_b).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

    // Extra fields in body are rejected
    let extra_goal = Request::builder()
        .method("POST")
        .uri("/v1/goals")
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "title": "G", "user_id": user_b.id }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(extra_goal).await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let extra_action = Request::builder()
        .method("POST")
        .uri(format!("/v1/goals/{b_goal_id}/actions"))
        .header(AUTHORIZATION, format!("Bearer {token_b}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "title": "A", "duration_minutes": 10, "is_archived": true }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(extra_action).await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    cleanup_users(&state.pool, &[user_a.id, user_b.id]).await;
}

#[tokio::test]
async fn test_free_limits_enforced_and_premium_admin_unlimited() {
    let (app, state) = setup_test_app().await;
    let (free_user, free_token) = create_test_user(&state, UserRole::User, false).await;
    let (prem_user, prem_token) = create_test_user(&state, UserRole::User, true).await;
    let (admin_user, admin_token) = create_test_user(&state, UserRole::Admin, false).await;

    // Free user: 3 goals allowed, 4th rejected
    let mut goal_ids = Vec::new();
    for i in 1..=3 {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/goals")
            .header(AUTHORIZATION, format!("Bearer {free_token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "title": format!("Goal {i}") }).to_string(),
            ))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        goal_ids.push(json_body(res).await["id"].as_str().unwrap().to_string());
    }

    let req4 = Request::builder()
        .method("POST")
        .uri("/v1/goals")
        .header(AUTHORIZATION, format!("Bearer {free_token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "title": "Goal 4" }).to_string()))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req4).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );

    // Free user: 5 actions allowed on goal 1, 6th rejected
    let g1 = &goal_ids[0];
    for i in 1..=5 {
        let req = Request::builder()
            .method("POST")
            .uri(format!("/v1/goals/{g1}/actions"))
            .header(AUTHORIZATION, format!("Bearer {free_token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "title": format!("Act {i}"), "duration_minutes": 10 }).to_string(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::CREATED
        );
    }

    let req6 = Request::builder()
        .method("POST")
        .uri(format!("/v1/goals/{g1}/actions"))
        .header(AUTHORIZATION, format!("Bearer {free_token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "title": "Act 6", "duration_minutes": 10 }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req6).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );

    // Premium and Admin users can create 3 goals with 6 actions each
    for token in [&prem_token, &admin_token] {
        for g in 1..=3 {
            let actions: Vec<Value> = (1..=6)
                .map(|a| json!({ "title": format!("A{a}"), "duration_minutes": 20 }))
                .collect();
            let req = Request::builder()
                .method("POST")
                .uri("/v1/goals")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "title": format!("Unlimited {g}"), "actions": actions }).to_string(),
                ))
                .unwrap();
            assert_eq!(
                app.clone().oneshot(req).await.unwrap().status(),
                StatusCode::CREATED
            );
        }
    }

    cleanup_users(&state.pool, &[free_user.id, prem_user.id, admin_user.id]).await;
}

#[tokio::test]
async fn test_create_goal_caps_actions_at_100_even_for_premium() {
    let (app, state) = setup_test_app().await;
    let (prem_user, token) = create_test_user(&state, UserRole::User, true).await;

    let actions: Vec<Value> = (0..101)
        .map(|i| json!({ "title": format!("A{i}"), "duration_minutes": 10 }))
        .collect();
    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/goals")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "title": "Too many actions", "actions": actions }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    cleanup_users(&state.pool, &[prem_user.id]).await;
}
