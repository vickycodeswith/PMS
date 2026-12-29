-- Per-organization logo metadata (blob stored under workspace/{ws}/organization/{org}/logo).
ALTER TABLE organizations
    ADD COLUMN IF NOT EXISTS logo_type text,
    ADD COLUMN IF NOT EXISTS logo_at   bigint;
