ALTER TABLE m1_devices ADD COLUMN platform TEXT
    CHECK (platform IN ('windows', 'linux', 'android', 'ios'));

ALTER TABLE sessions ADD COLUMN platform TEXT NOT NULL DEFAULT 'windows'
    CHECK (platform IN ('windows', 'linux', 'android', 'ios'));

-- Older releases sent no platform. Preserve their most recent valid sign-in per account.
WITH ranked AS (
    SELECT s.token_hash, row_number() OVER (
        PARTITION BY s.account_id
        ORDER BY (d.retired_at IS NULL AND COALESCE(d.active_until > now(), true)
                  AND d.epoch = (SELECT epoch FROM m1_feed) AND s.expires_at > now()) DESC,
                 s.expires_at DESC, s.token_hash
    ) AS rank
    FROM sessions s JOIN m1_devices d ON d.id = s.device_id
)
DELETE FROM sessions WHERE token_hash IN (SELECT token_hash FROM ranked WHERE rank > 1);

ALTER TABLE sessions ADD UNIQUE (account_id, platform);

CREATE TABLE qr_sign_ins (
    id UUID PRIMARY KEY,
    platform TEXT NOT NULL CHECK (platform IN ('windows', 'linux')),
    approve_hash BYTEA NOT NULL,
    poll_hash BYTEA NOT NULL,
    approved_token_hash BYTEA REFERENCES sessions (token_hash) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp() + interval '2 minutes'
);
CREATE INDEX qr_sign_ins_expiry ON qr_sign_ins (expires_at);
