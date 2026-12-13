-- Indexes supporting stats queries over goals, daily_actions, and action_logs.
CREATE INDEX IF NOT EXISTS idx_goals_user_created
    ON goals (user_id, created_at);

CREATE INDEX IF NOT EXISTS idx_daily_actions_user_goal_created
    ON daily_actions (user_id, goal_id, created_at);

CREATE INDEX IF NOT EXISTS idx_action_logs_user_date_status
    ON action_logs (user_id, log_date, status);
