# openUrain Account sign-in

The official Windows service uses a browser login with PKCE. Registration and password recovery belong to openUrain Account. The official server no longer shows the legacy password button. The password API, self-hosted sign-in, existing sessions and QR sign-in are unchanged. Saved cards display a nickname from the protected session store. Cards without a nickname use a neutral label until the next authenticated sync. A saved, valid device session does not time out after inactivity or one year. Sign out or revoke lost devices. A previously expired session stays expired. Short-lived grants for links, login handoffs and local private sessions keep their deadlines.

AI permission is a revocable Gateway decision independent from the Account login lifetime. The current issuer policy allows refresh for up to 3,650 days. Old refresh grants may retain a shorter deadline. Sign in again to request the additional Gateway audience and offline access. Mobile login remains off without distinct registrations, signed apps and verified links.

## Existing Zibblu users

Migration 0015 keeps the existing account UUID, devices and product data. A first-time link is hands-free for the user, but only when an operator independently verifies and records the exact (Account subject, verified email, existing Zibblu UUID) tuple in openurain_legacy_owner_mappings. The expected issuer is always the main domain. If the old account has a verified recovery email it must agree. An independently verified tuple can also cover a legacy account without a recovery email. Email equality alone never authorizes a link, and a conflicting old user or revoked account is rejected. An established link uses immutable issuer/subject; email changes do not move it. No end user is prompted to claim anything.

## New Zibblu users

Registration at Account follows its own enrollment policy and email verification. The API does not substitute an OAuth claim for a Zibblu product invitation. The separate flag ZIBBLU_ACCOUNT_APPROVED_REGISTRATION=1 permits only an unused, unexpired, operator-approved exact subject/email in openurain_registration_approvals. An operator must verify product admission and confirm the owner has no old Zibblu account before inserting it. The transaction checks the legacy recovery/verified-import records again, creates a new UUID with an unknown random password (only its hash is retained), binds the Account subject and consumes the approval. No approved admission is present by default; an unapproved or conflicting email never creates a parallel account. Do not seed rows from someone typing an email or from the public invitation code.

Public Zibblu self-service is a separate, default-off rollout: set `ZIBBLU_ACCOUNT_PUBLIC_REGISTRATION=1` only after migration 0017. It admits an authenticated Account identity with a verified email when no existing Zibblu binding or conflicting legacy/recovery record exists. The same transaction reserves the normalized email and immutable subject, creates the Zibblu UUID and consumes its admission. Existing links still win first, and verified email never becomes a password reset address automatically. The operator-approved mode works independently; if both flags are on, a valid operator approval takes precedence. Unset the public flag and restart the API to stop new public admissions without deleting existing users or bindings. Account's own registration and email-verification controls are unchanged.

## Public IDs

After migration 0019 the server allocates `open_` plus nine random digits to new Account-backed users and retries unique-index conflicts. Existing IDs stay unchanged. A successful edit releases the previous ID immediately and starts a seven-day (168-hour) cooldown, including case-only edits. Saving the exact current ID does not restart the clock. Only the owner receives the next change time.

Contacts, profile data, message authorship, devices and Account bindings keep the original UUID. Use the current ID for self-hosted password sign-in. Released IDs are not aliases. New contact QR codes include the UUID so an old code cannot silently select a different person after reuse. Verify the recipient when scanning an older code.

## Exact client and callback requirements

| Client group | Optional env client ID | Candidate exact redirect URI |
| --- | --- | --- |
| Windows/Linux | ZIBBLU_ACCOUNT_OIDC_CLIENT_ID | http://127.0.0.1:18712/callback |
| iOS | ZIBBLU_ACCOUNT_OIDC_IOS_CLIENT_ID | https://zibblu-api.openurain.com/openurain/callback/ios |
| Android | ZIBBLU_ACCOUNT_OIDC_ANDROID_CLIENT_ID | https://zibblu-api.openurain.com/openurain/callback/android |

