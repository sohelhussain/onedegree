use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tracing::{error, info};

use api::{
    AppState, GoogleVerifier,
    config::{AppEnv, Config},
    create_router,
    mailer::{build_mailer, startup_mailer_notice},
    migrations::{ensure_no_pending_migrations, run_migrations},
    rate_limiter::RateLimiter,
};

async fn connect_pool(database_url: &str) -> Result<sqlx::PgPool, String> {
    sqlx::postgres::PgPoolOptions::new()
        .min_connections(0)
        .acquire_timeout(Duration::from_secs(10))
        .max_connections(10)
        .connect(database_url)
        .await
        .map_err(|_| "Failed to connect to PostgreSQL database (check DATABASE_URL and database reachability)".to_string())
}

async fn run_migrate_command() -> Result<(), Box<dyn std::error::Error>> {
    let app_env = AppEnv::from_raw(std::env::var("APP_ENV").ok().as_deref());
    let database_url =
        Config::resolve_database_url(app_env, &|k| std::env::var(k).ok()).map_err(|err| {
            error!("FATAL: Migration configuration error: {}", err);
            err
        })?;

    info!("Connecting to PostgreSQL database for migration...");
    let pool = connect_pool(&database_url).await.map_err(|err| {
        error!("FATAL: {}", err);
        err
    })?;

    info!("Applying pending database migrations ({:?})...", app_env);
    run_migrations(&pool, app_env).await.map_err(|err| {
        error!("FATAL: {}", err);
        err
    })?;
    pool.close().await;
    info!("Database migrations applied successfully.");
    Ok(())
}

async fn run_healthcheck_command() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse())
        .transpose()?
        .unwrap_or(8080);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;
    let resp = client
        .get(format!("http://127.0.0.1:{}/health", port))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(format!("Health check failed with status {}", resp.status()).into());
    }
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => { info!("Received SIGINT, starting graceful shutdown..."); }
        _ = terminate => { info!("Received SIGTERM, starting graceful shutdown..."); }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Err(err) = dotenvy::dotenv()
        && !matches!(err, dotenvy::Error::Io(_))
    {
        eprintln!(
            "Warning: .env contains a syntax error and was only partially loaded; relying on process environment variables."
        );
    }

    let subcommand = std::env::args().nth(1);
    if subcommand.as_deref() == Some("healthcheck") {
        return run_healthcheck_command().await;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,api=debug,tower_http=debug".into()),
        )
        .init();

    if let Some(cmd) = subcommand.as_deref() {
        if cmd == "migrate" {
            return run_migrate_command().await;
        }
        return Err(format!(
            "Unknown subcommand '{}'. Supported subcommands: migrate, healthcheck",
            cmd
        )
        .into());
    }

    let config = Config::try_from_env().map_err(|err| {
        error!("FATAL: Configuration error: {}", err);
        err
    })?;

    let mailer = build_mailer(&config).map_err(|err| {
        error!("FATAL: Mailer configuration error: {}", err);
        err
    })?;
    info!("{}", startup_mailer_notice(&config));

    info!("Connecting to PostgreSQL database...");
    let pool = connect_pool(&config.database_url).await.map_err(|err| {
        error!("FATAL: {}", err);
        err
    })?;

    if config.app_env.is_production_like() {
        info!(
            "Verifying all database migrations are applied ({:?})...",
            config.app_env
        );
        ensure_no_pending_migrations(&pool, config.app_env)
            .await
            .map_err(|err| {
                error!("FATAL: {}", err);
                err
            })?;
        info!("All database migrations are up to date.");
    } else {
        info!("Applying pending database migrations...");
        run_migrations(&pool, config.app_env).await.map_err(|err| {
            error!("FATAL: {}", err);
            err
        })?;
        info!("Database migrations applied successfully.");
    }

    match api::routes::auth::demote_unlisted_admins(&pool, &config.admin_emails).await {
        Ok(count) if count > 0 => {
            info!("Startup admin reconciliation demoted {count} unlisted/unverified admin(s).");
        }
        Ok(_) => {}
        Err(err) => {
            error!("FATAL: Failed to reconcile admin roles on startup: {}", err);
            return Err(err.into());
        }
    }

    let google_verifier = GoogleVerifier::with_jwks_url(
        config.google_client_id.clone(),
        config.google_jwks_url.clone(),
    );
    let rate_limiter = RateLimiter::new();
    let pool_for_close = pool.clone();

    let state = Arc::new(AppState {
        pool,
        config: config.clone(),
        google_verifier,
        mailer,
        rate_limiter,
    });

    let app = create_router(state);
    let addr = SocketAddr::new(config.host, config.port);

    info!("1degree Axum API listening on http://{}", addr);
    if !config.app_env.is_production_like() {
        info!(
            "Swagger UI documentation available at http://{}/v1/swagger-ui",
            addr
        );
    }

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    info!("HTTP server stopped; closing database connection pool...");
    pool_for_close.close().await;
    info!("Graceful shutdown complete.");

    Ok(())
}
