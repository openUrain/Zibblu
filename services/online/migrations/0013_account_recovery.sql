ALTER TABLE accounts ADD COLUMN recovery_email TEXT UNIQUE;

CREATE TABLE account_recovery_codes (
    account_id UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    purpose TEXT NOT NULL CHECK (purpose IN ('bind', 'reset')),
    email TEXT NOT NULL,
    nonce UUID NOT NULL,
    code_mac BYTEA,
    grant_hash BYTEA UNIQUE,
    attempts SMALLINT NOT NULL DEFAULT 0,
    sent BOOLEAN NOT NULL DEFAULT FALSE,
    issued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    expires_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (account_id, purpose),
    CHECK ((code_mac IS NOT NULL) <> (grant_hash IS NOT NULL))
);

CREATE TABLE account_recovery_limits (
    key BYTEA PRIMARY KEY,
    attempts INTEGER NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX account_recovery_codes_expiry ON account_recovery_codes (expires_at);
CREATE INDEX account_recovery_limits_expiry ON account_recovery_limits (expires_at);
