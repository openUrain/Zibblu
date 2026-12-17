-- Run against a disposable database with migrations applied; never production.
BEGIN;
INSERT INTO accounts(id,handle,password_hash,recovery_email) VALUES
    ('c5bc4100-dd93-4359-b81d-557c395ca301','oidc_fixture_a','not-a-real-password-hash','one@example.test'),
    ('c5bc4100-dd93-4359-b81d-557c395ca302','oidc_fixture_b','not-a-real-password-hash',NULL),
    ('c5bc4100-dd93-4359-b81d-557c395ca303','oidc_fixture_c','not-a-real-password-hash','three@example.test');
INSERT INTO openurain_legacy_owner_mappings(email,account_id) VALUES
    ('one@example.test','c5bc4100-dd93-4359-b81d-557c395ca302');
DO $$
DECLARE
    a UUID := 'c5bc4100-dd93-4359-b81d-557c395ca301';
    b UUID := 'c5bc4100-dd93-4359-b81d-557c395ca302';
    issuer TEXT := 'https://openurain.com';
BEGIN
    BEGIN
        PERFORM link_openurain_legacy_account(issuer, 'first', 'one@example.test', true);
        RAISE EXCEPTION 'Cross-account conflict succeeded';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    DELETE FROM openurain_legacy_owner_mappings WHERE account_id = b;
    INSERT INTO openurain_legacy_owner_mappings VALUES ('two@example.test',b);
    BEGIN
        PERFORM link_openurain_legacy_account(issuer, 'first', 'one@example.test', false);
        RAISE EXCEPTION 'Unverified email succeeded';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        PERFORM link_openurain_legacy_account('https://account.openurain.com','first','one@example.test',true);
        RAISE EXCEPTION 'Wrong issuer succeeded';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    IF link_openurain_legacy_account(issuer,'first','One@EXAMPLE.TEST',true) IS DISTINCT FROM a
       OR link_openurain_legacy_account(issuer,'second','two@example.test',true) IS DISTINCT FROM b THEN
        RAISE EXCEPTION 'Legacy UUID not preserved';
    END IF;
    IF link_openurain_legacy_account(issuer,'first','three@example.test',true) IS DISTINCT FROM a THEN
        RAISE EXCEPTION 'Email change moved the binding';
    END IF;
    IF link_openurain_legacy_account(issuer,'missing','missing@example.test',true) IS NOT NULL THEN
        RAISE EXCEPTION 'Unmapped email linked';
    END IF;
    BEGIN
        PERFORM link_openurain_legacy_account(issuer,'other','one@example.test',true);
        RAISE EXCEPTION 'Second identity acquired legacy data';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    UPDATE accounts SET revoked_at=clock_timestamp() WHERE id=a;
    BEGIN
        PERFORM link_openurain_legacy_account(issuer,'first','one@example.test',true);
        RAISE EXCEPTION 'Revoked account accepted';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
END
$$;
ROLLBACK;
