use base64::{engine::general_purpose::STANDARD, Engine as _};
use dice_application::AppError;
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::HashSet;
use uuid::Uuid;

use crate::state::{AppState, ServerEvent};

const MAX_CHAT_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_CHAT_IMAGES_PER_MESSAGE: usize = 8;
const MAX_SOURCE_FILE_LENGTH: usize = 2_048;
const MAX_BASE64_LENGTH: usize = (MAX_CHAT_IMAGE_BYTES * 4 / 3) + 16;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CqImageReference {
    source_file: String,
    source_url: Option<String>,
}

pub(crate) async fn cache_onebot_message_images(
    state: AppState,
    self_id: u64,
    message_id: Uuid,
    content: String,
) {
    for image in cq_image_references(&content) {
        match fetch_onebot_image(&state, self_id, &image).await {
            Ok(data) => {
                if let Err(error) =
                    store_chat_image(&state, message_id, &image.source_file, data).await
                {
                    tracing::warn!(
                        %error,
                        %message_id,
                        source_file = %image.source_file,
                        "failed to store OneBot chat image"
                    );
                }
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    %message_id,
                    self_id,
                    source_file = %image.source_file,
                    "failed to cache OneBot chat image"
                );
            }
        }
    }
}

async fn fetch_onebot_image(
    state: &AppState,
    self_id: u64,
    image: &CqImageReference,
) -> Result<Vec<u8>, AppError> {
    let response = state
        .onebot
        .request_image(self_id, &image.source_file)
        .await;
    let mut onebot_error = None;
    let mut candidate_urls = Vec::new();

    match response {
        Ok(response) => {
            if let Some(encoded) = response.get("base64").and_then(Value::as_str) {
                match decode_image_base64(encoded) {
                    Ok(data) => return Ok(data),
                    Err(error) => onebot_error = Some(error),
                }
            }
            if let Some(url) = response
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| trusted_qq_image_url(url))
            {
                candidate_urls.push(url.to_owned());
            }
        }
        Err(error) => onebot_error = Some(error),
    }

    if let Some(url) = image.source_url.as_deref() {
        if !candidate_urls.iter().any(|candidate| candidate == url) {
            candidate_urls.push(url.to_owned());
        }
    }

    let mut download_error = None;
    for url in candidate_urls {
        match download_qq_image(state, &url).await {
            Ok(data) => return Ok(data),
            Err(error) => download_error = Some(error),
        }
    }

    Err(download_error.or(onebot_error).unwrap_or_else(|| {
        AppError::Upstream("OneBot get_image 未返回 Base64 或可访问的 QQ 图片地址".into())
    }))
}

fn decode_image_base64(encoded: &str) -> Result<Vec<u8>, AppError> {
    let encoded = encoded
        .trim()
        .strip_prefix("base64://")
        .unwrap_or(encoded.trim());
    if encoded.is_empty() || encoded.len() > MAX_BASE64_LENGTH {
        return Err(AppError::Validation("聊天图片 Base64 大小超出限制".into()));
    }
    let data = STANDARD
        .decode(encoded)
        .map_err(|_| AppError::Validation("OneBot 返回了无效的图片 Base64".into()))?;
    validate_chat_image(&data)?;
    Ok(data)
}

async fn download_qq_image(state: &AppState, url: &str) -> Result<Vec<u8>, AppError> {
    if !trusted_qq_image_url(url) {
        return Err(AppError::Validation("拒绝下载非 QQ 图片地址".into()));
    }
    let response = state
        .chat_media_client
        .get(url)
        .send()
        .await
        .map_err(|error| AppError::Upstream(format!("QQ 图片下载失败：{error}")))?;
    if !response.status().is_success() {
        return Err(AppError::Upstream(format!(
            "QQ 图片下载返回 HTTP {}",
            response.status()
        )));
    }
    if response
        .content_length()
        .is_some_and(|length| length == 0 || length > MAX_CHAT_IMAGE_BYTES as u64)
    {
        return Err(AppError::Validation("聊天图片大小超出限制".into()));
    }

    let mut data = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|error| AppError::Upstream(format!("QQ 图片下载中断：{error}")))?;
        if data.len() + chunk.len() > MAX_CHAT_IMAGE_BYTES {
            return Err(AppError::Validation("聊天图片大小超出限制".into()));
        }
        data.extend_from_slice(&chunk);
    }
    validate_chat_image(&data)?;
    Ok(data)
}

