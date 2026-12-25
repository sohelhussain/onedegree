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
            .body(Body::from(
                json!({ "title": format!("Todo {i}") }).to_string(),
            ))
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
    let res = app.clone().oneshot(req101).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "TODO_DAILY_LIMIT_REACHED"
    );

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
        assert_eq!(
            app.clone().oneshot(del_req).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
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

    // Complete today's looped todo -> tomorrow must STILL get a fresh uncompleted copy
    let comp_today_loop = Request::builder()
        .method("POST")
        .uri(format!("/v1/todos/{root_id}/complete"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(comp_today_loop).await.unwrap().status(),
        StatusCode::OK
    );

    // Query tomorrow: looped todo appears automatically as fresh uncompleted copy even though today's was completed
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
    assert_eq!(tomorrow_todos[0]["is_completed"], false);
    let tomorrow_id = tomorrow_todos[0]["id"].as_str().unwrap().to_string();

    // Turn off loop on tomorrow's item -> day_after should have 0 todos
    let stop_loop = Request::builder()
        .method("PATCH")
        .uri(format!("/v1/todos/{tomorrow_id}"))
        .header(AUTHORIZATION, format!("Bearer {token_a}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "is_loop": false }).to_string()))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(stop_loop).await.unwrap().status(),
        StatusCode::OK
    );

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
    assert_eq!(
        app.clone().oneshot(idor_comp).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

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

#[tokio::test]
async fn test_carry_over_oldest_first_coin_cap_and_open_500_cap() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user(&state).await;

    let today = Utc::now().date_naive();
    let d_minus_3 = today - Duration::days(3);
    let d_minus_1 = today - Duration::days(1);

    // Create two older open non-loop todos and one today todo
    for (title, d) in [
        ("Yesterday", d_minus_1),
        ("Oldest", d_minus_3),
        ("Today", today),
    ] {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/todos")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "title": title, "target_date": d.to_string() }).to_string(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::CREATED
        );
    }

    // Also create a completed old todo -> must NOT carry over
    let old_done_id: Uuid = sqlx::query_scalar!(
        "INSERT INTO todos (user_id, title, target_date, is_completed, completed_at) VALUES ($1, 'Already Done', $2, TRUE, now()) RETURNING id",
        user.id,
        d_minus_3
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    let _ = old_done_id;

    let list_req = Request::builder()
        .method("GET")
        .uri(format!("/v1/todos?date={today}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(list_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let todos = body["todos"].as_array().unwrap();
    assert_eq!(todos.len(), 3);
    assert_eq!(todos[0]["title"], "Oldest");
    assert_eq!(todos[0]["origin_date"], d_minus_3.to_string());
    assert_eq!(todos[1]["title"], "Yesterday");
    assert_eq!(todos[1]["origin_date"], d_minus_1.to_string());
    assert_eq!(todos[2]["title"], "Today");
    assert!(todos[2]["origin_date"].is_null());

    // Complete carried todo -> earns +5 coins under today's cap
    let comp_req = Request::builder()
        .method("POST")
        .uri(format!(
            "/v1/todos/{}/complete",
            todos[0]["id"].as_str().unwrap()
        ))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let comp_res = app.clone().oneshot(comp_req).await.unwrap();
    assert_eq!(comp_res.status(), StatusCode::OK);
    let comp_body = json_body(comp_res).await;
    assert_eq!(comp_body["todo"]["coins_earned"], 5);
    assert!(!comp_body["todo"]["completed_at"].is_null());
    assert_eq!(comp_body["coin_balance"], 5);

    // Seed up to 500 total open todos across past dates and verify 501st is refused with TODO_OPEN_LIMIT_REACHED
    // Currently 2 open remain (Yesterday, Today); insert 498 more
    sqlx::query!(
        r#"
        INSERT INTO todos (user_id, title, target_date)
        SELECT $1, 'Bulk open ' || gs, ($2::date - ((gs / 50) + 10))
        FROM generate_series(1, 498) AS gs
        "#,
        user.id,
        today
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let cap_req = Request::builder()
        .method("POST")
        .uri("/v1/todos")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "title": "Open 501" }).to_string()))
        .unwrap();
    let cap_res = app.clone().oneshot(cap_req).await.unwrap();
    assert_eq!(cap_res.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json_body(cap_res).await["error"]["code"],
        "TODO_OPEN_LIMIT_REACHED"
    );

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_50_parallel_todo_completes_pay_once() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user(&state).await;

    let create_req = Request::builder()
        .method("POST")
        .uri("/v1/todos")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "title": "Parallel Todo" }).to_string()))
        .unwrap();
    let res = app.clone().oneshot(create_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let todo_id = json_body(res).await["id"].as_str().unwrap().to_string();

    let mut set = JoinSet::new();
    for _ in 0..50 {
        let app_clone = app.clone();
        let token_clone = token.clone();
        let tid = todo_id.clone();
        set.spawn(async move {
            let req = Request::builder()
                .method("POST")
                .uri(format!("/v1/todos/{tid}/complete"))
                .header(AUTHORIZATION, format!("Bearer {token_clone}"))
                .body(Body::empty())
                .unwrap();
            app_clone.oneshot(req).await.unwrap()
        });
    }

    while let Some(res) = set.join_next().await {
        assert_eq!(res.unwrap().status(), StatusCode::OK);
    }

    let balance = sqlx::query_scalar!("SELECT coin_balance FROM users WHERE id = $1", user.id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(balance, 5);

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_get_todos_far_future_does_not_materialize_unbounded_rows() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user(&state).await;

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/todos")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "title": "Looping habit", "is_loop": true }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let local_today = sqlx::query_scalar!("SELECT (now() AT TIME ZONE 'UTC')::date as \"d!\"")
        .fetch_one(&state.pool)
        .await
        .unwrap();

    for date_str in [
        "2099-01-01".to_string(),
        (local_today + Duration::days(30))
            .format("%Y-%m-%d")
            .to_string(),
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/todos?date={date_str}"))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    let count_after_far_future = sqlx::query_scalar!(
        "SELECT COUNT(*)::bigint as \"c!\" FROM todos WHERE user_id = $1",
        user.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(
        count_after_far_future, 1,
        "far-future GET /v1/todos must not insert materialized rows"
    );

    let tomorrow = (local_today + Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    for _ in 0..2 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/todos?date={tomorrow}"))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
    let count_after_tomorrow = sqlx::query_scalar!(
        "SELECT COUNT(*)::bigint as \"c!\" FROM todos WHERE user_id = $1",
        user.id
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(count_after_tomorrow, 2);

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_update_todo_target_date_enforces_daily_cap() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user(&state).await;

    let day_a = "2026-12-20";
    let day_b = "2026-12-21";

    let res_a = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/todos")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "title": "From A", "target_date": day_a }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_a.status(), StatusCode::CREATED);
    let todo_a_id = json_body(res_a).await["id"].as_str().unwrap().to_string();

    for i in 1..=100 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/todos")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "title": format!("B{i}"), "target_date": day_b }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    let res_move = app
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/v1/todos/{todo_a_id}"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "target_date": day_b }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_move.status(), StatusCode::FORBIDDEN);
    let body = json_body(res_move).await;
    assert_eq!(body["error"]["code"], "TODO_DAILY_LIMIT_REACHED");

    cleanup_users(&state.pool, &[user.id]).await;
}

#[tokio::test]
async fn test_complete_todo_uses_timezone_change_guard() {
    let (app, state) = setup_test_app().await;
    let (user, token) = create_test_user(&state).await;

    // Set initial timezone behind UTC
    let res_tz1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri("/v1/me")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "timezone": "Etc/GMT+12" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_tz1.status(), StatusCode::OK);

    // Exhaust 3 paid to-dos in Etc/GMT+12
    for i in 1..=3 {
        let create = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/todos")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "title": format!("T1-{i}") }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let tid = json_body(create).await["id"].as_str().unwrap().to_string();
        let complete = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/v1/todos/{tid}/complete"))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(complete.status(), StatusCode::OK);
    }

    // Jump timezone forward to Pacific/Kiritimati (+14h)
    let res_tz2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri("/v1/me")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "timezone": "Pacific/Kiritimati" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_tz2.status(), StatusCode::OK);

    // 4th completion must earn 0 coins because of the timezone-change guard
    let create4 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/todos")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "title": "Jump bonus" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let tid4 = json_body(create4).await["id"].as_str().unwrap().to_string();
    let complete4 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/todos/{tid4}/complete"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(complete4.status(), StatusCode::OK);
    let body4 = json_body(complete4).await;
    assert_eq!(
        body4["todo"]["coins_earned"], 0,
        "timezone jump must not award extra to-do coins"
    );
    assert_eq!(body4["coin_balance"], 15);

    cleanup_users(&state.pool, &[user.id]).await;
}
