-- Public admission is called only by the Account callback when explicitly enabled.
-- Keep the existing subject/email ledger and one-time account creation transaction.
CREATE FUNCTION provision_public_openurain_account(p_issuer TEXT, p_subject TEXT, p_email TEXT, p_verified BOOLEAN, p_id UUID, p_password_hash TEXT)
RETURNS UUID LANGUAGE plpgsql AS $$
DECLARE
    address TEXT := lower(btrim(p_email) COLLATE "C");
    admission_expires_at TIMESTAMPTZ := clock_timestamp() + interval '5 minutes';
    provisioned UUID;
BEGIN
    IF p_issuer IS DISTINCT FROM 'https://openurain.com' OR p_verified IS DISTINCT FROM TRUE
       OR p_subject IS NULL OR length(p_subject) NOT BETWEEN 1 AND 255 OR btrim(p_subject) = ''
       OR address IS NULL OR length(address) > 254
       OR address !~ '^[^@[:space:]]+@[^@[:space:]]+$' OR p_id IS NULL
       OR p_password_hash IS NULL OR p_password_hash NOT LIKE '$argon2id$%' THEN
        RETURN NULL;
    END IF;

    INSERT INTO openurain_registration_approvals AS existing (subject, email, expires_at)
        VALUES (p_subject, address, admission_expires_at)
        ON CONFLICT (subject) DO UPDATE
        SET expires_at = greatest(existing.expires_at, EXCLUDED.expires_at)
        WHERE existing.used_by IS NULL AND existing.email = EXCLUDED.email;
    IF NOT FOUND THEN RETURN NULL; END IF;

    -- Keep legacy imports and recovery-email writes from racing the new account decision.
    -- Match the existing provision function's admission-row then accounts lock order.
    LOCK TABLE accounts IN SHARE ROW EXCLUSIVE MODE;
    LOCK TABLE openurain_legacy_owner_mappings IN SHARE MODE;
    provisioned := provision_approved_openurain_account(
        p_issuer, p_subject, address, p_verified, p_id, p_password_hash
    );
    IF provisioned IS NULL THEN
        -- Never leave an unconsumed public admission that an approved-only deployment could reuse.
        RAISE check_violation USING MESSAGE = 'Account admission unavailable';
    END IF;
    RETURN provisioned;
END
$$;
