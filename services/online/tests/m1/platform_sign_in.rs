use super::*;
use reqwest::StatusCode;
use zibblu_core::{ClientPlatform, QrLoginProof, QrLoginRedeem};

#[tokio::test(flavor = "multi_thread")]
async fn platform_sign_in_isolated_and_qr_is_one_use() -> Result<()> {
    let db = PgPoolOptions::new()
        .max_connections(6)
        .connect(&std::env::var("ZIBBLU_TEST_DATABASE_URL")?)
        .await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = format!("http://{}", listener.local_addr()?);
    let router = zibblu_online::router(db.clone()).await?;
    let service = tokio::spawn(async move { axum::serve(listener, router).await });
    let root = tempfile::tempdir()?;
    let handle = format!("slots_{}", &Uuid::new_v4().simple().to_string()[..12]);
    let login = |name: &str, register, platform| {
        let data = root.path().join(name);
        let credentials = Credentials {
            handle: handle.clone(),
            password: "fixture-password".into(),
        };
        let address = address.clone();
        async move { Client::login_on(&data, &address, credentials, register, platform).await }
    };
    let windows = login("windows", true, ClientPlatform::Windows).await?;
    let android = login("android", false, ClientPlatform::Android).await?;
    let linux = login("linux", false, ClientPlatform::Linux).await?;
    assert_eq!(windows.user, android.user);
    assert_eq!(linux.user, android.user);
    let http = reqwest::Client::builder().no_proxy().build()?;
    let identity = |client: &Client| {
        http.get(format!("{address}/v2/session"))
            .bearer_auth(client.session_token())
            .send()
    };
    let initial: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE account_id = $1
         AND expires_at BETWEEN now() + interval '29 days' AND now() + interval '30 days'
         AND absolute_expires_at = expires_at + interval '8040 hours'",
    )
    .bind(windows.user.id)
    .fetch_one(&db)
    .await?;
    assert_eq!(initial, 3);
    let token_hash = Sha256::digest(android.session_token().as_bytes()).to_vec();
    sqlx::query("UPDATE sessions SET expires_at = clock_timestamp() + interval '1 day' WHERE token_hash = $1")
        .bind(&token_hash).execute(&db).await?;
    let phone_id = android.user.id;
    let phone_token = android.session_token().to_owned();
    drop(android);
    let phone = Client::restore(
        &root.path().join("android"),
        &address,
        phone_id,
        &phone_token,
    )
    .await?;
    let renewed: bool = sqlx::query_scalar("SELECT expires_at BETWEEN now() + interval '29 days' AND now() + interval '30 days' FROM sessions WHERE token_hash = $1")
        .bind(token_hash).fetch_one(&db).await?;
    assert!(renewed);

    let (_, qr) = Client::start_qr_sign_in(&address, ClientPlatform::Linux).await?;
    assert!(
        Client::qr_sign_in_user(&address, qr.id, &qr.poll_key)
            .await?
            .is_none()
    );
    assert!(
        Client::qr_sign_in_user(&address, qr.id, &qr.approve_key)
            .await
            .is_err()
    );
    let approval = format!("{address}/v2/qr-login/{}/approve", qr.id);
    let wrong_device = http
        .post(&approval)
        .bearer_auth(windows.session_token())
        .json(&QrLoginProof {
            key: qr.approve_key.clone(),
        })
        .send()
        .await?;
    assert_eq!(wrong_device.status(), StatusCode::FORBIDDEN);
    assert!(
        phone
            .approve_qr_sign_in("https://wrong.example", qr.id, &qr.approve_key)
            .await
            .is_err()
    );
    phone
        .approve_qr_sign_in(&address, qr.id, &qr.approve_key)
        .await?;
    assert!(
        phone
            .approve_qr_sign_in(&address, qr.id, &qr.approve_key)
            .await
            .is_err()
    );
    let account = Client::qr_sign_in_user(&address, qr.id, &qr.poll_key)
        .await?
        .context("approval missing")?;
    let entered = Client::login_with_qr(
        &root.path().join("new-linux"),
        &address,
        &account,
        qr.id,
        &qr.poll_key,
    )
    .await?;
    assert_eq!(entered.user, windows.user);
    assert_eq!(identity(&linux).await?.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(identity(&windows).await?.status(), StatusCode::OK);
    assert_eq!(identity(&phone).await?.status(), StatusCode::OK);
    let replay = http
        .post(format!("{address}/v2/qr-login/{}/redeem", qr.id))
        .json(&QrLoginRedeem {
            key: qr.poll_key,
            device_key: device_key(),
        })
        .send()
        .await?;
    assert_eq!(replay.status(), StatusCode::NOT_FOUND);

    let (_, expired) = Client::start_qr_sign_in(&address, ClientPlatform::Windows).await?;
    sqlx::query(
        "UPDATE qr_sign_ins SET expires_at = clock_timestamp() - interval '1 second' WHERE id = $1",
    )
    .bind(expired.id)
    .execute(&db)
    .await?;
    assert!(
        phone
            .approve_qr_sign_in(&address, expired.id, &expired.approve_key)
            .await
            .is_err()
    );

    let (_, revoked) = Client::start_qr_sign_in(&address, ClientPlatform::Windows).await?;
    phone
        .approve_qr_sign_in(&address, revoked.id, &revoked.approve_key)
        .await?;
    let replacement = login("new-android", false, ClientPlatform::Android).await?;
    assert_eq!(identity(&phone).await?.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(identity(&replacement).await?.status(), StatusCode::OK);
    assert!(
        Client::qr_sign_in_user(&address, revoked.id, &revoked.poll_key)
            .await
            .is_err()
    );
    assert_eq!(identity(&entered).await?.status(), StatusCode::OK);
    let desktop = Sha256::digest(windows.session_token().as_bytes()).to_vec();
    sqlx::query("UPDATE sessions SET expires_at = now() + interval '1 hour' WHERE token_hash = $1")
        .bind(&desktop)
        .execute(&db)
        .await?;
    assert_eq!(identity(&windows).await?.status(), StatusCode::OK);
    let extended: bool = sqlx::query_scalar(
        "SELECT expires_at BETWEEN now() + interval '29 days' AND now() + interval '30 days'
         FROM sessions WHERE token_hash = $1",
    )
    .bind(&desktop)
    .fetch_one(&db)
    .await?;
    assert!(extended);
    sqlx::query(
        "UPDATE sessions SET expires_at = now() + interval '1 hour',
        absolute_expires_at = now() + interval '2 days' WHERE token_hash = $1",
    )
    .bind(&desktop)
    .execute(&db)
    .await?;
    assert_eq!(identity(&windows).await?.status(), StatusCode::OK);
    let capped: bool = sqlx::query_scalar(
        "SELECT expires_at = absolute_expires_at FROM sessions WHERE token_hash = $1",
    )
    .bind(&desktop)
    .fetch_one(&db)
    .await?;
    assert!(capped);
    sqlx::query("UPDATE sessions SET absolute_expires_at = now() WHERE token_hash = $1")
        .bind(&desktop)
        .execute(&db)
        .await?;
    assert_eq!(identity(&windows).await?.status(), StatusCode::UNAUTHORIZED);
    sqlx::query("UPDATE sessions SET expires_at = now() WHERE account_id = $1")
        .bind(phone_id)
        .execute(&db)
        .await?;
    assert_eq!(
        identity(&replacement).await?.status(),
        StatusCode::UNAUTHORIZED
    );
    service.abort();
    Ok(())
}
