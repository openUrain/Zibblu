-- Product admission is independent of Account registration.
-- The operator inserts a one-time approval only after verifying invitation policy
-- and that the person has no existing legacy Zibblu account.
CREATE TABLE openurain_registration_approvals (
    subject TEXT PRIMARY KEY CHECK (length(subject) BETWEEN 1 AND 255),
    email TEXT NOT NULL UNIQUE CHECK (email = lower(btrim(email) COLLATE "C") AND length(email) BETWEEN 3 AND 254),
    expires_at TIMESTAMPTZ NOT NULL,
    used_by UUID UNIQUE REFERENCES accounts(id) ON DELETE RESTRICT
);

CREATE FUNCTION provision_approved_openurain_account(p_issuer TEXT, p_subject TEXT, p_email TEXT, p_verified BOOLEAN, p_id UUID, p_password_hash TEXT)
RETURNS UUID LANGUAGE plpgsql AS $$
DECLARE
    approval openurain_registration_approvals%ROWTYPE;
    address TEXT := lower(btrim(p_email) COLLATE "C");
BEGIN
    IF p_issuer IS DISTINCT FROM 'https://openurain.com' OR p_verified IS DISTINCT FROM TRUE
       OR p_subject IS NULL OR address IS NULL OR p_id IS NULL OR
       p_password_hash IS NULL OR p_password_hash NOT LIKE '$argon2id$%' THEN
        RETURN NULL;
    END IF;
    SELECT * INTO approval FROM openurain_registration_approvals
        WHERE subject = p_subject AND email = address AND expires_at > clock_timestamp()
            AND used_by IS NULL FOR UPDATE;
    IF NOT FOUND THEN RETURN NULL; END IF;

    -- Reserve the namespace against concurrent legacy recovery changes. This path is
    -- explicitly enabled only for one-by-one operator-approved admissions.
    LOCK TABLE accounts IN SHARE ROW EXCLUSIVE MODE;
    IF EXISTS (SELECT 1 FROM accounts WHERE recovery_email = address)
       OR EXISTS (SELECT 1 FROM openurain_legacy_owner_mappings WHERE email = address OR subject = p_subject)
       OR EXISTS (SELECT 1 FROM openurain_account_identities WHERE issuer = p_issuer AND subject = p_subject) THEN
        RAISE unique_violation USING MESSAGE = 'Account already exists or an import is pending';
    END IF;
    INSERT INTO accounts (id, handle, password_hash) VALUES
        (p_id, 'ou_' || substr(replace(p_id::text, '-', ''), 1, 29), p_password_hash);
    INSERT INTO openurain_account_identities (issuer, subject, account_id) VALUES (p_issuer, p_subject, p_id);
    UPDATE openurain_registration_approvals SET used_by = p_id WHERE subject = p_subject;
    RETURN p_id;
END
$$;
