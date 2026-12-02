-- Migration: 20261202000003_todos_loop_and_ledger_date.sql
-- Description: Add loop support and duration_minutes to todos, and award_date to coin_transactions for daily cap tracking

ALTER TABLE todos
    ADD COLUMN IF NOT EXISTS is_loop BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS loop_source_id UUID REFERENCES todos(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS duration_minutes INTEGER NOT NULL DEFAULT 10 CHECK (duration_minutes BETWEEN 1 AND 600),
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE UNIQUE INDEX IF NOT EXISTS uq_todos_loop_source_date
    ON todos(user_id, loop_source_id, target_date)
    WHERE loop_source_id IS NOT NULL;

ALTER TABLE coin_transactions
    ADD COLUMN IF NOT EXISTS award_date DATE;

CREATE INDEX IF NOT EXISTS idx_coin_transactions_todo_cap
    ON coin_transactions(user_id, ref_type, award_date);
