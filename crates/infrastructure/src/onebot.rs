use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

const ERROR_METADATA_KEY: &str = "__dice_keeper_onebot_error";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneBotEvent {
    pub time: i64,
    pub self_id: u64,
    pub post_type: String,
    #[serde(default)]
    pub message_type: Option<String>,
    #[serde(default)]
    pub meta_event_type: Option<String>,
    #[serde(default)]
    pub message_id: Option<i64>,
    #[serde(default)]
    pub user_id: Option<u64>,
    #[serde(default)]
    pub group_id: Option<u64>,
    #[serde(default)]
    pub raw_message: Option<String>,
    #[serde(default)]
    pub sender: Value,
    #[serde(default)]
    pub status: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneBotAction {
    pub action: String,
    pub params: Value,
    pub echo: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OneBotResponse {
    pub status: String,
    pub retcode: i32,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub echo: Option<String>,
}

#[derive(Deserialize)]
struct OneBotResponseWire {
    status: String,
    retcode: i32,
    #[serde(default)]
    data: Value,
    #[serde(default)]
    echo: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    wording: Option<String>,
}

impl<'de> Deserialize<'de> for OneBotResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = OneBotResponseWire::deserialize(deserializer)?;
        let mut data = wire.data;
        if wire.status != "ok" || wire.retcode != 0 {
            let message = wire.message.filter(|value| !value.trim().is_empty());
            let wording = wire.wording.filter(|value| !value.trim().is_empty());
            if message.is_some() || wording.is_some() {
                data = json!({
                    ERROR_METADATA_KEY: {
                        "data": data,
                        "message": message,
                        "wording": wording,
                    }
                });
            }
        }
        Ok(Self {
            status: wire.status,
            retcode: wire.retcode,
            data,
            echo: wire.echo,
        })
    }
}

impl OneBotResponse {
    pub fn error_message(&self) -> Option<&str> {
        self.data
            .pointer(&format!("/{ERROR_METADATA_KEY}/message"))
            .and_then(Value::as_str)
    }

    pub fn error_wording(&self) -> Option<&str> {
        self.data
            .pointer(&format!("/{ERROR_METADATA_KEY}/wording"))
            .and_then(Value::as_str)
    }
}

pub fn text_message(message: impl Into<String>) -> Value {
    json!([{"type": "text", "data": {"text": message.into()}}])
}

pub fn rich_message(message: impl Into<String>, image: Option<(&str, &[u8])>) -> Value {
    let mut segments = vec![json!({"type":"text","data":{"text":message.into()}})];
    if let Some((_content_type, data)) = image {
        segments.push(json!({
            "type":"image",
            "data":{"file":format!("base64://{}", STANDARD.encode(data))}
        }));
    }
    Value::Array(segments)
}

pub fn send_group_message(
    group_id: u64,
    message: impl Into<String>,
    echo: impl Into<String>,
) -> OneBotAction {
    OneBotAction {
        action: "send_group_msg".into(),
        params: json!({"group_id": group_id, "message": text_message(message)}),
        echo: echo.into(),
    }
}

pub fn send_group_rich_message(
    group_id: u64,
    message: impl Into<String>,
    image: Option<(&str, &[u8])>,
    echo: impl Into<String>,
) -> OneBotAction {
    OneBotAction {
        action: "send_group_msg".into(),
        params: json!({"group_id":group_id,"message":rich_message(message,image)}),
        echo: echo.into(),
    }
}

pub fn send_group_forward_message(
    group_id: u64,
    self_id: u64,
    messages: impl IntoIterator<Item = String>,
    echo: impl Into<String>,
) -> OneBotAction {
    let messages = messages
        .into_iter()
        .map(|message| {
            json!({
                "type": "node",
                "data": {
                    "name": "夜骰规则助手",
                    "uin": self_id.to_string(),
                    "content": text_message(message)
                }
            })
        })
        .collect::<Vec<_>>();
    OneBotAction {
        action: "send_group_forward_msg".into(),
        params: json!({"group_id": group_id, "messages": messages}),
        echo: echo.into(),
    }
}

pub fn send_private_message(
    user_id: u64,
    message: impl Into<String>,
    echo: impl Into<String>,
) -> OneBotAction {
    OneBotAction {
        action: "send_private_msg".into(),
        params: json!({"user_id": user_id, "message": text_message(message)}),
        echo: echo.into(),
    }
}

