-- Existing accounts can edit their public ID immediately. The unique index
-- on lower(handle COLLATE "C") transfers the name on commit, without aliases.
ALTER TABLE accounts ADD COLUMN public_id_changed_at TIMESTAMPTZ;

CREATE OR REPLACE FUNCTION provision_approved_openurain_account(p_issuer TEXT, p_subject TEXT, p_email TEXT, p_verified BOOLEAN, p_id UUID, p_password_hash TEXT)
RETURNS UUID LANGUAGE plpgsql AS $$
DECLARE
    candidate TEXT;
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

    -- Serialize admission with legacy email recovery and public ID edits.
    LOCK TABLE accounts IN SHARE ROW EXCLUSIVE MODE;
    IF EXISTS (SELECT 1 FROM accounts WHERE recovery_email = address)
       OR EXISTS (SELECT 1 FROM openurain_legacy_owner_mappings WHERE email = address OR subject = p_subject)
       OR EXISTS (SELECT 1 FROM openurain_account_identities WHERE issuer = p_issuer AND subject = p_subject) THEN
        RAISE unique_violation USING MESSAGE = 'Account already exists or an import is pending';
    END IF;
    FOR attempt IN 1..16 LOOP
        candidate := 'open_' || lpad(floor(random() * 1000000000)::bigint::text, 9, '0');
        INSERT INTO accounts (id, handle, password_hash)
            VALUES (p_id, candidate, p_password_hash)
            ON CONFLICT DO NOTHING;
        EXIT WHEN FOUND;
        IF attempt = 16 THEN
            RAISE unique_violation USING MESSAGE = 'Could not allocate a public ID';
        END IF;
    END LOOP;
    INSERT INTO openurain_account_identities (issuer, subject, account_id) VALUES (p_issuer, p_subject, p_id);
    UPDATE openurain_registration_approvals SET used_by = p_id WHERE subject = p_subject;
    RETURN p_id;
END
$$;
