use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "user_role", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    User,
    Subadmin,
    Admin,
}

impl Default for UserRole {
    fn default() -> Self {
        Self::User
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct User {
    pub id: Uuid,
    pub email: Option<String>,
    #[serde(skip_serializing)]
    pub password_hash: Option<String>,
    pub full_name: Option<String>,
    pub avatar_url: Option<String>,
    pub timezone: String,
    pub coin_balance: i32,
    pub email_verified_at: Option<DateTime<Utc>>,
    pub role: UserRole,
    pub is_premium: bool,
    pub premium_until: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub fn has_premium_fields(
    role: UserRole,
    is_premium: bool,
    premium_until: Option<DateTime<Utc>>,
) -> bool {
    if role == UserRole::Admin {
        return true;
    }
    if is_premium {
        match premium_until {
            None => true,
            Some(until) => until > Utc::now(),
        }
    } else {
        false
    }
}

pub fn has_premium(user: &User) -> bool {
    has_premium_fields(user.role, user.is_premium, user.premium_until)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UserResponse {
    pub id: Uuid,
    pub email: Option<String>,
    pub full_name: Option<String>,
    pub avatar_url: Option<String>,
    pub timezone: String,
    pub coin_balance: i32,
    pub role: UserRole,
    pub email_verified: bool,
    pub has_premium: bool,
}

impl From<User> for UserResponse {
    fn from(u: User) -> Self {
        let is_verified = u.email_verified_at.is_some();
        let premium = has_premium(&u);
        Self {
            id: u.id,
            email: u.email,
            full_name: u.full_name,
            avatar_url: u.avatar_url,
            timezone: u.timezone,
            coin_balance: u.coin_balance,
            role: u.role,
            email_verified: is_verified,
            has_premium: premium,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateUserRequest {
    pub timezone: Option<String>,
    pub full_name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuthResponse {
    pub access_token: String,
    pub expires_in: i64,
    pub user: UserResponse,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RefreshResponse {
    pub access_token: String,
    pub expires_in: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HomeSummaryResponse {
    pub date: NaiveDate,
    pub planned_minutes: i32,
    pub completed_minutes: i32,
}

pub const FREE_MAX_ACTIVE_GOALS: i64 = 3;
pub const FREE_MAX_ACTIVE_ACTIONS_PER_GOAL: i64 = 5;
pub const MIN_ACTION_MINUTES: i32 = 1;
pub const MAX_ACTION_MINUTES: i32 = 600;
pub const MIN_ACTION_COINS: i32 = 1;
pub const MAX_ACTION_COINS: i32 = 50;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Goal {
    pub id: Uuid,
    pub user_id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub start_date: NaiveDate,
    pub target_milestone_days: i32,
    pub color_hex: String,
    pub is_archived: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct DailyAction {
    pub id: Uuid,
    pub goal_id: Uuid,
    pub user_id: Uuid,
    pub title: String,
    pub duration_minutes: i32,
    pub coin_reward: i32,
    pub is_archived: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ActionResponse {
    pub id: Uuid,
    pub goal_id: Uuid,
    pub title: String,
    pub duration_minutes: i32,
    pub coin_reward: i32,
    pub is_archived: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<DailyAction> for ActionResponse {
    fn from(a: DailyAction) -> Self {
        Self {
            id: a.id,
            goal_id: a.goal_id,
            title: a.title,
            duration_minutes: a.duration_minutes,
            coin_reward: a.coin_reward,
            is_archived: a.is_archived,
            archived_at: a.archived_at,
            created_at: a.created_at,
            updated_at: a.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GoalProgress {
    pub total_actions: i32,
    pub completed_today: i32,
    pub planned_minutes_today: i32,
    pub completed_minutes_today: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GoalWithActionsResponse {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub start_date: NaiveDate,
    pub target_milestone_days: i32,
    pub color_hex: String,
    pub is_archived: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub actions: Vec<ActionResponse>,
    pub progress: GoalProgress,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateGoalActionInput {
    pub title: String,
    pub duration_minutes: i32,
    pub coin_reward: Option<i32>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateGoalRequest {
    pub title: String,
    pub description: Option<String>,
    pub target_milestone_days: Option<i32>,
    pub color_hex: Option<String>,
    #[serde(default)]
    pub actions: Vec<CreateGoalActionInput>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateGoalRequest {
    pub title: Option<String>,
    pub description: Option<String>,
    pub target_milestone_days: Option<i32>,
    pub color_hex: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddActionRequest {
    pub title: String,
    pub duration_minutes: i32,
    pub coin_reward: Option<i32>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateActionRequest {
    pub title: Option<String>,
    pub duration_minutes: Option<i32>,
    pub coin_reward: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TickStatus {
    Done,
    Missed,
}

impl TickStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Missed => "missed",
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpsertTickRequest {
    pub date: Option<NaiveDate>,
    pub status: TickStatus,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TickResponse {
    pub id: Uuid,
    pub action_id: Uuid,
    pub log_date: NaiveDate,
    pub status: String,
    pub coins_earned: i32,
    pub coin_balance: i32,
    pub completed_at: DateTime<Utc>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UndoTickResponse {
    pub action_id: Uuid,
    pub log_date: NaiveDate,
    pub coins_reversed: i32,
    pub coin_balance: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct CoinLedgerEntry {
    pub id: Uuid,
    pub amount: i32,
    pub ref_type: String,
    pub ref_id: Uuid,
    pub description: String,
    pub created_at: DateTime<Utc>,
}

pub const TODO_COIN_REWARD: i32 = 5;
pub const TODO_DAILY_PAID_CAP: i64 = 3;
pub const MAX_TODOS_PER_DAY: i64 = 100;
pub const MAX_OPEN_TODOS: i64 = 500;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct TodoItem {
    pub id: Uuid,
    pub user_id: Uuid,
    pub title: String,
    pub target_date: NaiveDate,
    pub is_completed: bool,
    pub completed_at: Option<DateTime<Utc>>,
    pub coin_reward: i32,
    pub coins_earned: i32,
    pub is_loop: bool,
    pub loop_source_id: Option<Uuid>,
    pub duration_minutes: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TodoResponse {
    pub id: Uuid,
    pub title: String,
    pub target_date: NaiveDate,
    pub origin_date: Option<NaiveDate>,
    pub is_completed: bool,
    pub completed_at: Option<DateTime<Utc>>,
    pub coin_reward: i32,
    pub coins_earned: i32,
    pub is_loop: bool,
    pub duration_minutes: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl TodoResponse {
    pub fn from_item(t: TodoItem, view_date: NaiveDate) -> Self {
        let origin_date = if t.target_date < view_date && !t.is_loop {
            Some(t.target_date)
        } else {
            None
        };
        Self {
            id: t.id,
            title: t.title,
            target_date: t.target_date,
            origin_date,
            is_completed: t.is_completed,
            completed_at: t.completed_at,
            coin_reward: t.coin_reward,
            coins_earned: t.coins_earned,
            is_loop: t.is_loop,
            duration_minutes: t.duration_minutes,
            created_at: t.created_at,
            updated_at: t.updated_at,
        }
    }
}

impl From<TodoItem> for TodoResponse {
    fn from(t: TodoItem) -> Self {
        let d = t.target_date;
        Self::from_item(t, d)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ListTodosResponse {
    pub date: NaiveDate,
    pub paid_today_count: i64,
    pub daily_coin_cap: i64,
    pub max_todos_per_day: i64,
    pub coin_balance: i32,
    pub todos: Vec<TodoResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompleteTodoResponse {
    pub todo: TodoResponse,
    pub paid_today_count: i64,
    pub coin_balance: i32,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTodoRequest {
    pub title: String,
    pub target_date: Option<NaiveDate>,
    pub duration_minutes: Option<i32>,
    pub is_loop: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTodoRequest {
    pub title: Option<String>,
    pub target_date: Option<NaiveDate>,
    pub duration_minutes: Option<i32>,
    pub is_loop: Option<bool>,
}

// --- Stats DTOs ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct DailyStatPoint {
    pub date: chrono::NaiveDate,
    pub planned_minutes: i32,
    pub done_minutes: i32,
    pub score: Option<f64>,
    pub moving_avg_7d: Option<f64>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct GoalDailySeries {
    pub goal_id: uuid::Uuid,
    pub goal_title: String,
    pub goal_color: String,
    pub days: Vec<DailyStatPoint>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct DailyStatsResponse {
    pub from: chrono::NaiveDate,
    pub to: chrono::NaiveDate,
    pub timezone: String,
    pub goal_id: Option<uuid::Uuid>,
    pub history_limited: bool,
    pub earliest_available: Option<chrono::NaiveDate>,
    pub days: Vec<DailyStatPoint>,
    pub goals: Vec<GoalDailySeries>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct GoalStatSummary {
    pub goal_id: uuid::Uuid,
    pub title: String,
    pub color: String,
    pub avg_score: Option<f64>,
    pub planned_minutes: i32,
    pub done_minutes: i32,
    pub active_days: i32,
    pub streak: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct GoalsStatsResponse {
    pub window_days: i32,
    pub history_limited: bool,
    pub earliest_available: Option<chrono::NaiveDate>,
    pub today_date: chrono::NaiveDate,
    pub today_planned_minutes: i32,
    pub today_done_minutes: i32,
    pub today_score: Option<f64>,
    pub current_streak: i32,
    pub longest_streak: i32,
    pub goals: Vec<GoalStatSummary>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct RadarActionStat {
    pub action_id: uuid::Uuid,
    pub title: String,
    pub days_active: i32,
    pub days_done: i32,
    pub rate: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct RadarStatsResponse {
    pub goal_id: uuid::Uuid,
    pub goal_title: String,
    pub goal_color: String,
    pub days: i32,
    pub minimum_actions: i32,
    pub sufficient_actions: bool,
    pub weakest_action: Option<RadarActionStat>,
    pub actions: Vec<RadarActionStat>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct HeatmapDay {
    pub date: chrono::NaiveDate,
    pub planned_minutes: i32,
    pub done_minutes: i32,
    pub score: Option<f64>,
    pub level: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct HeatmapStatsResponse {
    pub from: chrono::NaiveDate,
    pub to: chrono::NaiveDate,
    pub timezone: String,
    pub history_limited: bool,
    pub earliest_available: Option<chrono::NaiveDate>,
    pub days: Vec<HeatmapDay>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct DaySummaryResponse {
    pub date: chrono::NaiveDate,
    pub planned_actions: i32,
    pub done_actions: i32,
    pub planned_minutes: i32,
    pub done_minutes: i32,
    pub is_complete: bool,
    pub coins_earned_net: i32,
    pub streak_current: i32,
    pub course_days_total: i32,
    pub is_course_day: bool,
    pub next_stamp_day: Option<i32>,
    pub days_to_next_stamp: Option<i32>,
    pub previous_day_planned_minutes: i32,
    pub previous_day_done_minutes: i32,
}

// --- Rewards DTOs ---

pub const FREE_MAX_ACTIVE_REWARDS: i64 = 5;
pub const MIN_REWARD_PRICE_NO_ACTIONS: i32 = 10;
pub const MAX_REWARD_PRICE: i32 = 50_000;
pub const REWARD_RATE_LIMIT_PER_MIN: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RewardCategory {
    Food,
    Fun,
    Shopping,
    Rest,
    Custom,
}

impl RewardCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            RewardCategory::Food => "food",
            RewardCategory::Fun => "fun",
            RewardCategory::Shopping => "shopping",
            RewardCategory::Rest => "rest",
            RewardCategory::Custom => "custom",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "food" => RewardCategory::Food,
            "fun" => RewardCategory::Fun,
            "shopping" => RewardCategory::Shopping,
            "rest" => RewardCategory::Rest,
            _ => RewardCategory::Custom,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RewardResponse {
    pub id: Uuid,
    pub name: String,
    pub category: RewardCategory,
    pub price: i32,
    pub affordable: bool,
    pub coins_needed: i32,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ListRewardsResponse {
    pub rewards: Vec<RewardResponse>,
    pub coin_balance: i32,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateRewardRequest {
    pub name: String,
    pub category: RewardCategory,
    pub price: i32,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateRewardRequest {
    pub name: Option<String>,
    pub category: Option<RewardCategory>,
    pub price: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PriceSuggestionResponse {
    pub minimum: i32,
    pub planned_daily_coins: i32,
    pub average_daily_coins: f64,
    pub days_with_data: i64,
    pub used_fallback: bool,
    pub small: i32,
    pub medium: i32,
    pub big: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RewardRedemptionResponse {
    pub id: Uuid,
    pub reward_id: Uuid,
    pub reward_name: String,
    pub category: RewardCategory,
    pub cost_at_time: i32,
    pub idempotency_key: Uuid,
    pub redeemed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RedeemRewardResponse {
    pub redemption: RewardRedemptionResponse,
    pub coin_balance: i32,
    pub replayed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ListRedemptionsResponse {
    pub redemptions: Vec<RewardRedemptionResponse>,
    pub limit: i64,
    pub offset: i64,
}
