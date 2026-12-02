-- Migration: 20261202000001_goals_and_actions_constraints.sql
-- Description: Add updated_at columns, coin_reward bounds (1..=50), and goal/action archive index

ALTER TABLE goals
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

ALTER TABLE daily_actions
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'chk_daily_actions_coin_reward'
    ) THEN
        ALTER TABLE daily_actions
        ADD CONSTRAINT chk_daily_actions_coin_reward CHECK (coin_reward BETWEEN 1 AND 50);
    END IF;
END $$;

CREATE INDEX IF NOT EXISTS idx_daily_actions_goal_archived
    ON daily_actions(goal_id, is_archived);
