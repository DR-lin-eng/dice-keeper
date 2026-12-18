use base64::{engine::general_purpose::STANDARD, Engine as _};
use dice_application::AppError;
use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

const QQ_TOKEN_URL: &str = "https://bots.qq.com/app/getAppAccessToken";
const QQ_PRODUCTION_API_BASE: &str = "https://api.bot.qq.com";
const QQ_SANDBOX_API_BASE: &str = "https://sandbox.api.bot.qq.com";
const MAX_QQ_ERROR_BODY_BYTES: usize = 4 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct QqOfficialCredentials {
    pub app_id: String,
    pub client_secret: String,
    #[serde(default)]
    pub sandbox: bool,
    #[serde(default = "default_intents")]
    pub intents: u64,
}

fn default_intents() -> u64 {
    (1 << 25) | (1 << 30)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayHello {
    pub heartbeat_interval: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayPayload {
    pub op: u8,
    #[serde(default)]
    pub d: Value,
    #[serde(default)]
    pub s: Option<u64>,
    #[serde(default)]
    pub t: Option<String>,
}

#[derive(Debug, Clone)]
struct AccessToken {
    value: String,
    expires_at: Instant,
}

pub struct QqOfficialClient {
    client: Client,
    app_id: String,
    client_secret: String,
    token: RwLock<Option<AccessToken>>,
    api_base: String,
}

impl QqOfficialClient {
    pub fn new(app_id: String, client_secret: String, sandbox: bool) -> Result<Self, AppError> {
        Ok(Self {
            client: Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| AppError::Internal(e.to_string()))?,
            app_id,
            client_secret,
            token: RwLock::new(None),
            api_base: if sandbox {
                QQ_SANDBOX_API_BASE
            } else {
                QQ_PRODUCTION_API_BASE
            }
            .into(),
        })
    }

    pub async fn access_token(&self) -> Result<String, AppError> {
        if let Some(token) = self
            .token
            .read()
            .await
            .as_ref()
            .filter(|t| t.expires_at > Instant::now() + Duration::from_secs(60))
        {
            return Ok(token.value.clone());
        }
        #[derive(Deserialize)]
        struct TokenResponse {
            access_token: String,
            expires_in: String,
        }
        let response = self
            .client
            .post(QQ_TOKEN_URL)
            .json(&json!({"appId": self.app_id, "clientSecret": self.client_secret}))
            .send()
            .await
            .map_err(|e| AppError::Upstream(e.to_string()))?;
        if !response.status().is_success() {
            return Err(qq_api_error(response, "QQ token endpoint").await);
        }
        let body: TokenResponse = response
            .json()
            .await
            .map_err(|e| AppError::Upstream(e.to_string()))?;
        let expires = body.expires_in.parse::<u64>().unwrap_or(7200);
        *self.token.write().await = Some(AccessToken {
            value: body.access_token.clone(),
            expires_at: Instant::now() + Duration::from_secs(expires),
        });
        Ok(body.access_token)
    }

    pub async fn send_group_message(
        &self,
        group_openid: &str,
        content: &str,
        msg_id: Option<&str>,
    ) -> Result<Value, AppError> {
        let url = format!("{}/v2/groups/{group_openid}/messages", self.api_base);
        let body = group_message_body(content, msg_id);
        for attempt in 0..3 {
            let token = self.access_token().await?;
            let response = self
                .client
                .post(&url)
                .header("Authorization", format!("QQBot {token}"))
                .header("X-Union-Appid", &self.app_id)
                .json(&body)
                .send()
                .await
                .map_err(|e| AppError::Upstream(e.to_string()))?;
            if response.status().is_success() {
                return response
                    .json()
                    .await
                    .map_err(|e| AppError::Upstream(e.to_string()));
            }
            let status = response.status();
            let retryable = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
            let error = qq_api_error(response, "QQ send").await;
            if retryable && attempt < 2 {
                tokio::time::sleep(Duration::from_millis(250 * (1 << attempt))).await;
                continue;
            }
            return Err(error);
        }
        Err(AppError::Upstream(
            "QQ send retry budget exhausted without a response".into(),
        ))
    }

    pub async fn send_group_rich_message(
        &self,
        group_openid: &str,
        content: &str,
        image: (&str, &[u8]),
        msg_id: Option<&str>,
    ) -> Result<Value, AppError> {
        let text_result = self
            .send_group_message(group_openid, content, msg_id)
            .await?;
        let token = self.access_token().await?;
        let upload = self
            .client
            .post(format!("{}/v2/groups/{group_openid}/files", self.api_base))
            .header("Authorization", format!("QQBot {token}"))
            .header("X-Union-Appid", &self.app_id)
            .json(&group_media_upload_body(image.0, image.1))
            .send()
            .await
            .map_err(|error| AppError::Upstream(error.to_string()))?;
        if !upload.status().is_success() {
            return Err(qq_api_error(upload, "QQ media upload").await);
        }
        let upload: Value = upload
            .json()
            .await
            .map_err(|error| AppError::Upstream(error.to_string()))?;
        let file_info = upload
            .get("file_info")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::Upstream("QQ media upload did not return file_info".into()))?;
        let token = self.access_token().await?;
        let sent = self
            .client
            .post(format!(
                "{}/v2/groups/{group_openid}/messages",
                self.api_base
            ))
            .header("Authorization", format!("QQBot {token}"))
            .header("X-Union-Appid", &self.app_id)
            .json(&group_media_message_body(file_info, msg_id, 2))
            .send()
            .await
            .map_err(|error| AppError::Upstream(error.to_string()))?;
        if !sent.status().is_success() {
            return Err(qq_api_error(sent, "QQ media send").await);
        }
        let media_result: Value = sent
            .json()
            .await
            .map_err(|error| AppError::Upstream(error.to_string()))?;
        Ok(json!({"text":text_result,"media":media_result}))
    }

    pub async fn gateway_url(&self) -> Result<String, AppError> {
        let token = self.access_token().await?;
        let response = self
            .client
            .get(format!("{}/gateway", self.api_base))
            .header("Authorization", format!("QQBot {token}"))
            .send()
            .await
            .map_err(|error| AppError::Upstream(error.to_string()))?;
        if !response.status().is_success() {
            return Err(qq_api_error(response, "QQ gateway endpoint").await);
        }
        #[derive(Deserialize)]
        struct GatewayResponse {
            url: String,
        }
        Ok(response
            .json::<GatewayResponse>()
            .await
            .map_err(|error| AppError::Upstream(error.to_string()))?
            .url)
    }

    pub fn identify_payload(
        &self,
        access_token: &str,
        intents: u64,
        resume: Option<(&str, u64)>,
    ) -> GatewayPayload {
        if let Some((session_id, seq)) = resume {
            GatewayPayload {
                op: 6,
                d: json!({"token": format!("QQBot {access_token}"), "session_id": session_id, "seq": seq}),
                s: None,
                t: None,
            }
        } else {
            GatewayPayload {
                op: 2,
                d: json!({"token": format!("QQBot {access_token}"), "intents": intents, "shard": [0, 1], "properties": {"$os": "linux", "$browser": "dice-keeper", "$device": "dice-keeper"}}),
                s: None,
                t: None,
            }
        }
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }
}

