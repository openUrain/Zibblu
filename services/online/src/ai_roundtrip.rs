//! Run only with the project's disposable integration database. All remote AI
//! traffic is served by this test's Unix socket, with no model or Account calls.
use super::*;
use crate::ai_gateway::{Access, Relay};
use axum::{
    Router,
    http::HeaderMap,
    routing::{get, post},
};
use serde_json::{Value, json};

const REQUEST_ID: &str = "1234567890abcdef1234567890abcdef";

async fn fake_identity(headers: HeaderMap) -> Json<Value> {
    assert_eq!(headers["authorization"], "Bearer synthetic-ai-access");
    Json(json!({"isolated":false,"product":"zibblu","subject":"sample-user"}))
}

async fn fake_completion(headers: HeaderMap, Json(data): Json<Value>) -> Json<Value> {
    assert_eq!(headers["authorization"], "Bearer synthetic-ai-access");
    assert_eq!(headers["idempotency-key"], REQUEST_ID);
    assert_eq!(data["max_tokens"], 512);
    assert_eq!(data["messages"][0]["content"], "reviewed");
    assert_eq!(data["reasoning_effort"], "medium");
    Json(
        json!({"internal":"excluded","choices":[{"finish_reason":"stop",
        "message":{"role":"assistant","content":"fixture answer","private":"excluded"}}]}),
    )
}