async fn store_chat_image(
    state: &AppState,
    message_id: Uuid,
    source_file: &str,
    data: Vec<u8>,
) -> Result<(), AppError> {
    let content_type = validate_chat_image(&data)?;
    let sha256 = format!("{:x}", Sha256::digest(&data));
    let inserted = sqlx::query(
        "INSERT INTO chat_message_media( \
           message_id,source_file,content_type,byte_size,sha256,data \
         ) SELECT $1,$2,$3,$4,$5,$6 WHERE EXISTS( \
           SELECT 1 FROM chat_messages WHERE id=$1 \
         ) ON CONFLICT(message_id,source_file) DO NOTHING RETURNING id",
    )
    .bind(message_id)
    .bind(source_file)
    .bind(content_type)
    .bind(data.len() as i32)
    .bind(sha256)
    .bind(data)
    .fetch_optional(state.repo.pool())
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    if let Some(row) = inserted {
        let media_id: Uuid = row.get("id");
        let _ = state.events.send(ServerEvent {
            event: "chat.media.ready",
            payload: json!({"message_id":message_id,"media_id":media_id}),
        });
    }
    Ok(())
}

fn validate_chat_image(data: &[u8]) -> Result<&'static str, AppError> {
    if data.is_empty() || data.len() > MAX_CHAT_IMAGE_BYTES {
        return Err(AppError::Validation(
            "聊天图片大小必须在 1 字节到 5MB 之间".into(),
        ));
    }
    detected_image_type(data)
        .ok_or_else(|| AppError::Validation("聊天图片不是 PNG、JPEG、GIF 或 WebP".into()))
}

fn detected_image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn cq_image_references(content: &str) -> Vec<CqImageReference> {
    let mut images = Vec::new();
    let mut seen = HashSet::new();
    let mut remainder = content;
    while images.len() < MAX_CHAT_IMAGES_PER_MESSAGE {
        let Some(start) = remainder.find("[CQ:image,") else {
            break;
        };
        let candidate = &remainder[start + 1..];
        let Some(end) = candidate.find(']') else {
            break;
        };
        let tag = &candidate[..end];
        remainder = &candidate[end + 1..];
        let attributes = cq_attributes(tag);
        let source_url = attributes
            .iter()
            .find(|(key, _)| key == "url")
            .map(|(_, value)| value.clone())
            .filter(|url| trusted_qq_image_url(url));
        let source_file = attributes
            .iter()
            .find(|(key, _)| key == "file")
            .map(|(_, value)| value.clone())
            .filter(|file| valid_source_file(file))
            .or_else(|| source_url.clone());
        let Some(source_file) = source_file else {
            continue;
        };
        if seen.insert(source_file.clone()) {
            images.push(CqImageReference {
                source_file,
                source_url,
            });
        }
    }
    images
}

fn cq_attributes(tag: &str) -> Vec<(String, String)> {
    tag.split(',')
        .skip(1)
        .filter_map(|attribute| {
            let (key, value) = attribute.split_once('=')?;
            let key = key.trim().to_ascii_lowercase();
            (!key.is_empty()).then(|| (key, decode_cq_value(value)))
        })
        .collect()
}

fn decode_cq_value(value: &str) -> String {
    value
        .replace("&#44;", ",")
        .replace("&#91;", "[")
        .replace("&#93;", "]")
        .replace("&amp;", "&")
}