fn group_message_body(content: &str, msg_id: Option<&str>) -> Value {
    let mut body = json!({"content": content, "msg_type": 0});
    if let Some(msg_id) = msg_id {
        body["msg_id"] = Value::String(msg_id.into());
    }
    body
}

fn group_media_upload_body(_content_type: &str, data: &[u8]) -> Value {
    json!({
        "file_type":1,
        "file_data":STANDARD.encode(data),
        "srv_send_msg":false,
    })
}

fn group_media_message_body(file_info: &str, msg_id: Option<&str>, msg_seq: u32) -> Value {
    let mut body = json!({
        "content":" ",
        "msg_type":7,
        "media":{"file_info":file_info},
        "msg_seq":msg_seq,
    });
    if let Some(msg_id) = msg_id {
        body["msg_id"] = Value::String(msg_id.into());
    }
    body
}

async fn qq_api_error(response: reqwest::Response, operation: &str) -> AppError {
    let status = response.status();
    let header_trace_id = response
        .headers()
        .get("x-tps-trace-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut body = Vec::new();
    let mut truncated = false;
    let mut read_error = None;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(chunk) => {
                let remaining = MAX_QQ_ERROR_BODY_BYTES.saturating_sub(body.len());
                if remaining == 0 {
                    truncated = true;
                    break;
                }
                let take = remaining.min(chunk.len());
                body.extend_from_slice(&chunk[..take]);
                if take < chunk.len() {
                    truncated = true;
                    break;
                }
            }
            Err(error) => {
                read_error = Some(error.to_string());
                break;
            }
        }
    }
    AppError::Upstream(format_qq_api_error(
        operation,
        status,
        header_trace_id.as_deref(),
        &body,
        truncated,
        read_error.as_deref(),
    ))
}

