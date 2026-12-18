use qrcode::{render::svg, QrCode};
use reqwest::{redirect::Policy, Client, Response, Url};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, sync::Arc, time::Duration};
use tokio::{sync::Mutex, time::Instant};

const MAX_CONTROL_RESPONSE_BYTES: usize = 256 * 1024;
const CREDENTIAL_TTL: Duration = Duration::from_secs(50 * 60);
pub(crate) const DEFAULT_MANAGED_SLOT: &str = "1";

#[derive(Clone, Default)]
pub(crate) struct ManagedNapcatRegistry {
    clients: Arc<BTreeMap<String, Arc<ManagedNapcatClient>>>,
}

#[derive(Clone)]
pub(crate) struct ManagedNapcatClient {
    inner: Arc<ManagedNapcatInner>,
}

struct ManagedNapcatInner {
    client: Client,
    base_url: Url,
    webui_token: String,
    onebot_token: String,
    reverse_ws_url: String,
    component_version: String,
    credential: Mutex<Option<CachedCredential>>,
    onebot_configured: Mutex<bool>,
}

#[derive(Clone)]
struct CachedCredential {
    value: String,
    expires_at: Instant,
}

#[derive(Debug, Clone)]
pub(crate) struct ManagedNapcatStatus {
    pub(crate) is_login: bool,
    pub(crate) is_offline: bool,
    pub(crate) qrcode_url: Option<String>,
    pub(crate) login_error: Option<String>,
    pub(crate) qrcode_updated_at: Option<String>,
}

#[derive(Deserialize)]
struct NapcatEnvelope<T> {
    code: i64,
    #[serde(default)]
    message: String,
    data: Option<T>,
}

#[derive(Deserialize)]
struct LoginResponse {
    #[serde(rename = "Credential")]
    credential: Option<String>,
    #[serde(default, rename = "require2FA")]
    require_2fa: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginStatusResponse {
    is_login: bool,
    #[serde(default)]
    is_offline: bool,
    #[serde(default)]
    qrcodeurl: String,
    #[serde(default)]
    login_error: String,
}

impl ManagedNapcatRegistry {
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let configured = match env::var("NAPCAT_WEBUI_URLS") {
            Ok(value) if !value.trim().is_empty() => parse_managed_origins(value)?,
            _ => match env::var("NAPCAT_WEBUI_URL") {
                Ok(value) if !value.trim().is_empty() => {
                    vec![(DEFAULT_MANAGED_SLOT.to_owned(), value)]
                }
                _ => Vec::new(),
            },
        };
        if configured.is_empty() {
            return Ok(Self::default());
        }
        let onebot_token =
            crate::state::secret_env_or_file("ONEBOT_ACCESS_TOKEN", "ONEBOT_ACCESS_TOKEN_FILE")?
                .ok_or_else(|| anyhow::anyhow!("managed NapCat requires ONEBOT_ACCESS_TOKEN"))?;
        let webui_token =
            crate::state::secret_env_or_file("NAPCAT_WEBUI_TOKEN", "NAPCAT_WEBUI_TOKEN_FILE")?
                .unwrap_or_else(|| onebot_token.clone());
        let component_version =
            env::var("NAPCAT_COMPONENT_VERSION").unwrap_or_else(|_| "Docker managed".to_owned());
        let reverse_base = env::var("NAPCAT_REVERSE_WS_BASE_URL")
            .unwrap_or_else(|_| "ws://app:8080/integrations/onebot/v11/ws".to_owned());
        let legacy_reverse = env::var("NAPCAT_REVERSE_WS_URL").ok();
        let single = configured.len() == 1;
        let mut clients = BTreeMap::new();
        for (slot, base_url) in configured {
            let reverse_ws_url = if single {
                legacy_reverse
                    .clone()
                    .unwrap_or(managed_reverse_ws_url(&reverse_base, &slot)?)
            } else {
                managed_reverse_ws_url(&reverse_base, &slot)?
            };
            let client = ManagedNapcatClient::new(
                &base_url,
                webui_token.clone(),
                onebot_token.clone(),
                reverse_ws_url,
                component_version.clone(),
            )?;
            clients.insert(slot, Arc::new(client));
        }
        Ok(Self {
            clients: Arc::new(clients),
        })
    }

