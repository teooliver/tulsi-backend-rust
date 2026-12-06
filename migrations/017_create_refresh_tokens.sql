-- Long-lived refresh tokens behind the short-lived access JWTs. Only a SHA-256
-- hash of each token is stored. Deleting a user removes their refresh tokens.
--
-- used_at:    set when the token is exchanged at /auth/refresh. Each token works
--             once; presenting a used token again means it was probably stolen,
--             so every token of that user is revoked.
-- revoked_at: set by logout, logout-all, or that reuse response.
CREATE TABLE IF NOT EXISTS refresh_tokens (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_refresh_tokens_user_id ON refresh_tokens(user_id);
