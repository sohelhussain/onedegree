export interface User {
  id: string;
  email: string | null;
  full_name: string | null;
  avatar_url: string | null;
  timezone: string;
  coin_balance: number;
  role?: "user" | "subadmin" | "admin";
  email_verified?: boolean;
  has_premium?: boolean;
}

export interface AuthResponse {
  access_token: string;
  expires_in: number;
  user: User;
}

export interface RefreshResponse {
  access_token: string;
  expires_in: number;
}

export interface MessageResponse {
  message: string;
}

export interface ApiErrorResponse {
  error: {
    code: string;
    message: string;
  };
}

export interface ActionItem {
  id: string;
  goal_id: string;
  title: string;
  duration_minutes: number;
  coin_reward: number;
  is_archived: boolean;
  archived_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface GoalProgress {
  total_actions: number;
  completed_today: number;
  planned_minutes_today: number;
  completed_minutes_today: number;
}

export interface GoalWithActions {
  id: string;
  title: string;
  description: string | null;
  start_date: string;
  target_milestone_days: number;
  color_hex: string;
  is_archived: boolean;
  archived_at: string | null;
  created_at: string;
  updated_at: string;
  actions: ActionItem[];
  progress: GoalProgress;
}

export interface CreateGoalActionPayload {
  title: string;
  duration_minutes: number;
  coin_reward?: number;
}

export interface CreateGoalPayload {
  title: string;
  description?: string;
  target_milestone_days?: number;
  color_hex?: string;
  actions: CreateGoalActionPayload[];
}

export interface UpdateGoalPayload {
  title?: string;
  description?: string;
  target_milestone_days?: number;
  color_hex?: string;
}

export interface AddActionPayload {
  title: string;
  duration_minutes: number;
  coin_reward?: number;
}

export interface UpdateActionPayload {
  title?: string;
  duration_minutes?: number;
  coin_reward?: number;
}

export type TickStatus = "done" | "missed";

export interface TickItem {
  id: string;
  action_id: string;
  log_date: string;
  status: TickStatus | string;
  coins_earned: number;
  coin_balance: number;
  completed_at: string;
  notes: string | null;
}

export interface UndoTickResponse {
  action_id: string;
  log_date: string;
  coins_reversed: number;
  coin_balance: number;
}

export interface CoinLedgerEntry {
  id: string;
  amount: number;
  ref_type: string;
  ref_id: string;
  description: string;
  created_at: string;
}

export interface TodoItem {
  id: string;
  title: string;
  target_date: string;
  origin_date?: string | null;
  is_completed: boolean;
  completed_at: string | null;
  coin_reward: number;
  coins_earned: number;
  is_loop: boolean;
  duration_minutes: number;
  created_at: string;
  updated_at: string;
}

export interface ListTodosResponse {
  date: string;
  paid_today_count: number;
  daily_coin_cap: number;
  max_todos_per_day: number;
  coin_balance: number;
  todos: TodoItem[];
}

export interface CompleteTodoResponse {
  todo: TodoItem;
  paid_today_count: number;
  coin_balance: number;
}

export interface CreateTodoPayload {
  title: string;
  target_date?: string;
  duration_minutes?: number;
  is_loop?: boolean;
}

export interface UpdateTodoPayload {
  title?: string;
  target_date?: string;
  duration_minutes?: number;
  is_loop?: boolean;
}


export interface DailyStatPoint {
  date: string;
  planned_minutes: number;
  done_minutes: number;
  score: number | null;
  moving_avg_7d: number | null;
}

export interface GoalDailySeries {
  goal_id: string;
  goal_title: string;
  goal_color: string;
  days: DailyStatPoint[];
}

export interface DailyStatsResponse {
  from: string;
  to: string;
  timezone: string;
  goal_id: string | null;
  history_limited: boolean;
  earliest_available: string | null;
  days: DailyStatPoint[];
  goals: GoalDailySeries[];
}

export interface GoalStatSummary {
  goal_id: string;
  title: string;
  color: string;
  avg_score: number | null;
  planned_minutes: number;
  done_minutes: number;
  active_days: number;
  streak: number;
}

export interface GoalsStatsResponse {
  window_days: number;
  history_limited: boolean;
  earliest_available: string | null;
  today_date: string;
  today_planned_minutes: number;
  today_done_minutes: number;
  today_score: number | null;
  current_streak: number;
  longest_streak: number;
  goals: GoalStatSummary[];
}

export interface RadarActionStat {
  action_id: string;
  title: string;
  days_active: number;
  days_done: number;
  rate: number;
}

export interface RadarStatsResponse {
  goal_id: string;
  goal_title: string;
  goal_color: string;
  days: number;
  minimum_actions: number;
  sufficient_actions: boolean;
  weakest_action: RadarActionStat | null;
  actions: RadarActionStat[];
}

export interface HeatmapDay {
  date: string;
  planned_minutes: number;
  done_minutes: number;
  score: number | null;
  level: number;
}

export interface HeatmapStatsResponse {
  from: string;
  to: string;
  timezone: string;
  history_limited: boolean;
  earliest_available: string | null;
  days: HeatmapDay[];
}

export interface DaySummaryResponse {
  date: string;
  planned_actions: number;
  done_actions: number;
  planned_minutes: number;
  done_minutes: number;
  is_complete: boolean;
  coins_earned_net: number;
  streak_current: number;
  course_days_total: number;
  is_course_day: boolean;
  next_stamp_day: number | null;
  days_to_next_stamp: number | null;
  previous_day_planned_minutes: number;
  previous_day_done_minutes: number;
}

export type RewardCategory = "food" | "fun" | "shopping" | "rest" | "custom";

export interface RewardItem {
  id: string;
  name: string;
  category: RewardCategory;
  price: number;
  affordable: boolean;
  coins_needed: number;
  archived_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface ListRewardsResponse {
  rewards: RewardItem[];
  coin_balance: number;
}

export interface CreateRewardRequest {
  name: string;
  category: RewardCategory;
  price: number;
}

export interface UpdateRewardRequest {
  name?: string;
  category?: RewardCategory;
  price?: number;
}

export interface PriceSuggestionResponse {
  minimum: number;
  planned_daily_coins: number;
  average_daily_coins: number;
  days_with_data: number;
  used_fallback: boolean;
  small: number;
  medium: number;
  big: number;
}

export interface RewardRedemptionItem {
  id: string;
  reward_id: string;
  reward_name: string;
  category: RewardCategory;
  cost_at_time: number;
  idempotency_key: string;
  redeemed_at: string;
}

export interface RedeemRewardResponse {
  redemption: RewardRedemptionItem;
  coin_balance: number;
  replayed: boolean;
}

export interface ListRedemptionsResponse {
  redemptions: RewardRedemptionItem[];
  limit: number;
  offset: number;
}