These are separate Native Public Client registrations (S256, no secret) in separate one-client projects. The apex authority and relay must allow each exact registered pair; do not replace Stratide’s entry, accept a wildcard, weaken a callback, or publish private UserInfo/introspection. Check a real signed ID token before opening each entry. When the issuer includes a project audience, set the corresponding ZIBBLU_ACCOUNT_OIDC_DESKTOP_PROJECT_ID, ZIBBLU_ACCOUNT_OIDC_IOS_PROJECT_ID or ZIBBLU_ACCOUNT_OIDC_ANDROID_PROJECT_ID. Project mode requires the client and its own project in `aud` and the client in `azp`. The only additional audience allowed is the configured AI Gateway project. Leaving the variable unset preserves singleton mode. For initial linking and admission, enable ZITADEL’s ID token user information assertion on the dedicated native client and verify that the signed ID token includes `email` and `email_verified: true`. Keep other clients in separate projects. Matches of origin, paths, state and PKCE happen in native code. Keep codes and verifier out of JavaScript, logs, and telemetry.

Before enabling mobile, publish the following associations at the product domain. Use actual release identities, not sample IDs or the workflow’s temporary Android key.

| Resource | Scope |
| --- | --- |
| /.well-known/apple-app-site-association | One applinks appID, the provisioning profile’s App ID prefix plus `com.zibblu.ios`, and only the exact components path `/openurain/callback/ios`; the installed build must have the Associated Domains entitlement. |
| /.well-known/assetlinks.json | `delegate_permission/common.handle_all_urls` for `com.zibblu.android` and its stable release signing SHA-256 certificate. The app manifest admits only HTTPS and `/openurain/callback/android`. |

Serve both directly over HTTPS, no redirects, with application/json. For a browser fallback, serve a fixed return-to-app message without retaining the callback query in logs or reflecting it in HTML, without a redirect, and with no-store and no-referrer. Verify OS delivery from the real installed package, including a warm app, cancel and timeout. A process started only by the return link has no in-memory sign-in transaction and must not redeem it; it can start a new sign-in. Verify an in-place upgrade with representative saved chats, device credentials and a second local account. If signing prevents the upgrade, keep the old installation and require a proven local-history backup/restore path; never treat account association as local-history restoration. Do not enable mobile IDs before these checks pass.

## Operational gates

When no clients are configured, the endpoints return 404. The official Windows/Linux button keeps using GET /v2/openurain. Mobile uses GET /v2/openurain/availability?platform=ios or android, which fails closed on older servers and when that platform has no configured client. The official client can retry the availability check. Ensure the finish/redeem/availability requests stay on the same API worker and that POST start/finish/redeem have rate limits. Request bodies, callback queries and token responses must never be logged. Validate existing UUIDs, devices, history, rollback, revocation and packaging before declaring a production migration complete. Keep the legacy service routes and existing sessions during this UI change.

On upgrade, retain main's 0014_group_avatar_order.sql unchanged. The Account migrations are 0015 (identity binding) 0016 (approved registration), and 0017 (opt-in public registration). Verify both a clean install and an upgrade from 0014 with a disposable database; the upgrade must keep existing account IDs, message ownership, and group member order.

To test the SQL fixture on a disposable PostgreSQL database with all migrations applied, run psql -v ON_ERROR_STOP=1 -f services/online/tests/openurain_legacy_binding.sql. For public admission also run `psql -v ON_ERROR_STOP=1 -f services/online/tests/openurain_public_registration.sql`. Both roll back all synthetic records.

Run the retired-installation check on a fresh disposable PostgreSQL fixture with ZIBBLU_TEST_DATABASE_URL set: cargo test --locked -p zibblu-online --lib account_sign_in_recovers_retired_installation_once -- --ignored. In the packaged desktop client, switch between an Account profile and a second saved password or QR profile on the same server, then forget just one and confirm the other still opens its own history.
