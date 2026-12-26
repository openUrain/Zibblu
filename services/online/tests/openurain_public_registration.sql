-- Run only against a disposable database with migrations applied.
BEGIN;
INSERT INTO accounts(id, handle, password_hash, recovery_email) VALUES
    ('f4a73bb6-0a2c-46fc-944c-b31df488aa01', 'oidc_existing_fixture', 'synthetic', 'old@example.test'),
    ('f4a73bb6-0a2c-46fc-944c-b31df488aa02', 'oidc_unmapped_fixture', 'synthetic', 'unmapped@example.test');
INSERT INTO openurain_legacy_owner_mappings(email, subject, account_id) VALUES
    ('old@example.test', 'incumbent', 'f4a73bb6-0a2c-46fc-944c-b31df488aa01');

DO $$
DECLARE
    issuer TEXT := 'https://openurain.com';
    sentinel TEXT := '$argon2id$syntheticfixture';
    old_id UUID := 'f4a73bb6-0a2c-46fc-944c-b31df488aa01';
    new_id UUID := 'f4a73bb6-0a2c-46fc-944c-b31df488aa03';
    other_id UUID := 'ab673bb6-0a2c-46fc-944c-b31df488aa04';
BEGIN
    IF provision_public_openurain_account(issuer,'public','new@example.test',false,new_id,sentinel) IS NOT NULL
       OR provision_public_openurain_account(issuer,'public','new@example.test',NULL,new_id,sentinel) IS NOT NULL
       OR provision_public_openurain_account(issuer,'public','invalid',true,new_id,sentinel) IS NOT NULL
       OR EXISTS (SELECT 1 FROM openurain_registration_approvals WHERE subject='public') THEN
        RAISE EXCEPTION 'Unverified or invalid identity provisioned';
    END IF;

    IF link_openurain_legacy_account(issuer,'incumbent','OLD@example.test',true) IS DISTINCT FROM old_id
       OR link_openurain_legacy_account(issuer,'incumbent','other@example.test',true) IS DISTINCT FROM old_id
       OR (SELECT handle FROM accounts WHERE id=old_id) IS DISTINCT FROM 'oidc_existing_fixture' THEN
        RAISE EXCEPTION 'Established identity did not retain its legacy UUID and handle';
    END IF;
    BEGIN
        PERFORM provision_public_openurain_account(issuer,'other-legacy','unmapped@example.test',true,other_id,sentinel);
        RAISE EXCEPTION 'Existing recovery address allocated a second account';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    BEGIN
        PERFORM provision_public_openurain_account(issuer,'impostor','old@example.test',true,other_id,sentinel);
        RAISE EXCEPTION 'Legacy ownership conflict allocated a second account';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    IF EXISTS (SELECT 1 FROM openurain_registration_approvals WHERE subject IN ('other-legacy','impostor')) THEN
        RAISE EXCEPTION 'Failed public admission left an approval';
    END IF;

    IF provision_public_openurain_account(issuer,'public',' New@EXAMPLE.test ',true,new_id,sentinel) IS DISTINCT FROM new_id THEN
        RAISE EXCEPTION 'Verified public account did not provision';
    END IF;
    IF (SELECT handle FROM accounts WHERE id=new_id) !~ '^open_[0-9]{9}$' THEN
        RAISE EXCEPTION 'Public ID does not use the random nine digit format';
    END IF;
    IF link_openurain_legacy_account(issuer,'public','new@example.test',true) IS DISTINCT FROM new_id
       OR (SELECT used_by FROM openurain_registration_approvals WHERE subject='public' AND email='new@example.test') IS DISTINCT FROM new_id
       OR EXISTS (SELECT 1 FROM accounts WHERE id=new_id AND recovery_email IS NOT NULL) THEN
        RAISE EXCEPTION 'Public admission was not retained or altered recovery';
    END IF;
    IF provision_public_openurain_account(issuer,'public','new@example.test',true,other_id,sentinel) IS NOT NULL
       OR provision_public_openurain_account(issuer,'public','elsewhere@example.test',true,other_id,sentinel) IS NOT NULL THEN
        RAISE EXCEPTION 'Bound subject provisioned a second account';
    END IF;
    BEGIN
        PERFORM provision_public_openurain_account(issuer,'same-email','NEW@example.test',true,other_id,sentinel);
        RAISE EXCEPTION 'Verified email provisioned a second subject';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    IF EXISTS (SELECT 1 FROM accounts WHERE id=other_id) THEN
        RAISE EXCEPTION 'Duplicate created an account';
    END IF;

    IF provision_approved_openurain_account(issuer,'operator-only','operator@example.test',true,other_id,sentinel) IS NOT NULL THEN
        RAISE EXCEPTION 'Public provision changed operator-only defaults';
    END IF;
    INSERT INTO openurain_registration_approvals(subject, email, expires_at) VALUES
        ('operator-only','operator@example.test',clock_timestamp()+interval '5 minutes');
    IF provision_approved_openurain_account(issuer,'operator-only','operator@example.test',true,other_id,sentinel) IS DISTINCT FROM other_id THEN
        RAISE EXCEPTION 'Existing operator-approved provision broke';
    END IF;
END
$$;
ROLLBACK;
