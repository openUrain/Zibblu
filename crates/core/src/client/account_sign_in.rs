use super::{Api, Client, ClientPlatform, User};
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Method, Url};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use uuid::Uuid;
use zeroize::Zeroizing;

const CALLBACK: &str = "http://127.0.0.1:18712/callback";
const MAX_HTTP: usize = 8192;

#[derive(Deserialize)]
struct Started {
    authorization_url: String,
    state: String,
}
#[derive(Deserialize)]
struct Authorized {
    user: User,
    grant: String,
}

impl Client {
    pub async fn account_sign_in_available(address: &str) -> bool {
        let Ok(api) = Api::new(address) else {
            return false;
        };
        api.send(api.request(Method::GET, "/v2/openurain"))
            .await
            .is_ok()
    }

    pub async fn login_with_account(
        data: &Path,
        address: &str,
        platform: ClientPlatform,
        open_browser: impl FnOnce(&str) -> Result<()> + Send,
    ) -> Result<Arc<Self>> {
        let api = Api::new(address)?;
        let listener = TcpListener::bind("127.0.0.1:18712")
            .await
            .context("The Zibblu sign-in port is already in use")?;
        let verifier = Zeroizing::new(format!(
            "{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        ));
        let key = Zeroizing::new(format!(
            "{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        ));
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let started: Started = api.json(api.request(Method::POST, "/v2/openurain/start")
            .json(&serde_json::json!({"challenge": challenge, "device_key": key.as_str(), "platform": platform}))).await?;
        validate_authorization_url(&started.authorization_url, &started.state, &challenge)?;
        open_browser(&started.authorization_url)?;
        let code = Zeroizing::new(
            timeout(
                Duration::from_secs(255),
                wait_for_code(listener, &started.state),
            )
            .await
            .context("Account sign-in timed out")??,
        );
        let auth: Authorized = api.json(api.request(Method::POST, "/v2/openurain/finish")
            .json(&serde_json::json!({"state": started.state, "code": code.as_str(), "verifier": verifier.as_str(), "device_key": key.as_str()}))).await?;
        let grant = Zeroizing::new(auth.grant);
        Self::sign_in(data, api, &auth.user.handle, false, Some(auth.user.id), |api, device_key| {
            api.request(Method::POST, "/v2/openurain/redeem")
                .json(&serde_json::json!({"grant": grant.as_str(), "verifier": verifier.as_str(), "device_key": device_key}))
        }).await
    }
}

fn validate_authorization_url(value: &str, state: &str, challenge: &str) -> Result<()> {
    let url = Url::parse(value)?;
    ensure!(
        url.scheme() == "https"
            && url.host_str() == Some("openurain.com")
            && url.port().is_none()
            && url.path() == "/oauth/v2/authorize"
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none(),
        "Unexpected Account sign-in address"
    );
    let exact = [
        ("redirect_uri", CALLBACK),
        ("state", state),
        ("response_type", "code"),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ];
    for (name, expected) in exact {
        let values: Vec<_> = url
            .query_pairs()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value)
            .collect();
        ensure!(
            values.len() == 1 && values[0] == expected,
            "Unexpected Account sign-in parameters"
        );
    }
    Ok(())
}

async fn wait_for_code(listener: TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut socket, _) = listener.accept().await?;
        let result = timeout(Duration::from_secs(2), callback_request(&mut socket, state)).await;
        match result {
            Ok(Ok(Some(code))) => return Ok(code),
            Ok(Ok(None)) | Err(_) => continue,
            Ok(Err(error)) => return Err(error),
        }
    }
}

fn read_callback(raw: &str, state: &str) -> Option<Result<String>> {
    let request = raw.lines().next()?;
    let target = request.strip_prefix("GET ")?.split_once(' ')?.0;
    if !target.starts_with("/callback?") || target.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1:18712{target}")).ok()?;
    if url.path() != "/callback" || url.fragment().is_some() {
        return None;
    }
    let states: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| key == "state")
        .map(|(_, value)| value)
        .collect();
    if states.len() != 1 || states[0] != state {
        return None;
    }
    let codes: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| key == "code")
        .map(|(_, value)| value)
        .collect();
    let has_error = url.query_pairs().any(|(key, _)| key == "error");
    if !has_error && codes.len() == 1 && !codes[0].is_empty() && codes[0].len() <= 2048 {
        Some(Ok(codes[0].to_string()))
    } else {
        Some(Err(anyhow!("Account sign-in was denied or canceled")))
    }
}

async fn callback_request(socket: &mut TcpStream, state: &str) -> Result<Option<String>> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 512];
    while raw.len() < MAX_HTTP && !raw.windows(4).any(|s| s == b"\r\n\r\n") {
        let Ok(count) = socket.read(&mut chunk).await else {
            return Ok(None);
        };
        if count == 0 {
            return Ok(None);
        }
        raw.extend_from_slice(&chunk[..count]);
    }
    let parsed = if raw.len() <= MAX_HTTP {
        std::str::from_utf8(&raw)
            .ok()
            .and_then(|raw| read_callback(raw, state))
    } else {
        None
    };
    let (status, body) = match &parsed {
        Some(Ok(_)) => (
            "200 OK",
            "Account callback received. Return to Zibblu to finish signing in.",
        ),
        Some(Err(_)) => (
            "400 Bad Request",
            "Account sign-in canceled. Return to Zibblu.",
        ),
        None => ("400 Bad Request", "Invalid sign-in callback."),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(response.as_bytes()).await;
    parsed.transpose()
}

#[cfg(test)]
mod tests {
    use super::read_callback;
    #[test]
    fn loopback_callback_rejects_wrong_or_ambiguous_state() {
        assert_eq!(
            read_callback("GET /callback?state=xyz&code=ok HTTP/1.1", "xyz")
                .unwrap()
                .unwrap(),
            "ok"
        );
        assert!(read_callback("GET /callback?state=no&code=ok HTTP/1.1", "xyz").is_none());
        assert!(
            read_callback("GET /callback?state=xyz&state=no&code=ok HTTP/1.1", "xyz").is_none()
        );
        assert!(
            read_callback("GET /callback?state=xyz&code=a&code=b HTTP/1.1", "xyz")
                .unwrap()
                .is_err()
        );
        assert!(
            read_callback(
                "GET /callback?state=xyz&error=access_denied HTTP/1.1",
                "xyz"
            )
            .unwrap()
            .is_err()
        );
    }
}
