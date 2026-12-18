use std::{collections::HashSet, sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use dice_application::{ChatRecordOutcome, Repository};
use dice_domain::{
    parse_command, BotCommand, ExternalIdentity, NormalizedChatEvent, TransportKind, Visibility,
};
use dice_infrastructure::qq_official::{GatewayPayload, QqOfficialClient, QqOfficialCredentials};
use dice_infrastructure::reply_templates::{
    default_hidden_roll_template, render_hidden_roll_reply_template, select_reply_template,
    select_reply_template_for_profile, HiddenRollReplyValues,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sqlx::Row;
use tokio::sync::Mutex;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use uuid::Uuid;

use crate::{
    keyword_replies, onebot,
    state::{AppState, ServerEvent},
};

pub async fn run_manager(state: AppState) {
    let running = Arc::new(Mutex::new(HashSet::new()));
    loop {
        match sqlx::query(
            "SELECT id,encrypted_credentials FROM bot_connections WHERE kind='qq_official' AND enabled",
        )
        .fetch_all(state.repo.pool())
        .await
        {
            Ok(rows) => {
                for row in rows {
                    let id: Uuid = row.get("id");
                    let Some(encrypted) = row.try_get::<String, _>("encrypted_credentials").ok() else {
                        continue;
                    };
                    let mut guard = running.lock().await;
                    if guard.contains(&id) {
                        continue;
                    }
                    let credentials = state
                        .cipher
                        .decrypt(&encrypted)
                        .ok()
                        .and_then(|value| serde_json::from_slice::<QqOfficialCredentials>(&value).ok());
                    let Some(credentials) = credentials else {
                        tracing::error!(connection_id=%id, "cannot decrypt QQ credentials");
                        continue;
                    };
                    guard.insert(id);
                    drop(guard);
                    let state_clone = state.clone();
                    let running_clone = running.clone();
                    tokio::spawn(async move {
                        run_connection(state_clone, id, credentials, encrypted).await;
                        running_clone.lock().await.remove(&id);
                    });
                }
            }
            Err(error) => tracing::warn!(%error, "cannot scan QQ connections"),
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

const CREDENTIALS_CHANGED: &str = "QQ credentials changed";

async fn run_connection(
    state: AppState,
    id: Uuid,
    credentials: QqOfficialCredentials,
    encrypted_credentials: String,
) {
    let client = match QqOfficialClient::new(
        credentials.app_id,
        credentials.client_secret,
        credentials.sandbox,
    ) {
        Ok(client) => client,
        Err(error) => {
            tracing::error!(connection_id=%id, %error, "invalid QQ connection");
            return;
        }
    };
    let mut resume: Option<(String, u64)> = None;
    let mut delay = 1;
    loop {
        let result = gateway_session(
            &state,
            id,
            &client,
            credentials.intents,
            resume.as_ref(),
            &encrypted_credentials,
        )
        .await;
        match result {
            Ok(next_resume) => {
                resume = next_resume;
                delay = 1;
            }
            Err(error) => {
                if matches!(&error, dice_application::AppError::Conflict(message) if message == CREDENTIALS_CHANGED)
                {
                    tracing::info!(connection_id=%id, "QQ credentials changed; restarting gateway worker");
                    return;
                }
                tracing::warn!(connection_id=%id, %error, "QQ gateway disconnected");
                let _ = sqlx::query("UPDATE bot_connections SET status='error' WHERE id=$1")
                    .bind(id)
                    .execute(state.repo.pool())
                    .await;
                tokio::time::sleep(Duration::from_secs(delay)).await;
                delay = (delay * 2).min(30);
            }
        }
    }
}

async fn gateway_session(
    state: &AppState,
    connection_id: Uuid,
    client: &QqOfficialClient,
    intents: u64,
    resume: Option<&(String, u64)>,
    encrypted_credentials: &str,
) -> Result<Option<(String, u64)>, dice_application::AppError> {
    let gateway_url = client.gateway_url().await?;
    let (mut socket, _) = connect_async(&gateway_url)
        .await
        .map_err(|error| dice_application::AppError::Upstream(error.to_string()))?;
    let hello_message = tokio::time::timeout(Duration::from_secs(15), socket.next())
        .await
        .map_err(|_| dice_application::AppError::Upstream("QQ gateway hello timed out".into()))?
        .ok_or_else(|| {
            dice_application::AppError::Upstream("QQ gateway closed before hello".into())
        })?
        .map_err(|error| dice_application::AppError::Upstream(error.to_string()))?;
    let Message::Text(hello_text) = hello_message else {
        return Err(dice_application::AppError::Upstream(
            "QQ gateway returned an invalid hello".into(),
        ));
    };
    let hello: GatewayPayload = serde_json::from_str(&hello_text)
        .map_err(|error| dice_application::AppError::Upstream(error.to_string()))?;
    if hello.op != 10 {
        return Err(dice_application::AppError::Upstream(
            "QQ gateway did not start with hello".into(),
        ));
    }
    let mut heartbeat_interval = Duration::from_millis(
        hello
            .d
            .get("heartbeat_interval")
            .and_then(Value::as_u64)
            .unwrap_or(40_000),
    );
    let token = client.access_token().await?;
    let payload = client.identify_payload(
        &token,
        intents,
        resume.map(|(session, seq)| (session.as_str(), *seq)),
    );
    socket
        .send(Message::Text(
            serde_json::to_string(&payload)
                .map_err(|error| dice_application::AppError::Internal(error.to_string()))?
                .into(),
        ))
        .await
        .map_err(|error| dice_application::AppError::Upstream(error.to_string()))?;
    sqlx::query(
        "UPDATE bot_connections SET status='connected',last_seen_at=now(), \
         capabilities=capabilities||jsonb_build_object( \
           'receives_all_group_messages',false, \
           'requires_bot_mention',true, \
           'full_message_session_started_at',now() \
         ) WHERE id=$1",
    )
    .bind(connection_id)
    .execute(state.repo.pool())
    .await
    .map_err(|error| {
        tracing::error!(
            connection_id = %connection_id,
            %error,
            "failed to reset QQ full-message capability for gateway session"
        );
        dice_application::AppError::Internal(error.to_string())
    })?;
    let mut sequence = resume.map(|(_, seq)| *seq);
    let mut session_id = resume.map(|(session, _)| session.clone());
    let heartbeat = tokio::time::sleep(heartbeat_interval);
    tokio::pin!(heartbeat);
    let credential_check = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(credential_check);

    loop {
        tokio::select! {
            _ = &mut heartbeat => {
                let payload = GatewayPayload { op: 1, d: sequence.map(Value::from).unwrap_or(Value::Null), s: None, t: None };
                socket.send(Message::Text(serde_json::to_string(&payload).unwrap_or_default().into())).await.map_err(|error|dice_application::AppError::Upstream(error.to_string()))?;
                heartbeat.as_mut().reset(tokio::time::Instant::now()+heartbeat_interval);
            }
            _ = &mut credential_check => {
                let current = sqlx::query_scalar::<_, String>(
                    "SELECT encrypted_credentials FROM bot_connections WHERE id=$1 AND enabled",
                )
                .bind(connection_id)
                .fetch_optional(state.repo.pool())
                .await
                .map_err(|error| dice_application::AppError::Internal(error.to_string()))?;
                if current.as_deref() != Some(encrypted_credentials) {
                    return Err(dice_application::AppError::Conflict(CREDENTIALS_CHANGED.into()));
                }
                credential_check.as_mut().reset(tokio::time::Instant::now()+Duration::from_secs(5));
            }
            item = socket.next() => {
                let Some(item) = item else { break; };
                let message = item.map_err(|error|dice_application::AppError::Upstream(error.to_string()))?;
                let Message::Text(text)=message else { if matches!(message,Message::Close(_)){break;} continue; };
                let payload:GatewayPayload=serde_json::from_str(&text).map_err(|error|dice_application::AppError::Upstream(error.to_string()))?;
                if let Some(seq)=payload.s { sequence=Some(seq); }
                match payload.op {
                    10 => {
                        if let Some(ms)=payload.d.get("heartbeat_interval").and_then(Value::as_u64) { heartbeat_interval=Duration::from_millis(ms); heartbeat.as_mut().reset(tokio::time::Instant::now()+heartbeat_interval); }
                    }
                    0 => {
                        if payload.t.as_deref()==Some("READY") { session_id=payload.d.get("session_id").and_then(Value::as_str).map(str::to_owned); }
                        if payload.t.as_deref()==Some("GROUP_MESSAGE_CREATE") { mark_all_group_messages_observed(state,connection_id).await?; }
                        if matches!(payload.t.as_deref(),Some("GROUP_AT_MESSAGE_CREATE"|"GROUP_MESSAGE_CREATE")) { handle_group_event(state,connection_id,client,&payload.d,payload.t.as_deref()==Some("GROUP_AT_MESSAGE_CREATE")).await?; }
                    }
                    7 | 9 => break,
                    _ => {}
                }
            }
        }
    }
    Ok(session_id.zip(sequence))
}

async fn record_official_group_reply(
    state: &AppState,
    connection_id: Uuid,
    bot_id: &str,
    group_id: &str,
    content: String,
    reply_to: &str,
    upstream: Value,
) {
    onebot::record_bot_group_reply(
        state,
        onebot::BotGroupReplyRecord {
            connection_id: Some(connection_id),
            transport: TransportKind::QqOfficial,
            bot_id: bot_id.to_owned(),
            group_id: group_id.to_owned(),
            content,
            reply_to: Some(reply_to.to_owned()),
            upstream,
        },
    )
    .await;
}

async fn handle_group_event(
    state: &AppState,
    connection_id: Uuid,
    client: &QqOfficialClient,
    event: &Value,
    mentions_bot: bool,
) -> Result<(), dice_application::AppError> {
    let group_id = event
        .get("group_openid")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            dice_application::AppError::Validation("QQ group event has no group_openid".into())
        })?;
    let author_id = event
        .pointer("/author/member_openid")
        .or_else(|| event.pointer("/author/id"))
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let external_event_id = event
        .get("id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            dice_application::AppError::Validation("QQ group event has no message id".into())
        })?;
    if !onebot::claim_transport_event(state, "qq_official", client.app_id(), external_event_id)
        .await
        .map_err(|error| dice_application::AppError::Internal(error.to_string()))?
    {
        tracing::debug!(
            connection_id = %connection_id,
            group_openid = %group_id,
            external_event_id = %external_event_id,
            "ignored durably replayed QQ official message"
        );
        return Ok(());
    }
    let content = event
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let command_content = official_command_content(&content, mentions_bot);
    remember_official_group(state, connection_id, event, group_id).await?;
    let occurred_at = event
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|value| value.parse::<DateTime<Utc>>().ok())
        .unwrap_or_else(Utc::now);
    let normalized = NormalizedChatEvent {
        id: Uuid::now_v7(),
        external_event_id: external_event_id.into(),
        identity: ExternalIdentity {
            transport: TransportKind::QqOfficial,
            bot_id: client.app_id().into(),
            scope_id: group_id.into(),
            external_id: author_id.into(),
        },
        group_id: Some(group_id.into()),
        occurred_at,
        content: content.clone(),
        mentions_bot,
        is_command: matches!(
            command_content.trim_start().chars().next(),
            Some('.' | '。' | '．' | '｡')
        ),
        raw: event.clone(),
    };
    match state.repo.record_chat_event(&normalized).await {
        Ok(ChatRecordOutcome::Stored(stored)) => {
            let _ = state.events.send(ServerEvent {
                event: "chat.message",
                payload: serde_json::to_value(stored).unwrap_or(Value::Null),
            });
        }
        Ok(ChatRecordOutcome::Skipped(reason)) => {
            if normalized.is_command {
                tracing::info!(
                    connection_id = %connection_id,
                    group_openid = %group_id,
                    external_event_id = %external_event_id,
                    reason = reason.as_str(),
                    "QQ command was handled without a chat record"
                );
            } else {
                tracing::debug!(
                    connection_id = %connection_id,
                    group_openid = %group_id,
                    external_event_id = %external_event_id,
                    reason = reason.as_str(),
                    "QQ group message was not recorded"
                );
            }
        }
        Err(error) => {
            tracing::warn!(connection_id=%connection_id, group_openid=%group_id, external_event_id=%external_event_id, %error, "failed to persist QQ group message");
        }
    }
    if !normalized.is_command {
        if !is_active_responder(state, connection_id, group_id).await {
            return Ok(());
        }
        let reply = keyword_replies::find_exact_keyword_reply(
            state.repo.pool(),
            "qq_official",
            group_id,
            official_keyword_content(&content, mentions_bot),
        )
        .await
        .map_err(|error| dice_application::AppError::Internal(error.to_string()))?;
        let Some(reply) = reply else {
            return Ok(());
        };
        let reply_content = reply.content;
        let upstream = if let Some(asset_id) = reply.image_asset_id {
            match onebot::load_media_asset(state, asset_id).await {
                Ok((content_type, data)) => {
                    client
                        .send_group_rich_message(
                            group_id,
                            &reply_content,
                            (&content_type, &data),
                            Some(external_event_id),
                        )
                        .await?
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        %asset_id,
                        "failed to load QQ official keyword reply image"
                    );
                    client
                        .send_group_message(group_id, &reply_content, Some(external_event_id))
                        .await?
                }
            }
        } else {
            client
                .send_group_message(group_id, &reply_content, Some(external_event_id))
                .await?
        };
        record_official_group_reply(
            state,
            connection_id,
            client.app_id(),
            group_id,
            reply_content,
            external_event_id,
            upstream,
        )
        .await;
        return Ok(());
    }
    if !is_active_responder(state, connection_id, group_id).await {
        return Ok(());
    }
    let Some(command) = parse_command(command_content, '.') else {
        return Ok(());
    };
    if !onebot::group_bot_enabled(state, "qq_official", group_id).await
        && !onebot::command_allowed_while_group_disabled(&command)
    {
        return Ok(());
    }
    let hidden_roll_notice = official_hidden_roll_notice_for_state(
        state,
        &command,
        group_id,
        official_actor_name(event),
    )
    .await;
    match onebot::execute_for_event(state, &normalized, command).await {
        Ok(reply) if reply.visibility == Visibility::Public => {
            let reply_content = reply.content;
            let upstream = if let Some(asset_id) = reply.image_asset_id {
                match onebot::load_media_asset(state, asset_id).await {
                    Ok((content_type, data)) => {
                        client
                            .send_group_rich_message(
                                group_id,
                                &reply_content,
                                (&content_type, &data),
                                Some(external_event_id),
                            )
                            .await?
                    }
                    Err(error) => {
                        tracing::warn!(%error, %asset_id, "failed to load QQ official reply image");
                        client
                            .send_group_message(group_id, &reply_content, Some(external_event_id))
                            .await?
                    }
                }
            } else {
                client
                    .send_group_message(group_id, &reply_content, Some(external_event_id))
                    .await?
            };
            record_official_group_reply(
                state,
                connection_id,
                client.app_id(),
                group_id,
                reply_content,
                external_event_id,
                upstream,
            )
            .await;
        }
        Ok(reply) => {
            let _ = state.events.send(ServerEvent {
                event: "roll.hidden",
                payload: json!({
                    "group_id":group_id,
                    "reply":reply.content,
                    "actor":author_id,
                    "actor_id_kind":"member_openid",
                    "transport":"qq_official",
                }),
            });
            if let Some(notice) = hidden_roll_notice {
                let notice_content = notice.content;
                let upstream = if let Some(asset_id) = notice.image_asset_id {
                    match onebot::load_media_asset(state, asset_id).await {
                        Ok((content_type, data)) => {
                            client
                                .send_group_rich_message(
                                    group_id,
                                    &notice_content,
                                    (&content_type, &data),
                                    Some(external_event_id),
                                )
                                .await?
                        }
                        Err(error) => {
                            tracing::warn!(%error, %asset_id, "failed to load QQ official hidden-roll notice image");
                            client
                                .send_group_message(
                                    group_id,
                                    &notice_content,
                                    Some(external_event_id),
                                )
                                .await?
                        }
                    }
                } else {
                    client
                        .send_group_message(group_id, &notice_content, Some(external_event_id))
                        .await?
                };
                record_official_group_reply(
                    state,
                    connection_id,
                    client.app_id(),
                    group_id,
                    notice_content,
                    external_event_id,
                    upstream,
                )
                .await;
            }
        }
        Err(error) => {
            let content = format!("指令无法执行：{error}");
            let upstream = client
                .send_group_message(group_id, &content, Some(external_event_id))
                .await?;
            record_official_group_reply(
                state,
                connection_id,
                client.app_id(),
                group_id,
                content,
                external_event_id,
                upstream,
            )
            .await;
        }
    }
    Ok(())
}

