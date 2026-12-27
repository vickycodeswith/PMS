-- Registration, e-mail verification and safer administrative invitations.
-- Existing active accounts stay usable: their address is considered verified.
ALTER TABLE users ADD COLUMN IF NOT EXISTS email_verified_at timestamptz;
ALTER TABLE users ADD COLUMN IF NOT EXISTS must_change_password boolean NOT NULL DEFAULT false;

UPDATE users
   SET email_verified_at = COALESCE(last_login_at, created_at)
 WHERE status = 'active' AND email_verified_at IS NULL;

CREATE INDEX IF NOT EXISTS user_links_user_kind ON user_links (user_id, kind);
CREATE INDEX IF NOT EXISTS users_email_lower ON users (lower(email)) WHERE email IS NOT NULL;
