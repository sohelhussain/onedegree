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