fn official_hidden_roll_notice(command: &BotCommand) -> Option<&'static str> {
    matches!(command, BotCommand::Roll { hidden: true, .. }).then_some(
        "暗骰已触发。QQ 官方机器人暂不支持群临时会话，结果不会在群内公开；KP 可在网页工作台查看。需要机器人私发结果时，请改用 OneBot/NapCat 通道并先添加机器人好友。",
    )
}

struct OfficialHiddenRollNotice {
    content: String,
    image_asset_id: Option<Uuid>,
}

fn official_actor_name(event: &Value) -> String {
    event
        .pointer("/author/username")
        .or_else(|| event.pointer("/author/name"))
        .or_else(|| event.pointer("/author/nickname"))
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            value
                .chars()
                .filter(|character| !character.is_control())
                .take(64)
                .collect()
        })
        .filter(|value: &String| !value.trim().is_empty())
        .unwrap_or_else(|| "调查员".into())
}

async fn official_hidden_roll_notice_for_state(
    state: &AppState,
    command: &BotCommand,
    group_id: &str,
    actor_name: String,
) -> Option<OfficialHiddenRollNotice> {
    if !matches!(command, BotCommand::Roll { hidden: true, .. }) {
        return None;
    }
    let values = HiddenRollReplyValues {
        name: &actor_name,
        group_id: "",
        result: "",
    };
    let profile_id = onebot::effective_reply_profile_id(state, "qq_official", group_id).await;
    let selected = match match profile_id {
        Some(profile_id) => {
            select_reply_template_for_profile(
                state.repo.pool(),
                profile_id,
                "hidden_roll",
                "official_notice",
            )
            .await
        }
        None => select_reply_template(state.repo.pool(), "hidden_roll", "official_notice").await,
    } {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(%error, "failed to select QQ official hidden-roll notice template");
            None
        }
    };
    if let Some(template) = selected {
        if let Ok(content) =
            render_hidden_roll_reply_template(&template.template_text, "official_notice", &values)
        {
            return Some(OfficialHiddenRollNotice {
                content,
                image_asset_id: template.image_asset_id,
            });
        }
    }
    let fallback = default_hidden_roll_template("official_notice")
        .and_then(|template| {
            render_hidden_roll_reply_template(template, "official_notice", &values).ok()
        })
        .unwrap_or_else(|| {
            official_hidden_roll_notice(command)
                .unwrap_or_default()
                .to_owned()
        });
    Some(OfficialHiddenRollNotice {
        content: fallback,
        image_asset_id: None,
    })
}

