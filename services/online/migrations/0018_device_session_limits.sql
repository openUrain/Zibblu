-- The old schema has no issued_at. Infer desktop issue or the last mobile
-- renewal from the original lifetime. Never reactivate an expired session.
ALTER TABLE sessions
    ADD COLUMN absolute_expires_at TIMESTAMPTZ NOT NULL
        DEFAULT statement_timestamp() + interval '8760 hours',
    ALTER COLUMN expires_at SET DEFAULT statement_timestamp() + interval '720 hours';

WITH legacy AS (
    SELECT s.token_hash, d.last_seen_at,
           s.expires_at - CASE WHEN s.platform IN ('android', 'ios')
               THEN interval '2160 hours' ELSE interval '168 hours' END AS baseline
    FROM sessions s JOIN m1_devices d ON d.id = s.device_id
    WHERE s.expires_at > statement_timestamp() AND d.retired_at IS NULL
      AND coalesce(d.active_until > statement_timestamp(), true)
)
UPDATE sessions s
SET absolute_expires_at = least(l.baseline, statement_timestamp()) + interval '8760 hours',
    expires_at = least(greatest(l.baseline, l.last_seen_at), statement_timestamp()) + interval '720 hours'
FROM legacy l WHERE s.token_hash = l.token_hash;