fn valid_source_file(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_SOURCE_FILE_LENGTH
        && !value.chars().any(char::is_control)
        && !value.to_ascii_lowercase().starts_with("file:")
        && !value.to_ascii_lowercase().starts_with("base64:")
}

fn trusted_qq_image_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && (host == "qpic.cn"
            || host.ends_with(".qpic.cn")
            || host == "qq.com"
            || host.ends_with(".qq.com"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Config;

    async fn chat_media_test_state() -> Option<AppState> {
        let database_url = std::env::var("DATABASE_URL").ok()?;
        Some(
            AppState::new(Config {
                database_url,
                bind: "127.0.0.1:0".into(),
                public_url: "http://127.0.0.1".into(),
                session_secret: "chat-media-test-session-secret-32-bytes".into(),
                master_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into(),
                static_dir: "frontend/dist".into(),
                onebot_token: "chat-media-test-onebot-token".into(),
            })
            .await
            .expect("chat media test state"),
        )
    }

    #[test]
    fn extracts_bounded_qq_image_references_and_decodes_onebot_escapes() {
        let content =
            "前文 [CQ:image,file=ABC.png,url=https://gchat.qpic.cn/download?fileid=a&amp;rkey=b] \
                       [CQ:image,file=ABC.png,url=https://gchat.qpic.cn/duplicate] \
                       [CQ:image,file=file:///etc/passwd,url=https://example.com/x] 后文";
        assert_eq!(
            cq_image_references(content),
            vec![CqImageReference {
                source_file: "ABC.png".into(),
                source_url: Some("https://gchat.qpic.cn/download?fileid=a&rkey=b".into()),
            }]
        );
    }

    #[test]
    fn accepts_only_supported_bounded_images() {
        let png = b"\x89PNG\r\n\x1a\nchat-image";
        assert_eq!(validate_chat_image(png).unwrap(), "image/png");
        assert!(validate_chat_image(b"<svg/>").is_err());
        assert!(decode_image_base64(&STANDARD.encode(png)).is_ok());
        assert!(decode_image_base64("not base64").is_err());
    }

    #[tokio::test]
    async fn stored_chat_image_is_broadcast_and_cascades_with_its_message() {
        let Some(state) = chat_media_test_state().await else {
            return;
        };
        let suffix = Uuid::new_v4().simple().to_string();
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) \
             VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind(format!("Chat media group {suffix}"))
        .bind(format!("chat-media-{suffix}"))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'active') RETURNING id",
        )
        .bind(group_id)
        .bind(format!("Chat media campaign {suffix}"))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let message_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO chat_messages( \
               id,campaign_id,external_event_id,sender_name,content,occurred_at \
             ) VALUES($1,$2,$3,'测试用户','[CQ:image,file=test.png]',now())",
        )
        .bind(message_id)
        .bind(campaign_id)
        .bind(format!("chat-media-event-{suffix}"))
        .execute(state.repo.pool())
        .await
        .unwrap();
        let mut events = state.events.subscribe();

        store_chat_image(
            &state,
            message_id,
            "test.png",
            b"\x89PNG\r\n\x1a\nchat-image".to_vec(),
        )
        .await
        .unwrap();

        let stored: (String, i32, Vec<u8>) = sqlx::query_as(
            "SELECT content_type,byte_size,data FROM chat_message_media WHERE message_id=$1",
        )
        .bind(message_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(stored.0, "image/png");
        assert_eq!(stored.1 as usize, stored.2.len());
        let event = events.recv().await.unwrap();
        assert_eq!(event.event, "chat.media.ready");
        assert_eq!(event.payload["message_id"], message_id.to_string());

        sqlx::query("DELETE FROM chat_messages WHERE id=$1")
            .bind(message_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
        let remaining: i64 =
            sqlx::query_scalar("SELECT count(*) FROM chat_message_media WHERE message_id=$1")
                .bind(message_id)
                .fetch_one(state.repo.pool())
                .await
                .unwrap();
        assert_eq!(remaining, 0);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }
}