fn official_command_content(content: &str, mentions_bot: bool) -> &str {
    let content = content.trim();
    if !mentions_bot {
        return content;
    }
    content
        .char_indices()
        .find(|(_, character)| matches!(character, '.' | '。' | '．' | '｡'))
        .map(|(index, _)| &content[index..])
        .unwrap_or(content)
}

fn official_keyword_content(content: &str, mentions_bot: bool) -> &str {
    let mut remainder = content.trim();
    if !mentions_bot {
        return remainder;
    }
    while let Some(after_open) = remainder.strip_prefix("<@") {
        let Some(end) = after_open.find('>') else {
            break;
        };
        if end == 0 {
            break;
        }
        remainder = after_open[end + 1..].trim_start();
    }
    remainder.trim()
}

async fn remember_official_group(
    state: &AppState,
    connection_id: Uuid,
    event: &Value,
    group_id: &str,
) -> Result<(), dice_application::AppError> {
    let observed_name = event
        .get("group_name")
        .and_then(Value::as_str)
        .or_else(|| event.pointer("/group/name").and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let suffix = group_id
        .chars()
        .rev()
        .take(8)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    let name = observed_name
        .map(|value| value.chars().take(120).collect::<String>())
        .unwrap_or_else(|| format!("QQ 官方群 {suffix}"));
    let metadata = json!({
        "name_available":observed_name.is_some(),
        "discovery":"group_event",
    });
    sqlx::query(
        "INSERT INTO group_candidates(connection_id,transport_kind,external_id,name,source,metadata) \
         VALUES($1,'qq_official',$2,$3,'qq_event',$4) \
         ON CONFLICT(connection_id,external_id) DO UPDATE SET \
         name=CASE WHEN (EXCLUDED.metadata->>'name_available')::boolean THEN EXCLUDED.name ELSE group_candidates.name END, \
         source=EXCLUDED.source,metadata=group_candidates.metadata||EXCLUDED.metadata,last_seen_at=now()",
    )
    .bind(connection_id)
    .bind(group_id)
    .bind(name)
    .bind(metadata)
    .execute(state.repo.pool())
    .await
    .map_err(|error| dice_application::AppError::Internal(error.to_string()))?;
    Ok(())
}

async fn mark_all_group_messages_observed(
    state: &AppState,
    connection_id: Uuid,
) -> Result<(), dice_application::AppError> {
    sqlx::query(
        "UPDATE bot_connections SET last_seen_at=now(), \
         capabilities=capabilities||jsonb_build_object( \
           'receives_all_group_messages',true, \
           'requires_bot_mention',false, \
           'full_message_observed_at',now() \
         ) WHERE id=$1",
    )
    .bind(connection_id)
    .execute(state.repo.pool())
    .await
    .map_err(|error| dice_application::AppError::Internal(error.to_string()))?;
    Ok(())
}

async fn is_active_responder(state: &AppState, id: Uuid, group_external_id: &str) -> bool {
    let preferred = match sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT preferred_bot_id FROM groups WHERE external_id=$1 AND transport_kind='qq_official'",
    )
    .bind(group_external_id)
    .fetch_optional(state.repo.pool())
    .await
    {
        Ok(value) => value.flatten(),
        Err(error) => {
            tracing::warn!(%error, %group_external_id, "failed to load preferred QQ responder");
            return false;
        }
    };
    let active: Option<Uuid> = match sqlx::query_scalar(
        "SELECT bc.id FROM bot_connections bc \
         WHERE bc.kind='qq_official' AND bc.enabled AND bc.status='connected' \
           AND (EXISTS( \
             SELECT 1 FROM group_candidates candidate \
             WHERE candidate.connection_id=bc.id \
               AND candidate.transport_kind='qq_official' \
               AND candidate.external_id=$2 \
               AND COALESCE((candidate.metadata->>'present')::boolean,true) \
           ) OR NOT EXISTS( \
             SELECT 1 FROM group_candidates known \
             WHERE known.transport_kind='qq_official' AND known.external_id=$2 \
           )) \
         ORDER BY (bc.id IS NOT DISTINCT FROM $1) DESC,bc.created_at,bc.id LIMIT 1",
    )
    .bind(preferred)
    .bind(group_external_id)
    .fetch_optional(state.repo.pool())
    .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(%error, %group_external_id, "failed to select active QQ responder");
            return false;
        }
    };
    active == Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Config;
    use dice_application::{User, UserRole};

    #[test]
    fn official_at_messages_extract_chinese_command_prefix() {
        for content in ["。ra侦查80", "   。ra侦查80", "<@!bot-openid> 。ra侦查80"] {
            assert_eq!(
                parse_command(official_command_content(content, true), '.'),
                Some(BotCommand::Check {
                    skill: "侦查".into(),
                    target: Some(80),
                    bonus: 0,
                }),
                "content={content}"
            );
        }
    }

    #[test]
    fn official_non_at_messages_do_not_strip_ordinary_text() {
        let content = "请执行。ra侦查80";
        assert_eq!(official_command_content(content, false), content);
        assert!(parse_command(official_command_content(content, false), '.').is_none());
    }

    #[test]
    fn official_keyword_messages_only_strip_addressing_mentions_and_outer_space() {
        assert_eq!(
            official_keyword_content("  <@!bot-openid> 雾灯小姐  ", true),
            "雾灯小姐"
        );
        assert_eq!(
            official_keyword_content("<@!bot-openid> 雾灯小姐23134", true),
            "雾灯小姐23134"
        );
        assert_eq!(official_keyword_content("  雾灯小姐  ", false), "雾灯小姐");
    }

    #[test]
    fn official_hidden_roll_only_emits_a_safe_capability_notice() {
        let hidden = parse_command(".rh 1d100 侦查", '.').unwrap();
        let notice = official_hidden_roll_notice(&hidden).unwrap();
        assert!(notice.contains("不支持群临时会话"));
        assert!(notice.contains("结果不会在群内公开"));
        assert!(!notice.contains("1d100"));
        assert!(!notice.contains("侦查"));

        assert!(official_hidden_roll_notice(&parse_command(".r 1d100", '.').unwrap()).is_none());
        assert!(official_hidden_roll_notice(&parse_command(".drawh 线索", '.').unwrap()).is_none());
    }

    #[tokio::test]
    async fn official_bot_reply_is_recorded_with_its_connection_name() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let state = AppState::new(Config {
            database_url,
            bind: "127.0.0.1:0".into(),
            public_url: "http://127.0.0.1".into(),
            session_secret: "qq-reply-test-session-secret-32-bytes".into(),
            master_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into(),
            static_dir: "frontend/dist".into(),
            onebot_token: "qq-reply-test-onebot-token".into(),
        })
        .await
        .expect("QQ reply test state");
        let suffix = Uuid::new_v4().simple().to_string();
        let connection_name = format!("QQ 官方测试机器人-{suffix}");
        let connection_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,status) VALUES($1,'qq_official','connected') RETURNING id",
        )
        .bind(&connection_name)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let external_group = format!("official-reply-group-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,recording_enabled,preferred_bot_id) VALUES($1,$2,'qq_official',false,$3) RETURNING id",
        )
        .bind(format!("Official reply group {suffix}"))
        .bind(&external_group)
        .bind(connection_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'active') RETURNING id",
        )
        .bind(group_id)
        .bind(format!("Official reply campaign {suffix}"))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();

        record_official_group_reply(
            &state,
            connection_id,
            "official-app-id",
            &external_group,
            "QQ 官方机器人回复".into(),
            "official-incoming-1",
            json!({"id":"official-outgoing-1"}),
        )
        .await;

        let stored = sqlx::query(
            "SELECT sender_name,content,is_command FROM chat_messages WHERE campaign_id=$1",
        )
        .bind(campaign_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(stored.get::<String, _>("sender_name"), connection_name);
        assert_eq!(stored.get::<String, _>("content"), "QQ 官方机器人回复");
        assert!(!stored.get::<bool, _>("is_command"));

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM bot_connections WHERE id=$1")
            .bind(connection_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn disconnected_preferred_bot_falls_back_to_connected_bot() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let state = AppState::new(Config {
            database_url,
            bind: "127.0.0.1:0".into(),
            public_url: "http://127.0.0.1".into(),
            session_secret: "qq-responder-test-session-secret-32-bytes".into(),
            master_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into(),
            static_dir: "frontend/dist".into(),
            onebot_token: "qq-responder-test-token".into(),
        })
        .await
        .expect("QQ responder test state");
        let suffix = Uuid::new_v4().simple().to_string();
        let unrelated_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,status,capabilities) \
             VALUES($1,'qq_official','connected',$2) RETURNING id",
        )
        .bind(format!("online-other-group-{suffix}"))
        .bind(json!({"receives_all_group_messages":true}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let preferred_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,status,capabilities) \
             VALUES($1,'qq_official','disconnected',$2) RETURNING id",
        )
        .bind(format!("offline-preferred-{suffix}"))
        .bind(json!({"receives_all_group_messages":true}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let fallback_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,status,capabilities) \
             VALUES($1,'qq_official','connected',$2) RETURNING id",
        )
        .bind(format!("online-fallback-{suffix}"))
        .bind(json!({"receives_all_group_messages":false}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let external_id = format!("qq-responder-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,preferred_bot_id) \
             VALUES($1,$2,'qq_official',$3) RETURNING id",
        )
        .bind(format!("QQ responder test {suffix}"))
        .bind(&external_id)
        .bind(preferred_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        for connection_id in [preferred_id, fallback_id] {
            sqlx::query(
                "INSERT INTO group_candidates( \
                   connection_id,transport_kind,external_id,name,source \
                 ) VALUES($1,'qq_official',$2,$3,'qq_event')",
            )
            .bind(connection_id)
            .bind(&external_id)
            .bind(format!("QQ responder test {suffix}"))
            .execute(state.repo.pool())
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO group_candidates( \
               connection_id,transport_kind,external_id,name,source \
             ) VALUES($1,'qq_official',$2,$3,'qq_event')",
        )
        .bind(unrelated_id)
        .bind(format!("other-qq-group-{suffix}"))
        .bind(format!("Other QQ group {suffix}"))
        .execute(state.repo.pool())
        .await
        .unwrap();

        assert!(is_active_responder(&state, fallback_id, &external_id).await);
        assert!(!is_active_responder(&state, unrelated_id, &external_id).await);
        assert!(!is_active_responder(&state, preferred_id, &external_id).await);
        let admin = User {
            id: Uuid::new_v4(),
            username: format!("qq-responder-admin-{suffix}"),
            display_name: "QQ responder test admin".into(),
            role: UserRole::Admin,
            created_at: Utc::now(),
        };
        let group = state
            .repo
            .list_groups(&admin)
            .await
            .unwrap()
            .into_iter()
            .find(|group| group.id == group_id)
            .unwrap();
        assert!(group.requires_bot_mention);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM bot_connections WHERE id IN ($1,$2,$3)")
            .bind(preferred_id)
            .bind(fallback_id)
            .bind(unrelated_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }
}
