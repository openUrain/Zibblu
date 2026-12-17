-- Additive Account identity bindings. Existing account UUIDs and their data stay intact.
CREATE TABLE openurain_account_identities (
    issuer TEXT NOT NULL CHECK (issuer = 'https://openurain.com'),
    subject TEXT NOT NULL CHECK (length(subject) BETWEEN 1 AND 255),
    account_id UUID NOT NULL UNIQUE REFERENCES accounts(id) ON DELETE RESTRICT,
    linked_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (issuer, subject)
);

-- Required for every automatic legacy link. Populate only from an
-- independently verified owner mapping, never from a request or an email guess.
CREATE TABLE openurain_legacy_owner_mappings (
    email TEXT PRIMARY KEY CHECK (email = lower(btrim(email) COLLATE "C") AND length(email) BETWEEN 3 AND 254),
    subject TEXT NOT NULL UNIQUE CHECK (length(subject) BETWEEN 1 AND 255),
    account_id UUID NOT NULL UNIQUE REFERENCES accounts(id) ON DELETE RESTRICT
);

-- Internal SQL only: call after independent OIDC signature, issuer, audience,
-- expiry and nonce validation, with the claims from that same verified identity.
-- NULL means no eligible legacy account; conflicts and revoked accounts fail closed.
CREATE FUNCTION link_openurain_legacy_account(p_issuer TEXT, p_subject TEXT, p_email TEXT, p_verified BOOLEAN)
RETURNS UUID LANGUAGE plpgsql AS $$
DECLARE
    candidate UUID;
    mapped UUID;
    recovered UUID;
    address TEXT;
BEGIN
    IF p_issuer IS DISTINCT FROM 'https://openurain.com' OR p_subject IS NULL
       OR length(p_subject) NOT BETWEEN 1 AND 255 OR btrim(p_subject) = '' THEN
        RAISE check_violation USING MESSAGE = 'Invalid Account identity';
    END IF;

    -- Stable identity always wins after the first successful link.
    SELECT account_id INTO candidate FROM openurain_account_identities
        WHERE issuer = p_issuer AND subject = p_subject;
    IF candidate IS NOT NULL THEN
        PERFORM 1 FROM accounts WHERE id = candidate AND revoked_at IS NULL FOR UPDATE;
        IF NOT FOUND THEN RAISE check_violation USING MESSAGE = 'Account binding unavailable'; END IF;
        RETURN candidate;
    END IF;

    address := lower(btrim(p_email) COLLATE "C");
    IF p_verified IS DISTINCT FROM TRUE OR address IS NULL OR length(address) > 254
       OR address !~ '^[^@[:space:]]+@[^@[:space:]]+$' THEN
        RAISE check_violation USING MESSAGE = 'Verified email required';
    END IF;

    SELECT account_id INTO mapped FROM openurain_legacy_owner_mappings
        WHERE email = address AND subject = p_subject FOR UPDATE;
    IF mapped IS NULL THEN RETURN NULL; END IF;
    SELECT id INTO recovered FROM accounts WHERE recovery_email = address FOR UPDATE;
    IF mapped IS NOT NULL AND recovered IS NOT NULL AND mapped <> recovered THEN
        RAISE unique_violation USING MESSAGE = 'Legacy Account routes conflict';
    END IF;
    candidate := coalesce(recovered, mapped);
    IF candidate IS NULL THEN RETURN NULL; END IF;

    -- An operator mapping must never override a different verified recovery email.
    PERFORM 1 FROM accounts WHERE id = candidate AND revoked_at IS NULL
        AND (recovery_email IS NULL OR recovery_email = address) FOR UPDATE;
    IF NOT FOUND THEN RAISE check_violation USING MESSAGE = 'Account binding unavailable'; END IF;

    INSERT INTO openurain_account_identities(issuer, subject, account_id)
        VALUES (p_issuer, p_subject, candidate) ON CONFLICT (issuer, subject) DO NOTHING;
    IF NOT EXISTS (SELECT 1 FROM openurain_account_identities
        WHERE issuer = p_issuer AND subject = p_subject AND account_id = candidate) THEN
        RAISE unique_violation USING MESSAGE = 'Account binding conflict';
    END IF;
    RETURN candidate;
END
$$;