    pub(crate) fn get(&self, slot: &str) -> Option<Arc<ManagedNapcatClient>> {
        self.clients.get(slot).cloned()
    }

    pub(crate) fn slots(&self) -> Vec<String> {
        self.clients.keys().cloned().collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.clients.is_empty()
    }
}

fn parse_managed_origins(value: String) -> anyhow::Result<Vec<(String, String)>> {
    let mut origins = Vec::new();
    for entry in value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let (slot, origin) = entry.split_once('=').ok_or_else(|| {
            anyhow::anyhow!("NAPCAT_WEBUI_URLS entries must use slot=http(s)://host")
        })?;
        let slot = slot.trim();
        if !valid_managed_slot(slot) || origins.iter().any(|(existing, _)| existing == slot) {
            anyhow::bail!("NAPCAT_WEBUI_URLS contains an invalid or duplicate slot");
        }
        origins.push((slot.to_owned(), origin.trim().to_owned()));
    }
    if origins.is_empty() {
        anyhow::bail!("NAPCAT_WEBUI_URLS must contain at least one slot");
    }
    origins.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(origins)
}

pub(crate) fn valid_managed_slot(slot: &str) -> bool {
    !slot.is_empty()
        && slot.len() <= 32
        && slot
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn managed_reverse_ws_url(base: &str, slot: &str) -> anyhow::Result<String> {
    let mut url = Url::parse(base)?;
    if !matches!(url.scheme(), "ws" | "wss")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        anyhow::bail!(
            "NAPCAT_REVERSE_WS_BASE_URL must be a WS(S) URL without credentials or query"
        );
    }
    url.query_pairs_mut()
        .append_pair("managed", "1")
        .append_pair("slot", slot);
    Ok(url.into())
}

