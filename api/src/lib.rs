pub mod auth;
pub mod config;
pub mod errors;
pub mod mailer;
pub mod migrations;
pub mod models;
pub mod rate_limiter;
pub mod routes;

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Extension},
    http::{HeaderName, HeaderValue, Method, Request, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Duration;
use tower_http::cors::{AllowCredentials, CorsLayer};
use tower_http::trace::TraceLayer;
use utoipa::{
    Modify, OpenApi,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};
use utoipa_swagger_ui::SwaggerUi;

pub use auth::GoogleVerifier;
pub use config::Config;
pub use mailer::Mailer;
pub use rate_limiter::RateLimiter;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Config,
    pub google_verifier: GoogleVerifier,
    pub mailer: Arc<dyn Mailer>,
    pub rate_limiter: RateLimiter,
}

pub struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    paths(
        health_check,
        ready_check,
        routes::auth::google_auth,
        routes::auth::register,
        routes::auth::login,
        routes::auth::verify_email,
        routes::auth::resend_verification,
        routes::auth::forgot_password,
        routes::auth::reset_password,
        routes::auth::refresh_token,
        routes::auth::logout,
        routes::me::get_me,
        routes::me::update_me,
        routes::home::get_home,
        routes::goals::create_goal,
        routes::goals::list_goals,
        routes::goals::update_goal,
        routes::goals::archive_goal,
        routes::goals::add_action,
        routes::goals::update_action,
        routes::goals::archive_action,
        routes::ticks::list_ticks,
        routes::ticks::upsert_tick,
        routes::ticks::undo_tick,
        routes::ticks::list_coin_ledger,
        routes::todos::list_todos,
        routes::todos::create_todo,
        routes::todos::update_todo,
        routes::todos::complete_todo,
        routes::todos::delete_todo,
        routes::stats::get_daily_stats,
        routes::stats::get_goals_stats,
        routes::stats::get_radar_stats,
        routes::stats::get_heatmap_stats,
        routes::stats::get_day_summary,
        routes::rewards::list_rewards,
        routes::rewards::create_reward,
        routes::rewards::update_reward,
        routes::rewards::archive_reward,
        routes::rewards::redeem_reward,
        routes::rewards::list_redemptions,
        routes::rewards::get_price_suggestion,
    ),
    components(
        schemas(
            models::UserRole,
            models::UserResponse,
            models::UpdateUserRequest,
            models::AuthResponse,
            models::RefreshResponse,
            models::HomeSummaryResponse,
            models::GoalProgress,
            models::ActionResponse,
            models::GoalWithActionsResponse,
            models::CreateGoalActionInput,
            models::CreateGoalRequest,
            models::UpdateGoalRequest,
            models::AddActionRequest,
            models::UpdateActionRequest,
            models::TickStatus,
            models::UpsertTickRequest,
            models::TickResponse,
            models::UndoTickResponse,
            models::CoinLedgerEntry,
            models::TodoResponse,
            models::ListTodosResponse,
            models::CompleteTodoResponse,
            models::CreateTodoRequest,
            models::UpdateTodoRequest,
            models::DailyStatPoint,
            models::GoalDailySeries,
            models::DailyStatsResponse,
            models::GoalStatSummary,
            models::GoalsStatsResponse,
            models::RadarActionStat,
            models::RadarStatsResponse,
            models::HeatmapDay,
            models::HeatmapStatsResponse,
            models::DaySummaryResponse,
            models::RewardCategory,
            models::RewardResponse,
            models::ListRewardsResponse,
            models::CreateRewardRequest,
            models::UpdateRewardRequest,
            models::PriceSuggestionResponse,
            models::RewardRedemptionResponse,
            models::RedeemRewardResponse,
            models::ListRedemptionsResponse,
            routes::auth::GoogleAuthRequest,
            routes::auth::RegisterRequest,
            routes::auth::LoginRequest,
            routes::auth::VerifyEmailRequest,
            routes::auth::ResendVerificationRequest,
            routes::auth::ForgotPasswordRequest,
            routes::auth::ResetPasswordRequest,
            routes::auth::RefreshRequest,
        )
    ),
    modifiers(&SecurityAddon),
    tags(
        (name = "Health", description = "Service health check endpoint"),
        (name = "Auth", description = "Authentication and credential lifecycle"),
        (name = "User", description = "User profile and settings"),
        (name = "Habits", description = "Habit tracking and daily summaries"),
        (name = "Stats", description = "Progress statistics and history charts"),
        (name = "Rewards", description = "User rewards, price suggestions, and redemptions")
    ),
    info(
        title = "1degree API",
        version = "1.0.0",
        description = "REST API for 1degree (1degree.fit) habit tracking platform"
    )
)]
pub struct ApiDoc;

#[utoipa::path(
    get,
    path = "/health",
    responses(
        (status = 200, description = "Service is healthy", body = Value)
    )
)]
pub async fn health_check() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "1degree-api",
        "version": env!("CARGO_PKG_VERSION")
    }))
}