fn format_qq_api_error(
    operation: &str,
    status: StatusCode,
    header_trace_id: Option<&str>,
    body: &[u8],
    truncated: bool,
    read_error: Option<&str>,
) -> String {
    let parsed = serde_json::from_slice::<Value>(body).ok();
    let err_code = parsed
        .as_ref()
        .and_then(|value| value.get("err_code"))
        .and_then(compact_json_field);
    let code = parsed
        .as_ref()
        .and_then(|value| value.get("code"))
        .and_then(compact_json_field);
    let message = parsed
        .as_ref()
        .and_then(|value| value.get("message"))
        .and_then(compact_json_field);
    let trace_id = parsed
        .as_ref()
        .and_then(|value| value.get("trace_id"))
        .and_then(compact_json_field)
        .or_else(|| header_trace_id.map(|value| sanitize_detail(value, 160)));

    let mut details = Vec::new();
    if let Some(value) = err_code.as_deref() {
        details.push(format!("err_code={value}"));
    }
    if let Some(value) = code.as_deref() {
        details.push(format!("code={value}"));
    }
    if let Some(value) = message.as_deref() {
        details.push(format!("message={value}"));
    }
    if let Some(value) = trace_id.as_deref() {
        details.push(format!("trace_id={value}"));
    }
    if err_code.is_none() && code.is_none() && message.is_none() && !body.is_empty() {
        details.push(format!(
            "body={}",
            sanitize_detail(&String::from_utf8_lossy(body), 512)
        ));
    }
    if let Some(value) = err_code.as_deref().and_then(qq_error_hint) {
        details.push(format!("hint={value}"));
    }
    if truncated {
        details.push("body_truncated=true".into());
    }
    if let Some(error) = read_error {
        details.push(format!("body_read_error={}", sanitize_detail(error, 160)));
    }

    if details.is_empty() {
        format!("{operation} returned {status}")
    } else {
        format!("{operation} returned {status} ({})", details.join(", "))
    }
}

