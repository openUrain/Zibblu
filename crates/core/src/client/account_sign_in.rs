use super::{Api, Client, ClientPlatform, User};
use anyhow::{Context, Result, anyhow, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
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

/// Memory-only state for a system-browser Account handoff.
pub struct AccountBrowserSignIn {
    api: Api,
    started: Started,
    platform: ClientPlatform,
    verifier: Zeroizing<String>,
    key: Zeroizing<String>,
    created_at: std::time::Instant,
}

impl AccountBrowserSignIn {
    pub async fn begin(address: &str, platform: ClientPlatform) -> Result<Self> {
        let api = Api::new(address)?;
        let random = || {
            Zeroizing::new(format!(
                "{}{}",
                Uuid::new_v4().simple(),
                Uuid::new_v4().simple()
            ))
        };
        let verifier = random();
        let key = random();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let started: Started = api.json(api.request(Method::POST, "/v2/openurain/start")
            .json(&serde_json::json!({"challenge": challenge, "device_key": key.as_str(), "platform": platform}))).await?;
        validate_authorization_url(
            &started.authorization_url,
            &started.state,
            &challenge,
            platform.account_callback(),
        )?;
        Ok(Self {
            api,
            started,
            platform,
            verifier,
            key,
            created_at: std::time::Instant::now(),
        })
    }

    pub fn browser_url(&self) -> &str {
        &self.started.authorization_url
    }

    /// Discard unrelated native links without taking ownership of the PKCE transaction.
    pub fn matches_app_link(&self, callback: &str) -> bool {
        read_app_link(callback, self.platform, &self.started.state).is_some()
    }

    /// The native platform must supply this URL through a verified HTTPS App Link.
    /// Do not expose it via a JavaScript or arbitrary network callback interface.
    pub async fn finish_app_link(self, data: &Path, callback: &str) -> Result<Arc<Client>> {
        ensure!(
            self.platform.is_mobile(),
            "Account App Links are for mobile sign-in only"
        );
        let code = read_app_link(callback, self.platform, &self.started.state)
            .ok_or_else(|| anyhow!("The browser returned an invalid Account link"))??;
        self.finish(data, Zeroizing::new(code)).await
    }

    async fn finish(self, data: &Path, code: Zeroizing<String>) -> Result<Arc<Client>> {
        ensure!(
            self.created_at.elapsed() < Duration::from_secs(270),
            "Account sign-in timed out"
        );
        let Self {
            api,
            started,
            verifier,
            key,
            ..
        } = self;
        let auth: Authorized = api.json(api.request(Method::POST, "/v2/openurain/finish")
            .json(&serde_json::json!({"state": started.state, "code": code.as_str(), "verifier": verifier.as_str(), "device_key": key.as_str()}))).await?;
        let grant = Zeroizing::new(auth.grant);
        Client::sign_in(data, api, &auth.user.handle, true, Some(auth.user.id), |api, device_key, _| {
            api.request(Method::POST, "/v2/openurain/redeem")
                .json(&serde_json::json!({"grant": grant.as_str(), "verifier": verifier.as_str(), "device_key": device_key}))
        }).await
    }
}

impl Client {
    pub async fn account_sign_in_available(address: &str, platform: ClientPlatform) -> bool {
        let Ok(api) = Api::new(address) else {
            return false;
        };
        let request = if platform.is_mobile() {
            api.request(Method::GET, "/v2/openurain/availability")
                .query(&[("platform", platform.as_str())])
        } else {
            api.request(Method::GET, "/v2/openurain")
        };
        api.send(request).await.is_ok()
    }

    pub async fn login_with_account(
        data: &Path,
        address: &str,
        platform: ClientPlatform,
        open_browser: impl FnOnce(&str) -> Result<()> + Send,
    ) -> Result<Arc<Self>> {
        ensure!(
            !platform.is_mobile(),
            "Mobile sign-in requires the verified App Link"
        );
        let listener = TcpListener::bind("127.0.0.1:18712")
            .await
            .context("The Zibblu sign-in port is already in use")?;
        let pending = AccountBrowserSignIn::begin(address, platform).await?;
        open_browser(pending.browser_url())?;
        let code = Zeroizing::new(
            timeout(
                Duration::from_secs(255),
                wait_for_code(listener, &pending.started.state),
            )
            .await
            .context("Account sign-in timed out")??,
        );
        pending.finish(data, code).await
    }
}

fn read_app_link(raw: &str, platform: ClientPlatform, state: &str) -> Option<Result<String>> {
    if !platform.is_mobile()
        || raw.len() > MAX_HTTP
        || !raw.strip_prefix(platform.account_callback()).is_some_and(|tail| tail.starts_with('?'))
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let exact = Url::parse(platform.account_callback()).ok()?;
    if url.scheme() != exact.scheme()
        || url.host_str() != exact.host_str()
        || url.port().is_some()
        || url.path() != exact.path()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    read_state_and_code(&url, state)
}

fn validate_authorization_url(
    value: &str,
    state: &str,
    challenge: &str,
    callback: &str,
) -> Result<()> {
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
        ("redirect_uri", callback),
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
    read_state_and_code(&url, state)
}

fn read_state_and_code(url: &Url, state: &str) -> Option<Result<String>> {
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

fn callback_page(parsed: &Option<Result<String>>) -> (&'static str, String) {
    let (http, state, status, title, lead, hint) = match parsed {
        Some(Ok(_)) => (
            "200 OK",
            "pending",
            "Browser step complete",
            "Return to Zibblu",
            "Zibblu is finishing your sign-in.",
            "If Zibblu does not come to the front, switch back to the app. You can close this tab once you are back.",
        ),
        Some(Err(_)) => (
            "400 Bad Request",
            "retry",
            "Sign-in canceled",
            "Try signing in again",
            "This sign-in did not complete.",
            "Return to Zibblu and choose Sign in with openUrain to start again.",
        ),
        None => (
            "400 Bad Request",
            "retry",
            "Invalid sign-in link",
            "Start again in Zibblu",
            "This browser link cannot complete sign-in.",
            "Open Zibblu and start a new sign-in instead of refreshing this page.",
        ),
    };
    let logo = STANDARD.encode(include_bytes!("account_callback/openurain-mark.webp"));
    let body = include_str!("account_callback/page.html")
        .replace("{{LOGO}}", &logo)
        .replace("{{STATE}}", state)
        .replace("{{STATUS}}", status)
        .replace("{{TITLE}}", title)
        .replace("{{LEAD}}", lead)
        .replace("{{GUIDE}}", hint);
    (http, body)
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
    let (status, body) = callback_page(&parsed);
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(response.as_bytes()).await;
    parsed.transpose()
}

#[cfg(test)]
mod tests {
    use super::read_callback;
    #[test]
    fn app_link_requires_exact_https_product_host_platform_path_and_state() {
        use super::{ClientPlatform, read_app_link};
        let read = |link| read_app_link(link, ClientPlatform::Ios, "xyz");
        assert_eq!(
            read("https://zibblu-api.openurain.com/openurain/callback/ios?state=xyz&code=ok")
                .unwrap()
                .unwrap(),
            "ok"
        );
        for bad in [
            "http://zibblu-api.openurain.com/openurain/callback/ios?state=xyz&code=ok",
            "https://zibblu-api.openurain.com.example.test/openurain/callback/ios?state=xyz&code=ok",
            "https://zibblu-api.openurain.com/openurain/callback/android?state=xyz&code=ok",
            "https://zibblu-api.openurain.com/openurain/callback/ios?state=no&code=ok",
            "https://zibblu-api.openurain.com/openurain/callback/ios?state=xyz&state=no&code=ok",
            "https://zibblu-api.openurain.com/openurain/callback/ios?state=xyz&code=ok#ignored",
            "https://zibblu-api.openurain.com/other/../openurain/callback/ios?state=xyz&code=ok",
            "https://zibblu-api.openurain.com:443/openurain/callback/ios?state=xyz&code=ok",
        ] {
            assert!(read(bad).is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn loopback_callback_serves_branded_pages_without_reflecting_oauth_values() {
        use super::{TcpListener, TcpStream, callback_request};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let state = "fixture-private-state";
        let code = "fixture-private-code";
        for (query, expected_status, heading) in [
            (
                format!("state={state}&code={code}"),
                "200 OK",
                "Return to Zibblu",
            ),
            (
                format!("state={state}&error=fixture-private-error"),
                "400 Bad Request",
                "Try signing in again",
            ),
            (
                format!("state=wrong-fixture-state&code={code}"),
                "400 Bad Request",
                "Start again in Zibblu",
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let serve = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                callback_request(&mut socket, state).await
            };
            let request = async {
                let mut socket = TcpStream::connect(address).await.unwrap();
                socket
                    .write_all(format!("GET /callback?{query} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
                    .await
                    .unwrap();
                let mut response = String::new();
                socket.read_to_string(&mut response).await.unwrap();
                response
            };
            let (result, response) = tokio::join!(serve, request);
            let (headers, body) = response.split_once("\r\n\r\n").unwrap();
            assert!(headers.starts_with(&format!("HTTP/1.1 {expected_status}\r\n")));
            for expected in [
                "Content-Type: text/html; charset=utf-8",
                "Cache-Control: no-store",
                "Referrer-Policy: no-referrer",
                "default-src 'none'",
            ] {
                assert!(headers.contains(expected));
            }
            assert!(headers.contains(&format!("Content-Length: {}", body.len())));
            assert!(body.contains(heading));
            assert!(body.contains("openUrain Account"));
            assert!(body.contains("data:image/webp;base64,"));
            for sensitive in [state, code, "wrong-fixture-state", "fixture-private-error", "<script"] {
                assert!(!body.contains(sensitive));
            }
            if expected_status == "200 OK" {
                assert_eq!(result.unwrap().as_deref(), Some(code));
            } else if heading == "Try signing in again" {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap(), None);
            }
        }
    }

    #[test]
    fn mobile_pending_only_matches_its_native_state_and_platform() {
        use super::{AccountBrowserSignIn, Api, ClientPlatform, Started, Zeroizing};

        for (platform, other) in [
            (ClientPlatform::Android, ClientPlatform::Ios),
            (ClientPlatform::Ios, ClientPlatform::Android),
        ] {
            let pending = AccountBrowserSignIn {
                api: Api::new("https://zibblu-api.openurain.com").unwrap(),
                started: Started { authorization_url: String::new(), state: "expected".into() },
                platform,
                verifier: Zeroizing::new(String::new()),
                key: Zeroizing::new(String::new()),
                created_at: std::time::Instant::now(),
            };
            let url = platform.account_callback();
            assert!(!pending.matches_app_link(&format!("{url}?state=other&code=test")));
            assert!(!pending.matches_app_link(&format!("{}?state=expected&code=test", other.account_callback())));
            assert!(pending.matches_app_link(&format!("{url}?state=expected&code=test")));
            assert!(pending.matches_app_link(&format!("{url}?state=expected&error=access_denied")));
        }
    }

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
