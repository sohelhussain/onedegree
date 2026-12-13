-- Migration: 20261211000001_rewards_archived_consistency.sql
-- Description: Backfill rewards archived state so is_archived and archived_at agree, enforce CHECK constraint, and align active index predicate

UPDATE rewards
SET archived_at = now()
WHERE is_archived = TRUE AND archived_at IS NULL;

UPDATE rewards
SET is_archived = TRUE
WHERE archived_at IS NOT NULL AND is_archived = FALSE;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'chk_rewards_archived_consistency'
    ) THEN
        ALTER TABLE rewards
            ADD CONSTRAINT chk_rewards_archived_consistency
            CHECK (is_archived = (archived_at IS NOT NULL));
    END IF;
END $$;

DROP INDEX IF EXISTS idx_rewards_user_active_created;
CREATE INDEX IF NOT EXISTS idx_rewards_user_active_created
    ON rewards(user_id, created_at DESC, id DESC)
    WHERE archived_at IS NULL;