fn compact_json_field(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(sanitize_detail(value, 512)),
        Value::Number(value) => Some(value.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn sanitize_detail(value: &str, max_chars: usize) -> String {
    let mut output = String::new();
    let mut previous_space = true;
    let mut character_count = 0;
    for character in value.chars() {
        if character_count >= max_chars {
            break;
        }
        if character.is_whitespace() || character.is_control() {
            if !previous_space {
                output.push(' ');
                previous_space = true;
                character_count += 1;
            }
        } else {
            output.push(character);
            previous_space = false;
            character_count += 1;
        }
    }
    output.trim().to_owned()
}

fn qq_error_hint(err_code: &str) -> Option<&'static str> {
    match err_code {
        "40034105" => Some(
            "QQ 官方未授权主动群消息；请在开放平台检查主动消息权限，或在群内 @机器人触发被动回复",
        ),
        "40034100" => Some("QQ 官方主动消息触发频控；请稍后重试"),
        "40034101" | "40054003" => Some("机器人当前不是该群成员；请重新同步群关系"),
        "40034024" => Some("回复消息 ID 无效或越权"),
        "40034128" => Some("被动回复已超过 5 分钟或 5 次限制"),
        "40054005" => Some("消息被去重；请使用新的回复序号"),
        "40054010" => Some("QQ 官方不允许该消息中的 URL"),
        "40054016" => Some("QQ 官方判定机器人已下线"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_api_domains_follow_the_official_call_guide() {
        let production = QqOfficialClient::new("app".into(), "secret".into(), false).unwrap();
        let sandbox = QqOfficialClient::new("app".into(), "secret".into(), true).unwrap();
        assert_eq!(production.api_base, "https://api.bot.qq.com");
        assert_eq!(sandbox.api_base, "https://sandbox.api.bot.qq.com");
    }

    #[test]
    fn group_message_payload_distinguishes_active_and_passive_messages() {
        assert_eq!(
            group_message_body("来自网页", None),
            json!({"content":"来自网页","msg_type":0})
        );
        assert_eq!(
            group_message_body("检定结果", Some("ROBOT1.0_message")),
            json!({"content":"检定结果","msg_type":0,"msg_id":"ROBOT1.0_message"})
        );
    }

    #[test]
    fn group_media_payload_uses_structured_upload_and_message_fields() {
        assert_eq!(
            group_media_upload_body("image/png", b"png"),
            json!({"file_type":1,"file_data":"cG5n","srv_send_msg":false})
        );
        assert_eq!(
            group_media_message_body("file-token", Some("event-1"), 2),
            json!({"content":" ","msg_type":7,"media":{"file_info":"file-token"},"msg_id":"event-1","msg_seq":2})
        );
    }

    #[test]
    fn qq_error_details_keep_actionable_fields_and_bound_untrusted_text() {
        let body = r#"{"err_code":40034105,"code":11253,"message":"主动消息发送失败，\n无权限","trace_id":"trace-body"}"#;
        let error = format_qq_api_error(
            "QQ send",
            StatusCode::BAD_REQUEST,
            Some("trace-header"),
            body.as_bytes(),
            false,
            None,
        );
        assert!(error.contains("400 Bad Request"));
        assert!(error.contains("err_code=40034105"));
        assert!(error.contains("code=11253"));
        assert!(error.contains("message=主动消息发送失败， 无权限"));
        assert!(error.contains("trace_id=trace-body"));
        assert!(error.contains("hint=QQ 官方未授权主动群消息"));
        assert!(!error.contains('\n'));
    }

    #[test]
    fn qq_error_details_fall_back_to_trace_header_and_plain_body() {
        let error = format_qq_api_error(
            "QQ gateway endpoint",
            StatusCode::BAD_GATEWAY,
            Some("trace-header"),
            b"plain\r\nupstream failure",
            true,
            None,
        );
        assert!(error.contains("trace_id=trace-header"));
        assert!(error.contains("body=plain upstream failure"));
        assert!(error.contains("body_truncated=true"));
    }

    #[test]
    fn identify_uses_access_token_and_resume_sequence() {
        let client = QqOfficialClient::new("app".into(), "secret".into(), true).unwrap();
        let identify = client.identify_payload("access-value", 7, None);
        assert_eq!(identify.op, 2);
        assert_eq!(identify.d["token"], "QQBot access-value");
        let resume = client.identify_payload("access-value", 7, Some(("session", 9)));
        assert_eq!(resume.op, 6);
        assert_eq!(resume.d["seq"], 9);
    }
}