/// Readiness probe that verifies database reachability.
/// Use `/health` (never `/ready`) for uptime monitors and Fly service checks so idle Neon computes can scale to zero.
#[utoipa::path(
    get,
    path = "/ready",
    responses(
        (status = 200, description = "Service and database are ready", body = Value),
        (status = 503, description = "Database is unreachable", body = Value)
    )
)]
pub async fn ready_check(
    Extension(app_state): Extension<Arc<AppState>>,
) -> (axum::http::StatusCode, Json<Value>) {
    let ping = tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&app_state.pool),
    )
    .await;

    match ping {
        Ok(Ok(1)) => (
            axum::http::StatusCode::OK,
            Json(json!({
                "status": "ready",
                "service": "1degree-api",
                "database": "ok"
            })),
        ),
        _ => (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "unavailable",
                "service": "1degree-api",
                "database": "error"
            })),
        ),
    }
}

async fn security_headers_middleware(req: Request<Body>, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-site"),
    );
    res
}

pub fn create_router(app_state: Arc<AppState>) -> Router {
    let origin_header: HeaderValue = app_state
        .config
        .cors_origin
        .parse()
        .expect("Valid CORS_ORIGIN header value");

    let allowed_origin_for_creds = origin_header.clone();
    let cors = CorsLayer::new()
        .allow_origin([origin_header])
        .allow_credentials(AllowCredentials::predicate(move |origin, _| {
            origin == allowed_origin_for_creds
        }))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            HeaderName::from_static("idempotency-key"),
        ])
        .max_age(Duration::from_secs(86400))
        .vary(vec![header::ORIGIN]);

    let expose_swagger = !app_state.config.app_env.is_production_like();

    let router = Router::new()
        .route("/health", get(health_check))
        .route("/ready", get(ready_check))
        // Authentication
        .route("/v1/auth/google", post(routes::auth::google_auth))
        .route("/v1/auth/register", post(routes::auth::register))
        .route("/v1/auth/login", post(routes::auth::login))
        .route("/v1/auth/verify-email", post(routes::auth::verify_email))
        .route(
            "/v1/auth/resend-verification",
            post(routes::auth::resend_verification),
        )
        .route(
            "/v1/auth/forgot-password",
            post(routes::auth::forgot_password),
        )
        .route(
            "/v1/auth/reset-password",
            post(routes::auth::reset_password),
        )
        .route("/v1/auth/refresh", post(routes::auth::refresh_token))
        .route("/v1/auth/logout", post(routes::auth::logout))
        // Profile
        .route(
            "/v1/me",
            get(routes::me::get_me).patch(routes::me::update_me),
        )
        // Home summary
        .route("/v1/home", get(routes::home::get_home))
        // Goals & Actions
        .route(
            "/v1/goals",
            get(routes::goals::list_goals).post(routes::goals::create_goal),
        )
        .route(
            "/v1/goals/{id}",
            axum::routing::patch(routes::goals::update_goal),
        )
        .route("/v1/goals/{id}/archive", post(routes::goals::archive_goal))
        .route("/v1/goals/{id}/actions", post(routes::goals::add_action))
        .route(
            "/v1/actions/{id}",
            axum::routing::patch(routes::goals::update_action),
        )
        .route(
            "/v1/actions/{id}/archive",
            post(routes::goals::archive_action),
        )
        // Ticks & Coin Ledger
        .route("/v1/ticks", get(routes::ticks::list_ticks))
        .route(
            "/v1/actions/{id}/tick",
            axum::routing::put(routes::ticks::upsert_tick).delete(routes::ticks::undo_tick),
        )
        .route("/v1/coins/ledger", get(routes::ticks::list_coin_ledger))
        // Todos
        .route(
            "/v1/todos",
            get(routes::todos::list_todos).post(routes::todos::create_todo),
        )
        .route(
            "/v1/todos/{id}",
            axum::routing::patch(routes::todos::update_todo).delete(routes::todos::delete_todo),
        )
        .route(
            "/v1/todos/{id}/complete",
            post(routes::todos::complete_todo),
        )
        .route("/v1/stats/daily", get(routes::stats::get_daily_stats))
        .route("/v1/stats/goals", get(routes::stats::get_goals_stats))
        .route("/v1/stats/radar", get(routes::stats::get_radar_stats))
        .route("/v1/stats/heatmap", get(routes::stats::get_heatmap_stats))
        .route("/v1/day-summary", get(routes::stats::get_day_summary))
        // Rewards
        .route(
            "/v1/rewards",
            get(routes::rewards::list_rewards).post(routes::rewards::create_reward),
        )
        .route(
            "/v1/rewards/price-suggestion",
            get(routes::rewards::get_price_suggestion),
        )
        .route(
            "/v1/rewards/redemptions",
            get(routes::rewards::list_redemptions),
        )
        .route(
            "/v1/rewards/{id}",
            axum::routing::patch(routes::rewards::update_reward),
        )
        .route(
            "/v1/rewards/{id}/archive",
            post(routes::rewards::archive_reward),
        )
        .route(
            "/v1/rewards/{id}/redeem",
            post(routes::rewards::redeem_reward).layer(DefaultBodyLimit::max(1024)),
        );

    let router = if expose_swagger {
        router.merge(
            SwaggerUi::new("/v1/swagger-ui").url("/v1/api-docs/openapi.json", ApiDoc::openapi()),
        )
    } else {
        router
    };

    router
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(Extension(app_state))
        .layer(middleware::from_fn(security_headers_middleware))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
}
