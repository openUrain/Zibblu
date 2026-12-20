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
    let ai=Router::new()
        .route("/v1/session",get(fake_identity))
        .route("/v1/me",get(||async {Json(json!({
            "used_percent":13.5,"reserved_percent":0,"reset_at":"2026-12-21T00:00:00+08:00",
            "default_model":"general","models":[{"id":"general","name":"General","family":"gemini","capabilities":[],"max_output":512}],
            "paused":false,"exhausted":false,"input_rate":123,"providers":["hidden"]
        }))}))
        .route("/v1/chat/completions",post(fake_completion));
    let uds = tokio::net::UnixListener::bind(&socket)?;
    let fake = tokio::spawn(async move { axum::serve(uds, ai).await.unwrap() });
    let config = AccountSignIn {
        desktop_client: Some("test-client".into()),
        desktop_project: None,
        ios_client: None,
        android_client: None,
        allow_approved_registration: false,
        allow_public_registration: false,
        http: reqwest::Client::new(),
        ai: Some(Relay::new("ai-audience", socket)?),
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
    let grant = random_value();
    let verifier = random_value();
    config.grants.lock().unwrap().insert(
        grant.clone(),
        Grant {
            user: User { id, handle },
            access: Access::new("synthetic-ai-access".into(), 120, "sample-user".into(), id),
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
    let me = http
        .get(&quota)
        .bearer_auth(&session.token)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    assert!(me.contains("13.5") && !me.contains("hidden") && !me.contains("input_rate"));
    let route = format!("{origin}/v2/ai/chat/completions");
    let payload = json!({"model":"general","max_tokens":4096,"messages":[{"role":"user","content":"reviewed"}]});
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
    fake.abort();
    server.abort();
    Ok(())
}
