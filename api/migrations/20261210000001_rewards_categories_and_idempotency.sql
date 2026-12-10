-- Migration: 20261210000001_rewards_categories_and_idempotency.sql
-- Description: Extend rewards with category/updated_at/bounds and reward_redemptions with per-user idempotency_key

ALTER TABLE rewards
    ADD COLUMN IF NOT EXISTS category VARCHAR(16) NOT NULL DEFAULT 'custom',
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'chk_rewards_category'
    ) THEN
        ALTER TABLE rewards
            ADD CONSTRAINT chk_rewards_category
            CHECK (category IN ('food', 'fun', 'shopping', 'rest', 'custom'));
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'chk_rewards_coin_cost_max'
    ) THEN
        ALTER TABLE rewards
            ADD CONSTRAINT chk_rewards_coin_cost_max
            CHECK (coin_cost BETWEEN 1 AND 50000);
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'chk_rewards_title_length'
    ) THEN
        ALTER TABLE rewards
            ADD CONSTRAINT chk_rewards_title_length
            CHECK (char_length(btrim(title)) BETWEEN 1 AND 60);
    END IF;
END $$;

ALTER TABLE reward_redemptions
    ADD COLUMN IF NOT EXISTS idempotency_key UUID;

UPDATE reward_redemptions
SET idempotency_key = gen_random_uuid()
WHERE idempotency_key IS NULL;

ALTER TABLE reward_redemptions
    ALTER COLUMN idempotency_key SET NOT NULL;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'uq_reward_redemptions_user_idem'
    ) THEN
        ALTER TABLE reward_redemptions
            ADD CONSTRAINT uq_reward_redemptions_user_idem
            UNIQUE (user_id, idempotency_key);
    END IF;
END $$;

CREATE INDEX IF NOT EXISTS idx_rewards_user_active_created
    ON rewards(user_id, created_at DESC, id DESC)
    WHERE archived_at IS NULL AND is_archived = FALSE;

CREATE INDEX IF NOT EXISTS idx_coin_transactions_user_ref_created
    ON coin_transactions(user_id, ref_type, created_at DESC)
    WHERE amount > 0;
