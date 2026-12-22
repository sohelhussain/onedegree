-- Migration: 20261222000001_pending_registrations_alt_columns.sql
-- Description: Store alternate re-registration credentials in separate pending_* columns
-- so an unauthenticated duplicate register never overwrites a live pending registration.

ALTER TABLE pending_registrations
    ADD COLUMN IF NOT EXISTS pending_full_name VARCHAR(255),
    ADD COLUMN IF NOT EXISTS pending_password_hash VARCHAR(255),
    ADD COLUMN IF NOT EXISTS pending_token_hash VARCHAR(255) UNIQUE,
    ADD COLUMN IF NOT EXISTS pending_expires_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS pending_failed_attempts INT NOT NULL DEFAULT 0;
