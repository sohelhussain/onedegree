use axum::{Router, routing::get};
use std::time::Duration;
use tokio::sync::oneshot;
use uuid::Uuid;

use api::config::AppEnv;
use api::migrations::{ensure_no_pending_migrations, run_migrations};

fn local_test_db_url() -> String {
    let url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:5432/onedegree".to_string());
    let parsed = reqwest::Url::parse(&url).expect("Valid DATABASE_URL");
    let host = parsed.host_str().expect("DATABASE_URL host");
    assert!(
        host == "localhost" || host == "127.0.0.1",
        "deploy_readiness_tests refuses non-local database host '{host}'"
    );
    url
}

#[tokio::test]
async fn test_production_refuses_pending_migrations_until_explicit_migrate() {
    let db_url = local_test_db_url();
    let temp_db = format!("mig_guard_{}", Uuid::new_v4().simple());

    let admin_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&db_url)
        .await
        .expect("Connect admin pool");

    sqlx::query(&format!("CREATE DATABASE {temp_db}"))
        .execute(&admin_pool)
        .await
        .expect("Create temporary test database");

    let mut temp_url = reqwest::Url::parse(&db_url).unwrap();
    temp_url.set_path(&format!("/{temp_db}"));

    let isolated_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(temp_url.as_str())
        .await
        .expect("Connect isolated test database pool");

    // 1. Before any migrations run, Production must refuse to start with no secrets leaked.
    let err_empty = ensure_no_pending_migrations(&isolated_pool, AppEnv::Production)
        .await
        .expect_err("Expected uninitialized database to be refused");
    assert!(err_empty.contains("api migrate"));
    assert!(!err_empty.contains("postgres://"));

    // 2. Partial _sqlx_migrations (missing later versions) must also be refused.
    sqlx::query(
        "CREATE TABLE _sqlx_migrations (
            version BIGINT PRIMARY KEY,
            description TEXT NOT NULL,
            installed_on TIMESTAMPTZ NOT NULL DEFAULT now(),
            success BOOLEAN NOT NULL,
            checksum BYTEA NOT NULL,
            execution_time BIGINT NOT NULL
        )",
    )
    .execute(&isolated_pool)
    .await
    .expect("Create _sqlx_migrations stub");

    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (20261112000001, 'initial', true, '\\x00', 1)",
    )
    .execute(&isolated_pool)
    .await
    .expect("Insert partial migration row");

    let err_partial = ensure_no_pending_migrations(&isolated_pool, AppEnv::Staging)
        .await
        .expect_err("Expected pending migrations to be refused");
    assert!(err_partial.contains("pending database migration"));
    assert!(err_partial.contains("api migrate"));
    assert!(!err_partial.contains("postgres://"));

    // 3. Explicit migrate applies remaining migrations cleanly and unblocks startup.
    sqlx::query("DROP TABLE _sqlx_migrations")
        .execute(&isolated_pool)
        .await
        .expect("Drop stub _sqlx_migrations before full migrate");

    run_migrations(&isolated_pool, AppEnv::Production)
        .await
        .expect("Explicit migration should succeed");

    ensure_no_pending_migrations(&isolated_pool, AppEnv::Production)
        .await
        .expect("Production startup check should pass once migrated");

    isolated_pool.close().await;
    let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {temp_db} WITH (FORCE)"))
        .execute(&admin_pool)
        .await;
    admin_pool.close().await;
}

#[tokio::test]
async fn test_graceful_shutdown_completes_inflight_request() {
    let app = Router::new().route(
        "/slow",
        get(|| async {
            tokio::time::sleep(Duration::from_millis(250)).await;
            "finished"
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Bind ephemeral loopback listener");
    let addr = listener.local_addr().unwrap();

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_handle = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await
    });

    let client = reqwest::Client::new();
    let req_handle = tokio::spawn(async move {
        client
            .get(format!("http://{addr}/slow"))
            .send()
            .await
            .expect("In-flight request should finish despite shutdown")
    });

    // Give the handler time to accept the connection before triggering shutdown.
    tokio::time::sleep(Duration::from_millis(60)).await;
    let _ = shutdown_tx.send(());

    let resp = req_handle.await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), "finished");

    server_handle
        .await
        .unwrap()
        .expect("Server should exit cleanly after in-flight request completes");
}

#[tokio::test]
async fn test_health_succeeds_with_database_stopped_and_ready_reports_503() {
    use api::{
        AppState, Config, GoogleVerifier, RateLimiter, create_router, mailer::ConsoleMailer,
    };
    use axum::{body::Body, http::Request, http::StatusCode};
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tower::ServiceExt;

    let dead_db_url = "postgres://postgres:postgres@127.0.0.1:1/unreachable";
    let dead_pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy(dead_db_url)
        .expect("Create lazy pool pointing at closed port");

    let cfg = Config::try_from_lookup(|k| match k {
        "APP_ENV" => Some("staging".to_string()),
        "DATABASE_URL" => Some(dead_db_url.to_string()),
        "CORS_ORIGIN" => Some("https://staging.1degree.fit".to_string()),
        "WEB_BASE_URL" => Some("https://staging.1degree.fit".to_string()),
        "MAILER" => Some("resend".to_string()),
        "RESEND_API_KEY" => Some("re_test_dummy".to_string()),
        "MAIL_FROM" => Some("noreply@staging.1degree.fit".to_string()),
        "ADMIN_EMAILS" => Some("".to_string()),
        "JWT_SECRET" => Some("a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718".to_string()),
        _ => None,
    })
    .expect("Valid staging config");

    let dead_state = Arc::new(AppState {
        pool: dead_pool,
        config: cfg.clone(),
        google_verifier: GoogleVerifier::new("test-client-id".into()),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let dead_app = create_router(dead_state);

    // /health must return 200 without touching the database (never wakes idle Neon computes).
    let health_resp = dead_app
        .clone()
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    let health_bytes = health_resp.into_body().collect().await.unwrap().to_bytes();
    let health_json: serde_json::Value = serde_json::from_slice(&health_bytes).unwrap();
    assert_eq!(health_json["status"], "ok");

    // /ready checks the database and returns 503 cleanly with no connection string leaked.
    let ready_dead = dead_app
        .oneshot(Request::get("/ready").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(ready_dead.status(), StatusCode::SERVICE_UNAVAILABLE);
    let ready_dead_bytes = ready_dead.into_body().collect().await.unwrap().to_bytes();
    let ready_dead_text = String::from_utf8_lossy(&ready_dead_bytes);
    assert!(!ready_dead_text.contains("postgres://"));
    assert!(ready_dead_text.contains("\"database\":\"error\""));

    // /ready returns 200 against the live local database.
    let live_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&local_test_db_url())
        .await
        .expect("Connect live local pool");
    let live_state = Arc::new(AppState {
        pool: live_pool.clone(),
        config: cfg,
        google_verifier: GoogleVerifier::new("test-client-id".into()),
        mailer: Arc::new(ConsoleMailer::default()),
        rate_limiter: RateLimiter::new(),
    });
    let ready_live = create_router(live_state)
        .oneshot(Request::get("/ready").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(ready_live.status(), StatusCode::OK);
    live_pool.close().await;
}