#[tokio::test]
#[ignore = "requires a disposable PostgreSQL database"]
async fn redeemed_account_session_calls_only_its_gateway_until_logout() -> anyhow::Result<()> {
    let db = sqlx::PgPool::connect(&std::env::var("ZIBBLU_TEST_DATABASE_URL")?).await?;
    let tmp = tempfile::tempdir()?;
    let socket = tmp.path().join("ai.sock");
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let ai=Router::new()
        .route("/oauth/v2/token",post(move |axum::Form(form):axum::Form<HashMap<String,String>>|{
            let count=count.clone();
            async move{
                let n=count.fetch_add(1,Ordering::SeqCst);
                assert_eq!(form.len(),3);
                assert_eq!(form["client_id"],"test-client");
                assert_eq!(form["grant_type"],"refresh_token");
                assert_eq!(form["refresh_token"],format!("synthetic-refresh-{n}"));
                Json(json!({"access_token":"synthetic-ai-access","expires_in":120,
                    "refresh_token":format!("synthetic-refresh-{}",n+1)}))
            }
        }))
        .route("/v1/session",get(fake_identity))
        .route("/v1/me",get(||async {Json(json!({
            "used_percent":13.5,"reserved_percent":0,"reset_at":"2026-12-21T00:00:00+08:00",
            "remaining_percent":86,"reservation_pending":true,
            "product_remaining_percent":1,"product_reservation_pending":false,
            "default_model":"general","models":[{"id":"general","name":"gemini-3-flash-preview","family":"gemini","capabilities":["stream","tools"],"max_output":512,"reasoning_efforts":["low","medium","high"]}],
            "paused":false,"exhausted":false,"input_rate":123,"providers":["hidden"]
        }))}))
        .route("/v1/documents/pdf/general", post(|headers: HeaderMap| async move {
            assert_eq!(headers["authorization"], "Bearer synthetic-ai-access");
            assert_eq!(headers["x-zibblu-coverage"], "1");
            Json(json!({"sections":["[PDF p.1] data"],"images":[],"warnings":["PDF p.2 图像未读取"],"private":"excluded"}))
        }))
        .route("/v1/chat/completions",post(fake_completion));
    let uds = tokio::net::UnixListener::bind(&socket)?;
    let fake = tokio::spawn(async move { axum::serve(uds, ai).await.unwrap() });
    let mut relay = Relay::new("ai-audience", socket.clone())?;
    relay.enable_test_rotation();
    let config = AccountSignIn {
        desktop_client: Some("test-client".into()),
        desktop_project: None,
        ios_client: None,
        ios_project: None,
        android_client: None,
        android_project: None,
        allow_approved_registration: false,
        allow_public_registration: false,
        http: reqwest::Client::builder()
            .unix_socket(socket)
            .no_proxy()
            .build()?,
        ai: Some(relay),
        grants: Arc::default(),
        pending: Arc::default(),
        upstream: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let api =
        crate::build_router(db.clone(), Default::default(), None, Some(config.clone())).await?;
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", tcp.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(tcp, api).await.unwrap() });
    let http = reqwest::Client::builder().no_proxy().build()?;
    let quota = format!("{origin}/v2/ai/me");
    assert_eq!(
        http.get(&quota).send().await?.status(),
        StatusCode::UNAUTHORIZED
    );
    let id = Uuid::new_v4();
    let handle = format!("fixture_{}", &id.simple().to_string()[..10]);
    sqlx::query("INSERT INTO accounts (id,handle,password_hash) VALUES ($1,$2,'fixture-only')")
        .bind(id)
        .bind(&handle)
        .execute(&db)
        .await?;
    sqlx::query("INSERT INTO openurain_account_identities(issuer,subject,account_id) VALUES ('https://openurain.com','sample-user',$1)")
        .bind(id).execute(&db).await?;
    let grant = random_value();
    let verifier = random_value();
    config.grants.lock().unwrap().insert(
        grant.clone(),
        Grant {
            user: User { id, handle },
            access: Access::new("synthetic-ai-access".into(), 120, "sample-user".into(), id).map(
                |mut access| {
                    access.renewal = Some(zeroize::Zeroizing::new("synthetic-refresh-0".into()));
                    access
                },
            ),
            challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
            platform: ClientPlatform::Linux,
            started: Instant::now(),
            retired_retry_used: false,
        },
    );
    let signin = http
        .post(format!("{origin}/v2/openurain/redeem"))
        .json(&json!({"grant":grant,"verifier":verifier,"device_key":random_value()}))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    assert!(!signin.contains("synthetic-ai-access"));
    let session: Session = serde_json::from_str(&signin)?;
    // Simulate a service restart after the Account access token expires.
    let token_hash = Sha256::digest(session.token.as_bytes()).to_vec();
    config.ai.as_ref().unwrap().forget(&token_hash);
    let cipher: Vec<u8> =
        sqlx::query_scalar("SELECT ciphertext FROM ai_refresh_v1 WHERE token_hash=$1")
            .bind(&token_hash)
            .fetch_one(&db)
            .await?;
    assert!(!cipher.windows(9).any(|v| v == b"synthetic"));
    let refresh = || http.get(&quota).bearer_auth(&session.token).send();
    let (first, second) = tokio::join!(refresh(), refresh());
    first?.error_for_status()?;
    second?.error_for_status()?;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    config.ai.as_ref().unwrap().forget(&token_hash);
    let me = http
        .get(&quota)
        .bearer_auth(&session.token)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    assert!(me.contains("13.5") && !me.contains("hidden") && !me.contains("input_rate"));
    let quota_view = serde_json::from_str::<Value>(&me)?;
    assert_eq!(quota_view["remaining_percent"], 86);
    assert_eq!(quota_view["reservation_pending"], true);
    assert_eq!(quota_view["product_remaining_percent"], 1);
    assert_eq!(quota_view["product_reservation_pending"], false);
    assert_eq!(quota_view["models"][0]["reasoning_efforts"],
        json!(["low", "medium", "high"]));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let read = || http.post(format!("{origin}/v2/ai/documents/pdf/general"))
        .bearer_auth(&session.token)
        .header("Content-Type", "application/octet-stream")
        .header("X-Zibblu-Coverage", "1")
        .body("synthetic").send();
    let pages: Value = read().await?.error_for_status()?.json().await?;
    assert_eq!(pages["warnings"][0], "PDF p.2 图像未读取");
    assert!(pages.get("private").is_none());
    let route = format!("{origin}/v2/ai/chat/completions");
    let mut payload = json!({"model":"general","max_tokens":4096,"messages":[{"role":"user","content":"reviewed"}]});
    payload["reasoning_effort"] = json!("none");
    assert_eq!(http.post(&route).bearer_auth(&session.token)
        .header("Idempotency-Key", REQUEST_ID).json(&payload).send().await?.status(), StatusCode::BAD_REQUEST);
    payload["reasoning_effort"] = json!("medium");
    let res = http
        .post(&route)
        .bearer_auth(&session.token)
        .header("Idempotency-Key", REQUEST_ID)
        .json(&payload)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    assert!(res.contains("fixture answer") && !res.contains("excluded"));
    http.delete(format!("{origin}/v2/session"))
        .bearer_auth(&session.token)
        .send()
        .await?
        .error_for_status()?;
    assert_eq!(
        http.get(quota)
            .bearer_auth(&session.token)
            .send()
            .await?
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(read().await?.status(), StatusCode::UNAUTHORIZED);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_refresh_v1 WHERE token_hash=$1")
        .bind(&token_hash)
        .fetch_one(&db)
        .await?;
    assert_eq!(rows, 0);
    fake.abort();
    server.abort();
    Ok(())
}
