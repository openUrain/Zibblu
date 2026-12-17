use super::*;
use anyhow::Result;
use reqwest::{Client, Method, Response};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
pub(super) struct Inbox {
    messages: Mutex<Vec<(String, String, String)>>,
    offline: AtomicBool,
}

impl Inbox {
    pub(super) fn receive(
        &self,
        purpose: &str,
        address: &str,
        code: &str,
    ) -> std::result::Result<(), ()> {
        if self.offline.load(Ordering::Relaxed) {
            return Err(());
        }
        self.messages
            .lock()
            .unwrap()
            .push((purpose.into(), address.into(), code.into()));
        Ok(())
    }

    async fn code(
        &self,
        db: &PgPool,
        account: Uuid,
        purpose: &str,
        address: &str,
    ) -> Result<String> {
        for _ in 0..100 {
            let queued = self
                .messages
                .lock()
                .unwrap()
                .iter()
                .any(|(kind, to, _)| kind == purpose && to == address);
            let sent = queued && sqlx::query_scalar::<_, bool>(
                "SELECT sent FROM account_recovery_codes WHERE account_id = $1 AND purpose = $2",
            ).bind(account).bind(purpose).fetch_optional(db).await?.unwrap_or(false);
            if sent {
                let mut messages = self.messages.lock().unwrap();
                let index = messages
                    .iter()
                    .rposition(|(kind, to, _)| kind == purpose && to == address)
                    .unwrap();
                return Ok(messages.remove(index).2);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        anyhow::bail!("Missing test message");
    }
}

struct TestServer {
    url: String,
    client: Client,
    ip: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl TestServer {
    async fn open(db: &PgPool, recovery: Option<Recovery>, ip: String) -> Result<Self> {
        let router =
            crate::build_router(db.clone(), crate::retention::Retention::default(), recovery, None)
                .await?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let task = tokio::spawn(async move {
            axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        Ok(Self {
            url,
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()?,
            ip,
            task,
        })
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Value,
        token: Option<&str>,
    ) -> Result<Response> {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.url))
            .header("x-forwarded-for", format!("192.0.2.10, {}", self.ip))
            .json(&body);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        Ok(request.send().await?)
    }

    async fn post(&self, path: &str, body: Value, token: Option<&str>) -> Result<Response> {
        self.call(Method::POST, path, body, token).await
    }

    async fn account(
        &self,
        path: &str,
        handle: &str,
        password: &str,
        platform: &str,
    ) -> Result<zibblu_core::Session> {
        Ok(self
            .post(
                path,
                json!({
                    "handle": handle, "password": password, "platform": platform,
                    "device_key": format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
                }),
                None,
            )
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
}

const PASSWORD: &str = "Fixture baseline password";
const NEW_PASSWORD: &str = "Fixture replacement password";
const EMAIL: &str = "/v1/account/recovery-email";
const BIND_CODE: &str = "/v1/account/recovery-email/code";
const BIND_VERIFY: &str = "/v1/account/recovery-email/verify";
const RESET_CODE: &str = "/v1/password-reset/code";
const RESET_VERIFY: &str = "/v1/password-reset/verify";
const RESET_PASSWORD: &str = "/v1/password-reset";

async fn bypass_cooldown(db: &PgPool, account: Uuid, purpose: &str) -> Result<()> {
    sqlx::query(
        "UPDATE account_recovery_codes SET issued_at = clock_timestamp() - interval '2 minutes'
        WHERE account_id = $1 AND purpose = $2",
    )
    .bind(account)
    .bind(purpose)
    .execute(db)
    .await?;
    Ok(())
}

async fn expire_limit(db: &PgPool, scope: &str, value: &str) -> Result<()> {
    let key = Sha256::digest(format!("{scope}\0{value}"));
    sqlx::query("UPDATE account_recovery_limits SET expires_at = clock_timestamp() - interval '1 second' WHERE key = $1")
        .bind(key.as_slice()).execute(db).await?;
    Ok(())
}

#[tokio::test]
async fn account_recovery_through_http() -> Result<()> {
    let db = PgPoolOptions::new()
        .max_connections(8)
        .connect(&std::env::var("ZIBBLU_TEST_DATABASE_URL")?)
        .await?;
    let tag = Uuid::new_v4().simple().to_string();
    let handle = format!("qa_a_{}", &tag[..20]);
    let other = format!("qa_b_{}", &tag[..20]);
    let address = format!("{tag}@example.test");
    let ip = format!("2001:db8:{}:{}:0001::1", &tag[..4], &tag[4..8]);
    let unconfigured = TestServer::open(&db, None, ip.clone()).await?;
    assert_eq!(
        unconfigured
            .post(RESET_CODE, json!({ "identifier": handle }), None)
            .await?
            .status(),
        503
    );
    drop(unconfigured);

    let inbox = Arc::new(Inbox::default());
    let recovery = Recovery {
        key: "fixture-only-key".into(),
        mail: Mail::Test(inbox.clone()),
        proxy_ip: Some("127.0.0.1".parse()?),
    };
    let mut server = TestServer::open(&db, Some(recovery.clone()), ip.clone()).await?;
    let a = server
        .account("/v2/register", &handle, PASSWORD, "windows")
        .await?;
    let b = server
        .account("/v2/register", &other, PASSWORD, "windows")
        .await?;
    let mobile = server
        .account("/v2/login", &handle, PASSWORD, "android")
        .await?;
    let account = a.user.id;
    for id in [&handle, &address, &format!("missing_{}", &tag[..16])] {
        let response = server
            .post(RESET_CODE, json!({ "identifier": id }), None)
            .await?;
        assert_eq!(response.status(), 204);
        assert!(response.bytes().await?.is_empty());
    }
    assert_eq!(
        server
            .post(
                BIND_CODE,
                json!({ "email": address, "password": "wrong" }),
                Some(&a.token)
            )
            .await?
            .status(),
        400
    );
    inbox.offline.store(true, Ordering::Relaxed);
    let binding = json!({ "email": address.to_ascii_uppercase(), "password": PASSWORD });
    assert_eq!(
        server
            .post(BIND_CODE, binding.clone(), Some(&a.token))
            .await?
            .status(),
        502
    );
    assert_eq!(
        server
            .call(Method::GET, EMAIL, Value::Null, Some(&a.token))
            .await?
            .json::<Value>()
            .await?,
        Value::Null
    );
    inbox.offline.store(false, Ordering::Relaxed);
    bypass_cooldown(&db, account, BIND).await?;
    assert_eq!(
        server
            .post(BIND_CODE, binding.clone(), Some(&a.token))
            .await?
            .status(),
        204
    );
    let code = inbox.code(&db, account, BIND, &address).await?;
    assert_eq!(
        server
            .post(BIND_CODE, binding.clone(), Some(&a.token))
            .await?
            .status(),
        429
    );
    assert_eq!(
        server
            .post(
                BIND_VERIFY,
                json!({ "email": "wrong@example.test", "code": code }),
                Some(&a.token)
            )
            .await?
            .status(),
        400
    );
    let verify = json!({ "email": address, "code": code });
    assert_eq!(
        server
            .post(BIND_VERIFY, verify.clone(), Some(&a.token))
            .await?
            .json::<String>()
            .await?,
        address
    );
    assert_eq!(
        server
            .post(BIND_VERIFY, verify, Some(&a.token))
            .await?
            .status(),
        400
    );
    assert_eq!(
        server
            .post(BIND_CODE, binding, Some(&b.token))
            .await?
            .status(),
        409
    );
    assert_eq!(
        server
            .call(Method::GET, EMAIL, Value::Null, Some(&b.token))
            .await?
            .json::<Value>()
            .await?,
        Value::Null
    );

    expire_limit(&db, "reset-identifier", &handle).await?;
    assert_eq!(
        server
            .post(RESET_CODE, json!({ "identifier": handle }), None)
            .await?
            .status(),
        204
    );
    let expired = inbox.code(&db, account, RESET, &address).await?;
    sqlx::query(
        "UPDATE account_recovery_codes SET expires_at = clock_timestamp() - interval '1 second'
        WHERE account_id = $1 AND purpose = 'reset'",
    )
    .bind(account)
    .execute(&db)
    .await?;
    let old_code = json!({ "identifier": handle, "code": expired });
    assert_eq!(
        server.post(RESET_VERIFY, old_code, None).await?.status(),
        400
    );

    bypass_cooldown(&db, account, RESET).await?;
    expire_limit(&db, "reset-identifier", &address).await?;
    assert_eq!(
        server
            .post(RESET_CODE, json!({ "identifier": address }), None)
            .await?
            .status(),
        204
    );
    let current = inbox.code(&db, account, RESET, &address).await?;
    let wrong = if current == "000000" {
        "111111"
    } else {
        "000000"
    };
    let guess = json!({ "identifier": address, "code": wrong });
    for _ in 0..2 {
        assert_eq!(
            server
                .post(RESET_VERIFY, guess.clone(), None)
                .await?
                .status(),
            400
        );
    }
    drop(server);
    server = TestServer::open(&db, Some(recovery), ip.clone()).await?;
    assert_eq!(
        server
            .post(RESET_CODE, json!({ "identifier": address }), None)
            .await?
            .status(),
        429
    );
    for _ in 0..3 {
        assert_eq!(
            server
                .post(RESET_VERIFY, guess.clone(), None)
                .await?
                .status(),
            400
        );
    }
    assert_eq!(
        server
            .post(
                RESET_VERIFY,
                json!({ "identifier": address, "code": current }),
                None
            )
            .await?
            .status(),
        400
    );

    bypass_cooldown(&db, account, RESET).await?;
    expire_limit(&db, "reset-identifier", &address).await?;
    assert_eq!(
        server
            .post(RESET_CODE, json!({ "identifier": address }), None)
            .await?
            .status(),
        204
    );
    let last_code = inbox.code(&db, account, RESET, &address).await?;
    let verified = json!({ "identifier": address, "code": last_code });
    let (one, two) = tokio::try_join!(
        server.post(RESET_VERIFY, verified.clone(), None),
        server.post(RESET_VERIFY, verified, None),
    )?;
    let (success, rejected) = if one.status() == 200 {
        (one, two)
    } else {
        (two, one)
    };
    assert_eq!(rejected.status(), 400);
    let grant = success.error_for_status()?.json::<Uuid>().await?;
    assert_eq!(
        server
            .post(
                RESET_PASSWORD,
                json!({ "grant": grant, "password": "short" }),
                None
            )
            .await?
            .status(),
        400
    );
    let reset = json!({ "grant": grant, "password": NEW_PASSWORD });
    assert_eq!(
        server
            .post(RESET_PASSWORD, reset.clone(), None)
            .await?
            .status(),
        204
    );
    assert_eq!(
        server.post(RESET_PASSWORD, reset, None).await?.status(),
        400
    );
    for token in [&a.token, &mobile.token] {
        assert_eq!(
            server
                .call(Method::GET, "/v2/session", Value::Null, Some(token))
                .await?
                .status(),
            401
        );
    }
    assert!(
        server
            .account("/v2/login", &handle, PASSWORD, "windows")
            .await
            .is_err()
    );
    let fresh = server
        .account("/v2/login", &handle, NEW_PASSWORD, "windows")
        .await?;
    assert_eq!(fresh.user.id, account);

    let replacement = format!("new-{address}");
    let new_binding = json!({ "email": replacement, "password": NEW_PASSWORD });
    assert_eq!(
        server
            .post(BIND_CODE, new_binding.clone(), Some(&fresh.token))
            .await?
            .status(),
        429
    );
    expire_limit(&db, "email-account", &account.to_string()).await?;
    assert_eq!(
        server
            .post(BIND_CODE, new_binding, Some(&fresh.token))
            .await?
            .status(),
        204
    );
    assert_eq!(
        server
            .call(Method::GET, EMAIL, Value::Null, Some(&fresh.token))
            .await?
            .json::<String>()
            .await?,
        address
    );
    let change_code = inbox.code(&db, account, BIND, &replacement).await?;
    assert_eq!(
        server
            .post(
                BIND_VERIFY,
                json!({ "email": replacement, "code": change_code }),
                Some(&fresh.token)
            )
            .await?
            .json::<String>()
            .await?,
        replacement
    );
    assert_eq!(
        server
            .call(
                Method::DELETE,
                EMAIL,
                json!({ "password": PASSWORD }),
                Some(&fresh.token)
            )
            .await?
            .status(),
        400
    );
    assert_eq!(
        server
            .call(
                Method::DELETE,
                EMAIL,
                json!({ "password": NEW_PASSWORD }),
                Some(&fresh.token)
            )
            .await?
            .status(),
        204
    );
    assert_eq!(
        server
            .call(Method::GET, EMAIL, Value::Null, Some(&fresh.token))
            .await?
            .json::<Value>()
            .await?,
        Value::Null
    );
    let ip_key = ip.parse::<IpAddr>()?.to_string();
    for _ in 0..25 {
        let _ = allow(&db, "ip-send", &ip_key, HOUR, 25)
            .await
            .map_err(|_| anyhow::anyhow!("rate setup failed"))?;
    }
    assert_eq!(
        server
            .post(RESET_CODE, json!({ "identifier": other }), None)
            .await?
            .status(),
        429
    );
    Ok(())
}
