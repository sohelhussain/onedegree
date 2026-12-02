-- Migration: 20261202000002_ticks_and_timezone_guards.sql
-- Description: Add timezone change and coin award date guards on users to prevent second-today timezone exploits

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS timezone_updated_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_coin_award_date DATE,
    ADD COLUMN IF NOT EXISTS last_coin_award_at TIMESTAMPTZ;

CREATE INDEX IF NOT EXISTS idx_action_logs_user_action_date
    ON action_logs(user_id, action_id, log_date);
