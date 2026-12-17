# openUrain Account rollout (disabled by default)

## Existing Zibblu users

Migration 0015 keeps the existing account UUID, devices and product data. A first-time link is hands-free for the user, but only when an operator independently verifies and records the exact (Account subject, verified email, existing Zibblu UUID) tuple in openurain_legacy_owner_mappings. The expected issuer is always the main domain. If the old account has a verified recovery email it must agree. An independently verified tuple can also cover a legacy account without a recovery email. Email equality alone never authorizes a link, and a conflicting old user or revoked account is rejected. An established link uses immutable issuer/subject; email changes do not move it. No end user is prompted to claim anything.

## New Zibblu users

Registration at Account still follows its own invitation and email verification. The API does not substitute an OAuth claim for a Zibblu product invitation. The separate flag ZIBBLU_ACCOUNT_APPROVED_REGISTRATION=1 permits only an unused, unexpired, operator-approved exact subject/email in openurain_registration_approvals. An operator must verify product admission and confirm the owner has no old Zibblu account before inserting it. The transaction checks the legacy recovery/verified-import records again, creates a new UUID with an unknown random password (only its hash is retained), binds the Account subject and consumes the approval. No approved admission is present by default; an unapproved or conflicting email never creates a parallel account. Do not seed rows from someone typing an email or from the public invitation code.

## Exact client and callback requirements

| Client group | Optional env client ID | Candidate exact redirect URI |
| --- | --- | --- |
| Windows/Linux | ZIBBLU_ACCOUNT_OIDC_CLIENT_ID | http://127.0.0.1:18712/callback |
| iOS | ZIBBLU_ACCOUNT_OIDC_IOS_CLIENT_ID | https://zibblu-api.openurain.com/openurain/callback/ios |
| Android | ZIBBLU_ACCOUNT_OIDC_ANDROID_CLIENT_ID | https://zibblu-api.openurain.com/openurain/callback/android |

These are separate Native Public Client registrations (S256, no secret). The apex governance on both authority and relay currently needs explicit registrations per exact client/redirect pair; do not replace Stratide’s entry, accept a wildcard, weaken a callback, or publish private UserInfo/introspection. For ZITADEL desktop, register the client in a dedicated project with no other applications. Configure the independently verified project ID with `ZIBBLU_ACCOUNT_OIDC_DESKTOP_PROJECT_ID` in addition to the desktop client ID. With that option set, the verifier requires exactly the two distinct audience entries (desktop client ID and project ID, in either order) and `azp` equal to the desktop client ID; there is no singleton fallback. When the option is unset, desktop retains singleton validation; both mobile clients always use singleton validation. Enable the issuer’s per-app “User Info inside ID Token” option for this client. Before opening any Zibblu entry, inspect a real disposable sign-in for the exact configured audience, authorized party and signed verified email, without recording token values. Matches of origin, paths, state and PKCE happen in native code. Do not expose callback codes or verifier to JavaScript, logs, or telemetry.

The mobile delivery is headless: the typed client can create an in-memory transaction and finish a validated platform HTTPS App Link, but app manifest/entitlements and OS dispatch are not deployed. Before enabling mobile, add the app-link association files at the product domain with the exact Team ID/bundle ID and Android signing fingerprint for the intended release, register Universal Links/App Links only for the matching platform path, and exercise warm/cold starts, cancel, timeout and browser fallback on separately signed app builds. Do not replace those with unclaimed private URL schemes. If the OS doesn’t deliver the App Link, the fallback page may say to return to the app, but must not render/persist the callback query. Do not enable mobile IDs before this works.

## Operational gates

When no clients are configured, the endpoints return 404. The existing official Windows/Linux button is shown only when the desktop check returns success. Legacy auth is unchanged during this pilot. Ensure the finish/redeem/availability requests stay on the same API worker and that POST start/finish/redeem have rate limits. Request bodies, callback queries and token responses must never be logged. Validate incumbent UUID/device/history, rollback, Account revocation contract, and packaging before declaring a production migration complete; do not turn off mobile or desktop old sign-in based solely on these tests.

On upgrade, retain main's 0014_group_avatar_order.sql unchanged. The Account migrations are 0015 (identity binding) and 0016 (approved registration). Verify both a clean install and an upgrade from 0014 with a disposable database; the upgrade must keep existing account IDs, message ownership, and group member order.

To test the SQL fixture on a disposable PostgreSQL database with all migrations applied, run psql -v ON_ERROR_STOP=1 -f services/online/tests/openurain_legacy_binding.sql. It rolls back all synthetic records.

Run the retired-installation check on a fresh disposable PostgreSQL fixture with ZIBBLU_TEST_DATABASE_URL set: cargo test --locked -p zibblu-online --lib account_sign_in_recovers_retired_installation_once -- --ignored. In the packaged desktop client, switch between an Account profile and a second saved password or QR profile on the same server, then forget just one and confirm the other still opens its own history.