impl ManagedNapcatClient {
    fn new(
        base_url: &str,
        webui_token: String,
        onebot_token: String,
        reverse_ws_url: String,
        component_version: String,
    ) -> anyhow::Result<Self> {
        for (name, token) in [
            ("NAPCAT_WEBUI_TOKEN", &webui_token),
            ("ONEBOT_ACCESS_TOKEN", &onebot_token),
        ] {
            if !(24..=512).contains(&token.len())
                || !token.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
            {
                anyhow::bail!("{name} must contain 24-512 printable ASCII characters");
            }
        }
        let mut base_url = Url::parse(base_url)?;
        if !matches!(base_url.scheme(), "http" | "https")
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            anyhow::bail!("NAPCAT_WEBUI_URL must be an HTTP(S) origin without credentials");
        }
        if !base_url.path().ends_with('/') {
            base_url.set_path(&format!("{}/", base_url.path()));
        }
        let reverse_url = Url::parse(&reverse_ws_url)?;
        if !matches!(reverse_url.scheme(), "ws" | "wss")
            || reverse_url.host_str().is_none()
            || !reverse_url.username().is_empty()
            || reverse_url.password().is_some()
            || reverse_url.fragment().is_some()
            || reverse_ws_url.len() > 2048
        {
            anyhow::bail!("NAPCAT_REVERSE_WS_URL must be a bounded WS(S) URL without credentials");
        }
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .redirect(Policy::none())
            .build()?;
        Ok(Self {
            inner: Arc::new(ManagedNapcatInner {
                client,
                base_url,
                webui_token,
                onebot_token,
                reverse_ws_url,
                component_version,
                credential: Mutex::new(None),
                onebot_configured: Mutex::new(false),
            }),
        })
    }

    pub(crate) fn component_version(&self) -> &str {
        &self.inner.component_version
    }

    pub(crate) async fn status(&self) -> Result<ManagedNapcatStatus, String> {
        let response = self
            .post::<LoginStatusResponse>("api/QQLogin/CheckLoginStatus", json!({}))
            .await?
            .ok_or_else(|| "NapCat returned no login status".to_owned())?;
        if response.is_login {
            self.ensure_onebot_config().await?;
        } else {
            *self.inner.onebot_configured.lock().await = false;
        }
        let qrcode_url =
            (!response.qrcodeurl.trim().is_empty()).then(|| response.qrcodeurl.trim().to_owned());
        let qrcode_updated_at = qrcode_url.as_deref().map(stable_qrcode_version);
        Ok(ManagedNapcatStatus {
            is_login: response.is_login,
            is_offline: response.is_offline,
            qrcode_url,
            login_error: (!response.login_error.trim().is_empty())
                .then(|| bounded_message(&response.login_error)),
            qrcode_updated_at,
        })
    }

    pub(crate) async fn prepare_login(&self) -> Result<ManagedNapcatStatus, String> {
        let status = self.status().await?;
        if status.is_login {
            return Ok(status);
        }
        if status.is_offline {
            let _: Option<Value> = self.post("api/QQLogin/RestartNapCat", json!({})).await?;
            return Ok(status);
        }
        match self
            .post::<Value>("api/QQLogin/RefreshQRcode", json!({}))
            .await
        {
            Ok(_) => self.status().await,
            Err(error) if is_already_logged_in_error(&error) => {
                // NapCat can reject a QR refresh after login while its status endpoint still lags.
                self.ensure_onebot_config().await?;
                Ok(ManagedNapcatStatus {
                    is_login: true,
                    is_offline: false,
                    qrcode_url: None,
                    login_error: None,
                    qrcode_updated_at: None,
                })
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) async fn switch_account(&self) -> Result<(), String> {
        let _: Option<Value> = self
            .post("api/QQLogin/SetQuickLoginQQ", json!({"uin":""}))
            .await?;
        *self.inner.onebot_configured.lock().await = false;
        let _: Option<Value> = self.post("api/QQLogin/RestartNapCat", json!({})).await?;
        *self.inner.credential.lock().await = None;
        Ok(())
    }

    pub(crate) async fn qrcode_svg(&self) -> Result<Vec<u8>, String> {
        let status = self.status().await?;
        let qrcode_url = status
            .qrcode_url
            .ok_or_else(|| "QQ login QR code is not ready".to_owned())?;
        if qrcode_url.len() > 4096 {
            return Err("QQ login QR code payload is unexpectedly large".into());
        }
        let code = QrCode::new(qrcode_url.as_bytes())
            .map_err(|_| "QQ login QR code payload is invalid".to_owned())?;
        Ok(code
            .render::<svg::Color>()
            .min_dimensions(320, 320)
            .quiet_zone(true)
            .build()
            .into_bytes())
    }

    async fn ensure_onebot_config(&self) -> Result<(), String> {
        let mut configured = self.inner.onebot_configured.lock().await;
        if *configured {
            return Ok(());
        }
        let config = json!({
            "network": {
                "httpServers": [],
                "httpSseServers": [],
                "httpClients": [],
                "websocketServers": [],
                "websocketClients": [{
                    "name": "dice-keeper-managed",
                    "enable": true,
                    "url": self.inner.reverse_ws_url,
                    "messagePostFormat": "array",
                    "reportSelfMessage": false,
                    "reconnectInterval": 5000,
                    "token": self.inner.onebot_token,
                    "debug": false,
                    "heartInterval": 30000,
                    "verifyCertificate": true
                }],
                "plugins": []
            },
            "musicSignUrl": "",
            "enableLocalFile2Url": true,
            "parseMultMsg": false,
            "imageDownloadProxy": "",
            "timeout": {
                "baseTimeout": 10000,
                "uploadSpeedKBps": 256,
                "downloadSpeedKBps": 256,
                "maxTimeout": 1800000
            }
        });
        let serialized = serde_json::to_string(&config)
            .map_err(|_| "cannot encode managed OneBot configuration".to_owned())?;
        match self
            .post::<Value>("api/OB11Config/SetConfig", json!({"config": serialized}))
            .await
        {
            Ok(_) => {}
            Err(error) if is_already_logged_in_error(&error) => {}
            Err(error) => return Err(error),
        }
        *configured = true;
        Ok(())
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: Value,
    ) -> Result<Option<T>, String> {
        for attempt in 0..2 {
            let credential = self.credential().await?;
            let url = self
                .inner
                .base_url
                .join(path)
                .map_err(|_| "NapCat control URL is invalid".to_owned())?;
            let response = self
                .inner
                .client
                .post(url)
                .bearer_auth(&credential)
                .json(&body)
                .send()
                .await
                .map_err(|error| format!("NapCat control request failed: {error}"))?;
            let envelope: NapcatEnvelope<T> = decode_response(response).await?;
            if envelope.code == 0 {
                return Ok(envelope.data);
            }
            if attempt == 0 && is_auth_error(&envelope.message) {
                *self.inner.credential.lock().await = None;
                continue;
            }
            return Err(format!(
                "NapCat rejected the request: {}",
                bounded_message(&envelope.message)
            ));
        }
        Err("NapCat authentication failed".into())
    }

    async fn credential(&self) -> Result<String, String> {
        let mut cached = self.inner.credential.lock().await;
        let now = Instant::now();
        if let Some(credential) = cached.as_ref().filter(|value| value.expires_at > now) {
            return Ok(credential.value.clone());
        }
        let hash = format!(
            "{:x}",
            Sha256::digest(format!("{}.napcat", self.inner.webui_token).as_bytes())
        );
        let url = self
            .inner
            .base_url
            .join("api/auth/login")
            .map_err(|_| "NapCat login URL is invalid".to_owned())?;
        let response = self
            .inner
            .client
            .post(url)
            .json(&json!({"hash":hash}))
            .send()
            .await
            .map_err(|error| format!("NapCat WebUI is unavailable: {error}"))?;
        let envelope: NapcatEnvelope<LoginResponse> = decode_response(response).await?;
        if envelope.code != 0 {
            return Err(format!(
                "NapCat authentication failed: {}",
                bounded_message(&envelope.message)
            ));
        }
        let data = envelope
            .data
            .ok_or_else(|| "NapCat authentication returned no data".to_owned())?;
        if data.require_2fa {
            return Err("NapCat WebUI 2FA is not supported by managed mode".into());
        }
        let credential = data
            .credential
            .filter(|value| !value.is_empty() && value.len() <= 16 * 1024)
            .ok_or_else(|| "NapCat authentication returned no credential".to_owned())?;
        *cached = Some(CachedCredential {
            value: credential.clone(),
            expires_at: now + CREDENTIAL_TTL,
        });
        Ok(credential)
    }
}

async fn decode_response<T: DeserializeOwned>(response: Response) -> Result<T, String> {
    if !response.status().is_success() {
        return Err(format!(
            "NapCat control request returned HTTP {}",
            response.status()
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_CONTROL_RESPONSE_BYTES as u64)
    {
        return Err("NapCat control response is unexpectedly large".into());
    }
    let content = response
        .bytes()
        .await
        .map_err(|error| format!("cannot read NapCat control response: {error}"))?;
    if content.len() > MAX_CONTROL_RESPONSE_BYTES {
        return Err("NapCat control response is unexpectedly large".into());
    }
    serde_json::from_slice(&content)
        .map_err(|_| "NapCat returned an invalid control response".to_owned())
}

fn is_auth_error(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("unauthorized")
        || message.contains("authorization failed")
        || message.contains("credential")
        || message.contains("token has been revoked")
}

fn is_already_logged_in_error(message: &str) -> bool {
    let normalized = message.to_ascii_lowercase();
    normalized.contains("qq is logined")
        || normalized.contains("already logged in")
        || message.contains("已登录")
}

fn bounded_message(message: &str) -> String {
    message
        .chars()
        .filter(|value| !value.is_control())
        .take(240)
        .collect()
}

fn stable_qrcode_version(qrcode_url: &str) -> String {
    let digest = Sha256::digest(qrcode_url.as_bytes());
    format!("{digest:x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::Json, http::HeaderMap, routing::post, Router};
    use serde_json::json;

    async fn login(Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(
            body["hash"],
            format!(
                "{:x}",
                Sha256::digest(b"managed-test-token-1234567890.napcat")
            )
        );
        Json(json!({"code":0,"message":"success","data":{"Credential":"test-credential"}}))
    }

    async fn status(headers: HeaderMap) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        Json(json!({
            "code":0,
            "message":"success",
            "data":{
                "isLogin":false,
                "isOffline":false,
                "qrcodeurl":"https://txz.qq.com/p?k=managed-test",
                "loginError":""
            }
        }))
    }

    async fn refresh(headers: HeaderMap) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        Json(json!({"code":0,"message":"success","data":null}))
    }

    async fn refresh_already_logged_in(headers: HeaderMap) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        Json(json!({"code":1,"message":"QQ Is Logined","data":null}))
    }

    async fn logged_in(headers: HeaderMap) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        Json(json!({
            "code":0,
            "message":"success",
            "data":{"isLogin":true,"isOffline":false,"qrcodeurl":"","loginError":""}
        }))
    }

    async fn offline(headers: HeaderMap) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        Json(json!({
            "code":0,
            "message":"success",
            "data":{"isLogin":false,"isOffline":true,"qrcodeurl":"","loginError":""}
        }))
    }

    async fn restart(headers: HeaderMap) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        Json(json!({"code":0,"message":"success","data":{"message":"Restart initiated"}}))
    }

    async fn clear_quick_login(headers: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        assert_eq!(body, json!({"uin":""}));
        Json(json!({"code":0,"message":"success","data":null}))
    }

    async fn set_config(headers: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer test-credential")
        );
        let config: Value = serde_json::from_str(body["config"].as_str().unwrap()).unwrap();
        let client = &config["network"]["websocketClients"][0];
        assert_eq!(client["name"], "dice-keeper-managed");
        assert_eq!(
            client["url"],
            "ws://app:8080/integrations/onebot/v11/ws?managed=1"
        );
        assert_eq!(client["token"], "managed-onebot-token-123456789");
        assert_eq!(config["network"]["httpServers"], json!([]));
        assert_eq!(config["network"]["websocketServers"], json!([]));
        assert_eq!(config["enableLocalFile2Url"], true);
        Json(json!({"code":0,"message":"success","data":null}))
    }

    async fn set_config_already_logged_in(
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Json<Value> {
        let _ = set_config(headers, Json(body)).await;
        Json(json!({"code":1,"message":"QQ Is Logined","data":null}))
    }

    #[tokio::test]
    async fn managed_client_authenticates_reads_status_and_renders_qrcode() {
        let app = Router::new()
            .route("/api/auth/login", post(login))
            .route("/api/QQLogin/CheckLoginStatus", post(status))
            .route("/api/QQLogin/RefreshQRcode", post(refresh));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = ManagedNapcatClient::new(
            &format!("http://{address}"),
            "managed-test-token-1234567890".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1".into(),
            "test".into(),
        )
        .unwrap();

        let status = client.status().await.unwrap();
        assert!(!status.is_login);
        let version = status.qrcode_updated_at.expect("qrcode cache version");
        assert_eq!(version.len(), 64);
        assert!(version.bytes().all(|value| value.is_ascii_hexdigit()));
        client.prepare_login().await.unwrap();
        let svg = String::from_utf8(client.qrcode_svg().await.unwrap()).unwrap();
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg"));

        server.abort();
    }

    #[tokio::test]
    async fn managed_client_applies_account_config_after_login() {
        let app = Router::new()
            .route("/api/auth/login", post(login))
            .route("/api/QQLogin/CheckLoginStatus", post(logged_in))
            .route("/api/OB11Config/SetConfig", post(set_config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = ManagedNapcatClient::new(
            &format!("http://{address}"),
            "managed-test-token-1234567890".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1".into(),
            "test".into(),
        )
        .unwrap();

        assert!(client.status().await.unwrap().is_login);
        assert!(client.status().await.unwrap().is_login);
        server.abort();
    }

    #[tokio::test]
    async fn prepare_login_accepts_already_logged_in_refresh_response() {
        let app = Router::new()
            .route("/api/auth/login", post(login))
            .route("/api/QQLogin/CheckLoginStatus", post(status))
            .route(
                "/api/QQLogin/RefreshQRcode",
                post(refresh_already_logged_in),
            )
            .route("/api/OB11Config/SetConfig", post(set_config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = ManagedNapcatClient::new(
            &format!("http://{address}"),
            "managed-test-token-1234567890".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1".into(),
            "test".into(),
        )
        .unwrap();

        let status = client.prepare_login().await.unwrap();
        assert!(status.is_login);
        assert!(!status.is_offline);
        assert!(status.qrcode_url.is_none());
        assert!(status.login_error.is_none());

        server.abort();
    }

    #[tokio::test]
    async fn status_accepts_already_logged_in_while_applying_onebot_config() {
        let app = Router::new()
            .route("/api/auth/login", post(login))
            .route("/api/QQLogin/CheckLoginStatus", post(logged_in))
            .route(
                "/api/OB11Config/SetConfig",
                post(set_config_already_logged_in),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = ManagedNapcatClient::new(
            &format!("http://{address}"),
            "managed-test-token-1234567890".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1".into(),
            "test".into(),
        )
        .unwrap();

        assert!(client.status().await.unwrap().is_login);
        assert!(client.status().await.unwrap().is_login);

        server.abort();
    }

    #[tokio::test]
    async fn managed_client_restarts_an_offline_retained_session() {
        let app = Router::new()
            .route("/api/auth/login", post(login))
            .route("/api/QQLogin/CheckLoginStatus", post(offline))
            .route("/api/QQLogin/RestartNapCat", post(restart));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = ManagedNapcatClient::new(
            &format!("http://{address}"),
            "managed-test-token-1234567890".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1".into(),
            "test".into(),
        )
        .unwrap();

        let status = client.prepare_login().await.unwrap();
        assert!(status.is_offline);
        assert!(!status.is_login);
        server.abort();
    }

    #[tokio::test]
    async fn managed_client_clears_quick_login_before_switching_account() {
        let app = Router::new()
            .route("/api/auth/login", post(login))
            .route("/api/QQLogin/SetQuickLoginQQ", post(clear_quick_login))
            .route("/api/QQLogin/RestartNapCat", post(restart));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = ManagedNapcatClient::new(
            &format!("http://{address}"),
            "managed-test-token-1234567890".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1&slot=2".into(),
            "test".into(),
        )
        .unwrap();

        client.switch_account().await.unwrap();
        assert!(client.inner.credential.lock().await.is_none());
        server.abort();
    }

    #[test]
    fn managed_registry_parses_multiple_slots_and_builds_scoped_ws_urls() {
        assert_eq!(
            parse_managed_origins("2=http://napcat-2:6099, 1=http://napcat:6099".to_owned())
                .unwrap(),
            vec![
                ("1".to_owned(), "http://napcat:6099".to_owned()),
                ("2".to_owned(), "http://napcat-2:6099".to_owned()),
            ]
        );
        assert_eq!(
            managed_reverse_ws_url("ws://app:8080/integrations/onebot/v11/ws", "secondary")
                .unwrap(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1&slot=secondary"
        );
        assert!(parse_managed_origins("1=http://a,1=http://b".to_owned()).is_err());
        assert!(
            managed_reverse_ws_url("ws://app:8080/integrations/onebot/v11/ws?managed=1", "1")
                .is_err()
        );
    }

    #[test]
    fn managed_client_rejects_weak_tokens_and_credential_urls() {
        assert!(ManagedNapcatClient::new(
            "http://napcat:6099",
            "short".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1".into(),
            "test".into()
        )
        .is_err());
        assert!(ManagedNapcatClient::new(
            "http://user:pass@napcat:6099",
            "managed-test-token-1234567890".into(),
            "managed-onebot-token-123456789".into(),
            "ws://app:8080/integrations/onebot/v11/ws?managed=1".into(),
            "test".into()
        )
        .is_err());
    }
}