pub fn send_group_temporary_message(
    group_id: u64,
    user_id: u64,
    message: impl Into<String>,
    echo: impl Into<String>,
) -> OneBotAction {
    OneBotAction {
        action: "send_private_msg".into(),
        params: json!({
            "group_id": group_id,
            "user_id": user_id,
            "message": text_message(message),
        }),
        echo: echo.into(),
    }
}

pub fn send_private_rich_message(
    user_id: u64,
    message: impl Into<String>,
    image: Option<(&str, &[u8])>,
    echo: impl Into<String>,
) -> OneBotAction {
    OneBotAction {
        action: "send_private_msg".into(),
        params: json!({"user_id":user_id,"message":rich_message(message,image)}),
        echo: echo.into(),
    }
}

pub fn send_group_temporary_rich_message(
    group_id: u64,
    user_id: u64,
    message: impl Into<String>,
    image: Option<(&str, &[u8])>,
    echo: impl Into<String>,
) -> OneBotAction {
    OneBotAction {
        action: "send_private_msg".into(),
        params: json!({
            "group_id": group_id,
            "user_id": user_id,
            "message": rich_message(message, image),
        }),
        echo: echo.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_action_preserves_echo_for_response_correlation() {
        let action = send_group_message(42, "hello", "request-7");
        assert_eq!(action.action, "send_group_msg");
        assert_eq!(action.params["group_id"], 42);
        assert_eq!(action.params["message"][0]["type"], "text");
        assert_eq!(action.params["message"][0]["data"]["text"], "hello");
        assert_eq!(action.echo, "request-7");
    }

    #[test]
    fn text_segments_do_not_interpret_cq_codes() {
        let action = send_private_message(7, "[CQ:image,file=file:///private.txt]", "private-1");
        assert_eq!(action.action, "send_private_msg");
        assert_eq!(
            action.params["message"],
            json!([{
                "type":"text",
                "data":{"text":"[CQ:image,file=file:///private.txt]"}
            }])
        );
    }

    #[test]
    fn group_temporary_message_keeps_group_and_recipient_context() {
        let action = send_group_temporary_message(42, 7, "暗骰结果", "temporary-1");
        assert_eq!(action.action, "send_private_msg");
        assert_eq!(action.params["group_id"], 42);
        assert_eq!(action.params["user_id"], 7);
        assert_eq!(action.params["message"], text_message("暗骰结果"));
        assert_eq!(action.echo, "temporary-1");
    }

    #[test]
    fn group_temporary_rich_message_keeps_media_private() {
        let action = send_group_temporary_rich_message(
            42,
            7,
            "私密图片",
            Some(("image/png", b"png")),
            "temporary-rich-1",
        );
        assert_eq!(action.action, "send_private_msg");
        assert_eq!(action.params["group_id"], 42);
        assert_eq!(action.params["user_id"], 7);
        assert_eq!(action.params["message"][0]["data"]["text"], "私密图片");
        assert_eq!(action.params["message"][1]["data"]["file"], "base64://cG5n");
    }

    #[test]
    fn merged_rule_help_uses_safe_custom_forward_nodes() {
        let action = send_group_forward_message(
            42,
            10001,
            ["规则索引".to_owned(), "HP 计算".to_owned()],
            "forward-1",
        );
        assert_eq!(action.action, "send_group_forward_msg");
        assert_eq!(action.params["group_id"], 42);
        assert_eq!(action.params["messages"][0]["type"], "node");
        assert_eq!(action.params["messages"][0]["data"]["uin"], "10001");
        assert_eq!(
            action.params["messages"][1]["data"]["content"][0]["data"]["text"],
            "HP 计算"
        );
    }

    #[test]
    fn error_response_preserves_message_and_wording() {
        let response: OneBotResponse = serde_json::from_value(json!({
            "status":"failed",
            "retcode":1404,
            "data":null,
            "message":"unsupported action",
            "wording":"不支持的 API",
            "echo":"request-9"
        }))
        .unwrap();
        assert_eq!(response.error_message(), Some("unsupported action"));
        assert_eq!(response.error_wording(), Some("不支持的 API"));
        assert_eq!(response.echo.as_deref(), Some("request-9"));
    }
}
