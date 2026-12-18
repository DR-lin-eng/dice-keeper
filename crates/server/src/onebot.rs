use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{TimeZone, Utc};
use dice_application::{AppError, ChatRecordOutcome, Repository};
use dice_domain::{
    parse_command, roll_secure, BotCommand, DiceLimits, ExternalIdentity, NormalizedChatEvent,
    TransportKind, Visibility,
};
use dice_infrastructure::onebot::{
    send_group_forward_message as onebot_group_forward_message,
    send_group_message as onebot_group_message,
    send_group_rich_message as onebot_group_rich_message,
    send_group_temporary_message as onebot_group_temporary_message,
    send_group_temporary_rich_message as onebot_group_temporary_rich_message,
    send_private_message as onebot_private_message,
    send_private_rich_message as onebot_private_rich_message, text_message, OneBotAction,
    OneBotEvent, OneBotResponse,
};
use dice_infrastructure::reply_templates::{
    default_hidden_roll_template, render_hidden_roll_reply_template, select_reply_template,
    select_reply_template_for_profile, HiddenRollReplyValues,
};
use dice_infrastructure::RecordedRoll;
use serde_json::{json, Value};
use sqlx::{PgPool, Row};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, Mutex};
use uuid::Uuid;

use crate::bot_admin::{self, BotAdminAuthentication};
use crate::keyword_replies;
use crate::managed_qq::valid_managed_slot;
use crate::state::{AppState, ServerEvent};

struct LiveConnection {
    token: Uuid,
    sender: mpsc::Sender<OneBotAction>,
}

pub(crate) struct BotGroupReplyRecord {
    pub(crate) connection_id: Option<Uuid>,
    pub(crate) transport: TransportKind,
    pub(crate) bot_id: String,
    pub(crate) group_id: String,
    pub(crate) content: String,
    pub(crate) reply_to: Option<String>,
    pub(crate) upstream: Value,
}

type PendingResponses = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, AppError>>>>>;

const MESSAGE_DEDUP_CAPACITY: usize = 10_000;
const MESSAGE_DEDUP_TTL: Duration = Duration::from_secs(10 * 60);
// NapCat only needs the HTTP upgrade to complete promptly. Keep the database
// binding bounded after the socket is established so a transient row lock
// cannot hold a client in the handshake phase forever.
const ONEBOT_BIND_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq, Eq)]
enum ManagedBindingRequest {
    None,
    Legacy,
    Slot(String),
}

#[derive(Default)]
struct RecentMessageIds {
    seen: HashSet<(u64, i64)>,
    order: VecDeque<(Instant, (u64, i64))>,
}

impl RecentMessageIds {
    fn remember(&mut self, key: (u64, i64), now: Instant) -> bool {
        while self
            .order
            .front()
            .is_some_and(|(seen_at, _)| now.duration_since(*seen_at) >= MESSAGE_DEDUP_TTL)
        {
            if let Some((_, expired)) = self.order.pop_front() {
                self.seen.remove(&expired);
            }
        }
        if self.seen.contains(&key) {
            return false;
        }
        while self.order.len() >= MESSAGE_DEDUP_CAPACITY {
            if let Some((_, oldest)) = self.order.pop_front() {
                self.seen.remove(&oldest);
            }
        }
        self.seen.insert(key);
        self.order.push_back((now, key));
        true
    }
}

pub(crate) struct OneBotHub {
    connections: Mutex<HashMap<u64, LiveConnection>>,
    pending: PendingResponses,
    recent_messages: Mutex<RecentMessageIds>,
    pending_cleanup_delay: Duration,
    request_timeout: Duration,
}

impl Default for OneBotHub {
    fn default() -> Self {
        Self {
            connections: Mutex::default(),
            pending: Arc::default(),
            recent_messages: Mutex::default(),
            pending_cleanup_delay: Duration::from_secs(11),
            request_timeout: Duration::from_secs(10),
        }
    }
}

impl OneBotHub {
    pub(crate) async fn register(
        &self,
        self_id: u64,
        token: Uuid,
        sender: mpsc::Sender<OneBotAction>,
    ) {
        self.connections
            .lock()
            .await
            .insert(self_id, LiveConnection { token, sender });
    }

    async fn unregister(&self, pool: &PgPool, self_id: u64, token: Uuid) -> bool {
        let mut connections = self.connections.lock().await;
        if connections
            .get(&self_id)
            .is_none_or(|connection| connection.token != token)
        {
            return false;
        }
        if let Err(error) = sqlx::query(
            "UPDATE bot_connections SET status='disconnected',last_seen_at=now() \
             WHERE kind='one_bot11' AND config->>'self_id'=$1",
        )
        .bind(self_id.to_string())
        .execute(pool)
        .await
        {
            tracing::warn!(%error, self_id, "failed to mark OneBot connection disconnected");
        }
        connections.remove(&self_id);
        true
    }

    pub(crate) async fn request_group_list(&self, self_id: u64) -> Result<Value, AppError> {
        self.request_action(self_id, "get_group_list", json!({}), "group-sync")
            .await
    }

    pub(crate) async fn request_image(
        &self,
        self_id: u64,
        source_file: &str,
    ) -> Result<Value, AppError> {
        self.request_action(
            self_id,
            "get_image",
            json!({"file":source_file}),
            "chat-image",
        )
        .await
    }

    async fn remember_message(&self, self_id: u64, message_id: i64) -> bool {
        self.recent_messages
            .lock()
            .await
            .remember((self_id, message_id), Instant::now())
    }

    pub(crate) async fn send_group_message(
        &self,
        self_id: u64,
        group_id: u64,
        content: &str,
    ) -> Result<Value, AppError> {
        self.request_action(
            self_id,
            "send_group_msg",
            json!({"group_id":group_id,"message":text_message(content)}),
            "web-send",
        )
        .await
    }

    pub(crate) async fn send_action(
        &self,
        self_id: u64,
        action: OneBotAction,
        echo_prefix: &str,
    ) -> Result<Value, AppError> {
        self.request_action(self_id, &action.action, action.params, echo_prefix)
            .await
    }

    async fn send_group_rich_message(
        &self,
        self_id: u64,
        group_id: u64,
        content: &str,
        image: (&str, &[u8]),
    ) -> Result<Value, AppError> {
        let OneBotAction { action, params, .. } =
            onebot_group_rich_message(group_id, content, Some(image), String::new());
        self.request_action(self_id, &action, params, "hidden-roll-group-notice")
            .await
    }

    pub(crate) async fn send_group_temporary_message(
        &self,
        self_id: u64,
        group_id: u64,
        user_id: u64,
        content: &str,
    ) -> Result<Value, AppError> {
        let OneBotAction { action, params, .. } =
            onebot_group_temporary_message(group_id, user_id, content, String::new());
        self.request_action(self_id, &action, params, "hidden-roll-private-delivery")
            .await
    }

    async fn send_group_temporary_rich_message(
        &self,
        self_id: u64,
        group_id: u64,
        user_id: u64,
        content: &str,
        image: (&str, &[u8]),
    ) -> Result<Value, AppError> {
        let OneBotAction { action, params, .. } = onebot_group_temporary_rich_message(
            group_id,
            user_id,
            content,
            Some(image),
            String::new(),
        );
        self.request_action(self_id, &action, params, "hidden-roll-private-delivery")
            .await
    }

    async fn request_action(
        &self,
        self_id: u64,
        action_name: &str,
        params: Value,
        echo_prefix: &str,
    ) -> Result<Value, AppError> {
        let sender = self
            .connections
            .lock()
            .await
            .get(&self_id)
            .map(|connection| connection.sender.clone())
            .ok_or_else(|| AppError::Upstream("OneBot 反向 WebSocket 尚未在线".into()))?;
        let echo = format!("{echo_prefix}:{}", Uuid::new_v4());
        let (response_tx, response_rx) = oneshot::channel();
        self.pending.lock().await.insert(echo.clone(), response_tx);
        let cleanup_pending = self.pending.clone();
        let cleanup_echo = echo.clone();
        let cleanup_delay = self.pending_cleanup_delay;
        let cleanup = tokio::spawn(async move {
            tokio::time::sleep(cleanup_delay).await;
            cleanup_pending.lock().await.remove(&cleanup_echo);
        });
        let action = OneBotAction {
            action: action_name.into(),
            params,
            echo: echo.clone(),
        };
        if sender.send(action).await.is_err() {
            cleanup.abort();
            self.pending.lock().await.remove(&echo);
            return Err(AppError::Upstream("OneBot 反向 WebSocket 已断开".into()));
        }
        let result = match tokio::time::timeout(self.request_timeout, response_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(AppError::Upstream("OneBot 响应通道已关闭".into())),
            Err(_) => Err(AppError::Upstream(format!("OneBot {action_name} 响应超时"))),
        };
        cleanup.abort();
        self.pending.lock().await.remove(&echo);
        result
    }

    pub(crate) async fn complete(&self, response: OneBotResponse) -> bool {
        let Some(echo) = response.echo.as_deref().map(str::to_owned) else {
            return false;
        };
        let Some(sender) = self.pending.lock().await.remove(&echo) else {
            return false;
        };
        let result = if response.status == "ok" && response.retcode == 0 {
            Ok(response.data)
        } else {
            Err(AppError::Upstream(onebot_response_error(&response)))
        };
        let _ = sender.send(result);
        true
    }
}

fn onebot_response_error(response: &OneBotResponse) -> String {
    let mut details = Vec::new();
    if let Some(message) = response.error_message().map(bounded_error_detail) {
        details.push(format!("message={message}"));
    }
    if let Some(wording) = response.error_wording().map(bounded_error_detail) {
        if !details
            .iter()
            .any(|detail| detail == &format!("message={wording}"))
        {
            details.push(format!("wording={wording}"));
        }
    }
    let suffix = if details.is_empty() {
        String::new()
    } else {
        format!(" {}", details.join(" "))
    };
    format!(
        "OneBot 操作失败：status={} retcode={}{}",
        response.status, response.retcode, suffix
    )
}

fn bounded_error_detail(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(500)
        .collect()
}

pub async fn upgrade(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let managed_request = match managed_binding_request(&query) {
        Ok(request) => request,
        Err(message) => return (StatusCode::BAD_REQUEST, message).into_response(),
    };
    let supplied = query.get("access_token").map(String::as_str).or_else(|| {
        headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
    });
    if let Err((status, message)) = validate_onebot_token(&state.config.onebot_token, supplied) {
        return (status, message).into_response();
    }
    let header_self_id = match onebot_header_self_id(&headers) {
        Ok(value) => value,
        Err(message) => return (StatusCode::BAD_REQUEST, message).into_response(),
    };
    ws.on_upgrade(move |socket| handle_socket(state, socket, header_self_id, managed_request))
        .into_response()
}

fn managed_binding_request(
    query: &HashMap<String, String>,
) -> Result<ManagedBindingRequest, &'static str> {
    match query.get("managed").map(String::as_str) {
        None => {
            if query.contains_key("slot") {
                Err("OneBot managed slot requires managed=1")
            } else {
                Ok(ManagedBindingRequest::None)
            }
        }
        Some("1") => match query.get("slot") {
            Some(slot) if valid_managed_slot(slot) => Ok(ManagedBindingRequest::Slot(slot.clone())),
            Some(_) => Err("OneBot managed slot is invalid"),
            None => Ok(ManagedBindingRequest::Legacy),
        },
        Some(_) => Err("OneBot managed must be 1"),
    }
}

fn validate_onebot_token(
    configured: &str,
    supplied: Option<&str>,
) -> Result<(), (StatusCode, &'static str)> {
    if configured.trim().is_empty() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "OneBot integration is disabled",
        ));
    }
    if supplied != Some(configured) {
        return Err((StatusCode::UNAUTHORIZED, "OneBot access token required"));
    }
    Ok(())
}

fn onebot_header_self_id(headers: &HeaderMap) -> Result<Option<u64>, &'static str> {
    let Some(value) = headers.get("x-self-id") else {
        return Ok(None);
    };
    let value = value
        .to_str()
        .map_err(|_| "X-Self-ID must be an ASCII QQ number")?;
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("X-Self-ID must be an ASCII QQ number");
    }
    value
        .parse::<u64>()
        .map(Some)
        .map_err(|_| "X-Self-ID is outside the supported range")
}

pub(crate) async fn claim_pending_managed_connection(
    state: &AppState,
    self_id: u64,
) -> Result<Option<Uuid>, AppError> {
    let mut transaction = state
        .repo
        .pool()
        .begin()
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let self_id = self_id.to_string();
    let connections = lock_enabled_onebot_connections(&mut transaction).await?;
    let existing: Vec<&LockedOneBotConnection> = connections
        .iter()
        .filter(|connection| connection.self_id.as_deref() == Some(self_id.as_str()))
        .collect();
    if existing.len() > 1 {
        transaction
            .rollback()
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        return Err(AppError::Conflict(
            "该 QQ 账号已关联到多个启用的机器人连接，请先修复连接配置".into(),
        ));
    }
    if let Some(existing) = existing.first() {
        if !existing.managed {
            transaction
                .rollback()
                .await
                .map_err(|error| AppError::Internal(error.to_string()))?;
            return Err(AppError::Conflict(
                "该 QQ 账号已由另一个启用的机器人连接使用".into(),
            ));
        }
        let connection_id = existing.id;
        transaction
            .commit()
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        return Ok(Some(connection_id));
    }

    let pending: Vec<&LockedOneBotConnection> = connections
        .iter()
        .filter(|connection| connection.managed && connection.self_id.is_none())
        .collect();
    let connection_id = match pending.as_slice() {
        [] => {
            transaction
                .commit()
                .await
                .map_err(|error| AppError::Internal(error.to_string()))?;
            return Ok(None);
        }
        [connection] => connection.id,
        _ => {
            transaction
                .rollback()
                .await
                .map_err(|error| AppError::Internal(error.to_string()))?;
            return Err(AppError::Conflict(
                "存在多个等待登录的个人 QQ 连接，无法确定账号归属".into(),
            ));
        }
    };
    assign_managed_self_id(&mut transaction, connection_id, None, &self_id).await?;
    transaction
        .commit()
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    tracing::info!(%connection_id, self_id, "bound managed OneBot connection to QQ account");
    Ok(Some(connection_id))
}

async fn claim_managed_connection_slot(
    state: &AppState,
    slot: &str,
    self_id: u64,
) -> Result<Option<Uuid>, AppError> {
    if !valid_managed_slot(slot) {
        return Err(AppError::Validation("托管 QQ 槽位无效".into()));
    }
    let mut transaction = state
        .repo
        .pool()
        .begin()
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let connections = lock_enabled_onebot_connections(&mut transaction).await?;
    let targets: Vec<&LockedOneBotConnection> = connections
        .iter()
        .filter(|connection| connection.managed && connection.managed_slot.as_deref() == Some(slot))
        .collect();
    let target = match targets.as_slice() {
        [] => {
            transaction
                .commit()
                .await
                .map_err(|error| AppError::Internal(error.to_string()))?;
            return Ok(None);
        }
        [target] => *target,
        _ => {
            transaction
                .rollback()
                .await
                .map_err(|error| AppError::Internal(error.to_string()))?;
            return Err(AppError::Conflict(
                "同一托管 QQ 槽位关联了多个启用的机器人连接".into(),
            ));
        }
    };
    let self_id = self_id.to_string();
    if connections.iter().any(|connection| {
        connection.id != target.id && connection.self_id.as_deref() == Some(self_id.as_str())
    }) {
        transaction
            .rollback()
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        return Err(AppError::Conflict(
            "该 QQ 账号已由另一个启用的机器人连接使用".into(),
        ));
    }
    let account_changed = target.self_id.as_deref() != Some(self_id.as_str());
    let connection_id = target.id;
    let previous_self_id = target.self_id.clone();
    assign_managed_self_id(
        &mut transaction,
        connection_id,
        previous_self_id.as_deref(),
        &self_id,
    )
    .await?;
    transaction
        .commit()
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    tracing::info!(
        %connection_id,
        slot,
        self_id,
        account_changed,
        "bound managed OneBot slot to QQ account"
    );
    Ok(Some(connection_id))
}

struct LockedOneBotConnection {
    id: Uuid,
    managed: bool,
    managed_slot: Option<String>,
    self_id: Option<String>,
}

async fn lock_enabled_onebot_connections(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<Vec<LockedOneBotConnection>, AppError> {
    let rows = sqlx::query(
        "SELECT id,config @> '{\"managed\":true}'::jsonb AS managed, \
                NULLIF(BTRIM(config->>'managed_slot'),'') AS managed_slot, \
                NULLIF(BTRIM(config->>'self_id'),'') AS self_id \
         FROM bot_connections WHERE kind='one_bot11' AND enabled \
         ORDER BY created_at,id FOR UPDATE",
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(rows
        .into_iter()
        .map(|row| LockedOneBotConnection {
            id: row.get("id"),
            managed: row.get("managed"),
            managed_slot: row.get("managed_slot"),
            self_id: row.get("self_id"),
        })
        .collect())
}

async fn assign_managed_self_id(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    connection_id: Uuid,
    previous_self_id: Option<&str>,
    self_id: &str,
) -> Result<(), AppError> {
    if previous_self_id == Some(self_id) {
        return Ok(());
    }
    sqlx::query(
        "UPDATE bot_connections \
         SET config=jsonb_set(config,'{self_id}',to_jsonb($2::text),true) \
         WHERE id=$1",
    )
    .bind(connection_id)
    .bind(self_id)
    .execute(&mut **transaction)
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    sqlx::query("DELETE FROM group_candidates WHERE connection_id=$1")
        .bind(connection_id)
        .execute(&mut **transaction)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(())
}

async fn authorize_onebot_connection(
    state: &AppState,
    self_id: u64,
    managed_request: &ManagedBindingRequest,
) -> Result<Uuid, AppError> {
    match managed_request {
        ManagedBindingRequest::Legacy => {
            return claim_pending_managed_connection(state, self_id)
                .await?
                .ok_or(AppError::NotFound);
        }
        ManagedBindingRequest::Slot(slot) => {
            return claim_managed_connection_slot(state, slot, self_id)
                .await?
                .ok_or(AppError::NotFound);
        }
        ManagedBindingRequest::None => {}
    }
    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM bot_connections WHERE kind='one_bot11' AND enabled \
         AND config->>'self_id'=$1 ORDER BY created_at,id LIMIT 1",
    )
    .bind(self_id.to_string())
    .fetch_optional(state.repo.pool())
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    if let Some(connection_id) = existing {
        return Ok(connection_id);
    }
    Err(AppError::Forbidden)
}

async fn authorize_onebot_connection_after_upgrade(
    state: &AppState,
    self_id: u64,
    managed_request: &ManagedBindingRequest,
) -> Result<Uuid, AppError> {
    match tokio::time::timeout(
        ONEBOT_BIND_TIMEOUT,
        authorize_onebot_connection(state, self_id, managed_request),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err(AppError::Upstream(format!(
            "OneBot 账号绑定超过 {} 秒",
            ONEBOT_BIND_TIMEOUT.as_secs()
        ))),
    }
}

async fn mark_onebot_connected(state: &AppState, self_id: u64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE bot_connections SET status='connected',last_seen_at=now() \
         WHERE kind='one_bot11' AND config->>'self_id'=$1",
    )
    .bind(self_id.to_string())
    .execute(state.repo.pool())
    .await?;
    Ok(())
}

async fn refresh_onebot_heartbeat(state: &AppState, self_id: u64) -> Result<(), sqlx::Error> {
    // A received heartbeat proves that this WebSocket is alive. NapCat's
    // status.online field describes the QQ session and can briefly be false
    // while the transport remains connected, so it must not own this status.
    sqlx::query(
        "UPDATE bot_connections SET last_seen_at=now() \
         WHERE kind='one_bot11' AND config->>'self_id'=$1",
    )
    .bind(self_id.to_string())
    .execute(state.repo.pool())
    .await?;
    Ok(())
}

pub(crate) async fn claim_transport_event(
    state: &AppState,
    transport_kind: &str,
    bot_id: &str,
    external_event_id: &str,
) -> Result<bool, sqlx::Error> {
    let inserted: Option<i32> = sqlx::query_scalar(
        "INSERT INTO transport_event_receipts(transport_kind,bot_id,external_event_id) \
         VALUES($1,$2,$3) ON CONFLICT DO NOTHING RETURNING 1",
    )
    .bind(transport_kind)
    .bind(bot_id)
    .bind(external_event_id)
    .fetch_optional(state.repo.pool())
    .await?;
    Ok(inserted.is_some())
}

async fn claim_onebot_event(
    state: &AppState,
    self_id: u64,
    external_event_id: &str,
) -> Result<bool, sqlx::Error> {
    claim_transport_event(state, "one_bot11", &self_id.to_string(), external_event_id).await
}

async fn claim_onebot_message_once(state: &AppState, self_id: u64, message_id: i64) -> bool {
    if !state.onebot.remember_message(self_id, message_id).await {
        tracing::debug!(self_id, message_id, "ignored replayed OneBot message");
        return false;
    }
    let external_event_id = message_id.to_string();
    match claim_onebot_event(state, self_id, &external_event_id).await {
        Ok(true) => true,
        Ok(false) => {
            tracing::debug!(
                self_id,
                %external_event_id,
                "ignored durably replayed OneBot message"
            );
            false
        }
        Err(error) => {
            tracing::warn!(
                %error,
                self_id,
                %external_event_id,
                "failed to claim OneBot event receipt; refusing to execute it"
            );
            false
        }
    }
}

pub(crate) async fn prune_transport_event_receipts(state: &AppState) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "DELETE FROM transport_event_receipts WHERE received_at < now() - interval '14 days'",
    )
    .execute(state.repo.pool())
    .await?
    .rows_affected())
}

async fn observe_onebot_group(
    state: &AppState,
    self_id: u64,
    group_id: u64,
) -> Result<(), sqlx::Error> {
    let external_id = group_id.to_string();
    sqlx::query(
        r#"INSERT INTO group_candidates(connection_id,transport_kind,external_id,name,source,metadata)
           SELECT id,'one_bot11',$2,$3,'onebot_event','{"present":true}'::jsonb FROM bot_connections
           WHERE kind='one_bot11' AND enabled AND config->>'self_id'=$1
           ON CONFLICT(connection_id,external_id) DO UPDATE SET
             metadata=jsonb_set(group_candidates.metadata,'{present}','true'::jsonb,true),last_seen_at=now()"#,
    )
    .bind(self_id.to_string())
    .bind(&external_id)
    .bind(format!("QQ群 {external_id}"))
    .execute(state.repo.pool())
    .await?;
    Ok(())
}

async fn handle_socket(
    state: AppState,
    mut socket: WebSocket,
    header_self_id: Option<u64>,
    managed_request: ManagedBindingRequest,
) {
    tracing::info!("onebot reverse websocket connected");
    let socket_token = Uuid::new_v4();
    let (outbound_tx, mut outbound_rx) = mpsc::channel(32);
    let mut registered_self_id = None;
    // Authenticate and bind after the HTTP 101 response has been sent. This
    // keeps NapCat's five-second WebSocket handshake deadline independent of
    // database row locks. Until this succeeds, no messages are processed and
    // the socket is not visible to outbound senders.
    if let Some(self_id) = header_self_id {
        match authorize_onebot_connection_after_upgrade(&state, self_id, &managed_request).await {
            Ok(_) => {
                state
                    .onebot
                    .register(self_id, socket_token, outbound_tx.clone())
                    .await;
                registered_self_id = Some(self_id);
                if let Err(error) = mark_onebot_connected(&state, self_id).await {
                    tracing::warn!(%error, self_id, "failed to mark OneBot connection connected");
                }
            }
            Err(error) => {
                tracing::warn!(%error, self_id, "failed to bind OneBot connection after WebSocket upgrade");
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
        }
    }
    loop {
        let message = tokio::select! {
            outbound = outbound_rx.recv() => {
                let Some(action) = outbound else { break; };
                if socket.send(Message::Text(serde_json::to_string(&action).unwrap_or_default().into())).await.is_err() {
                    break;
                }
                continue;
            }
            message = socket.recv() => {
                let Some(Ok(message)) = message else { break; };
                message
            }
        };
        let Message::Text(text) = message else {
            if matches!(message, Message::Close(_)) {
                break;
            }
            continue;
        };
        if let Ok(response) = serde_json::from_str::<OneBotResponse>(&text) {
            if state.onebot.complete(response).await {
                continue;
            }
        }
        let Ok(event) = serde_json::from_str::<OneBotEvent>(&text) else {
            continue;
        };
        if let Some(registered) = registered_self_id {
            if registered != event.self_id {
                tracing::warn!(
                    registered_self_id = registered,
                    event_self_id = event.self_id,
                    "OneBot socket changed self ID; closing connection"
                );
                break;
            }
        } else {
            if let Err(error) =
                authorize_onebot_connection_after_upgrade(&state, event.self_id, &managed_request)
                    .await
            {
                tracing::warn!(%error, self_id=event.self_id, "failed to bind OneBot connection from first event after WebSocket upgrade");
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
            state
                .onebot
                .register(event.self_id, socket_token, outbound_tx.clone())
                .await;
            registered_self_id = Some(event.self_id);
            if let Err(error) = mark_onebot_connected(&state, event.self_id).await {
                tracing::warn!(%error, self_id=event.self_id, "failed to mark OneBot connection connected");
            }
        }
        if is_onebot_heartbeat(&event) {
            if let Err(error) = refresh_onebot_heartbeat(&state, event.self_id).await {
                tracing::warn!(%error, self_id=event.self_id, "failed to refresh OneBot heartbeat status");
            }
            continue;
        }
        if event.post_type != "message" {
            continue;
        }
        if event.message_type.as_deref() == Some("private") {
            let Some(candidate) = private_bot_admin_auth_candidate(&event) else {
                continue;
            };
            let Some(user_id) = event.user_id else {
                continue;
            };
            let Some(message_id) = event.message_id else {
                tracing::warn!(
                    self_id = event.self_id,
                    user_id,
                    "ignored OneBot private auth message without message_id"
                );
                continue;
            };
            if !claim_onebot_message_once(&state, event.self_id, message_id).await {
                continue;
            }
            let identity = ExternalIdentity {
                transport: TransportKind::OneBot11,
                bot_id: event.self_id.to_string(),
                scope_id: String::new(),
                external_id: user_id.to_string(),
            };
            let reply =
                match bot_admin::authenticate_and_grant(state.repo.pool(), &identity, candidate)
                    .await
                {
                    Ok(BotAdminAuthentication::Granted) => {
                        "认证成功：你已获得本 QQ 机器人的管理员权限。"
                    }
                    Ok(BotAdminAuthentication::Rejected) => "认证失败：认证信息无效。",
                    Err(error) => {
                        tracing::error!(
                            %error,
                            self_id = event.self_id,
                            user_id,
                            "failed to process private bot administrator authentication"
                        );
                        "认证暂时不可用，请稍后重试。"
                    }
                };
            let action = onebot_private_message(user_id, reply, Uuid::new_v4().to_string());
            if socket
                .send(Message::Text(
                    serde_json::to_string(&action).unwrap_or_default().into(),
                ))
                .await
                .is_err()
            {
                break;
            }
            continue;
        }
        if event.message_type.as_deref() != Some("group") {
            continue;
        }
        let Some(group_id) = event.group_id else {
            continue;
        };
        let Some(user_id) = event.user_id else {
            continue;
        };
        if is_onebot_self_message(&event) {
            continue;
        }
        if let Err(error) = observe_onebot_group(&state, event.self_id, group_id).await {
            tracing::warn!(%error, self_id=event.self_id, group_id, "failed to observe OneBot group membership");
        }
        let Some(message_id) = event.message_id else {
            tracing::warn!(
                self_id = event.self_id,
                group_id,
                "ignored OneBot group message without message_id"
            );
            continue;
        };
        if !claim_onebot_message_once(&state, event.self_id, message_id).await {
            continue;
        }
        let event_id = message_id.to_string();
        let content = event.raw_message.clone().unwrap_or_default();
        let clean = onebot_command_content(&content, event.self_id);
        if parse_bot_admin_auth_candidate(clean).is_some() {
            tracing::warn!(
                self_id = event.self_id,
                group_id,
                user_id,
                "ignored bot administrator authentication attempt sent to a group"
            );
            continue;
        }
        let normalized = NormalizedChatEvent {
            id: Uuid::now_v7(),
            external_event_id: event_id.clone(),
            identity: ExternalIdentity {
                transport: TransportKind::OneBot11,
                bot_id: event.self_id.to_string(),
                scope_id: group_id.to_string(),
                external_id: user_id.to_string(),
            },
            group_id: Some(group_id.to_string()),
            occurred_at: Utc
                .timestamp_opt(event.time, 0)
                .single()
                .unwrap_or_else(Utc::now),
            content: content.clone(),
            mentions_bot: cq_at_mentions(&content, event.self_id),
            is_command: has_command_prefix(clean),
            raw: serde_json::to_value(&event).unwrap_or_else(|_| json!({})),
        };
        match state.repo.record_chat_event(&normalized).await {
            Ok(ChatRecordOutcome::Stored(stored)) => {
                let stored_id = stored.id;
                let _ = state.events.send(ServerEvent {
                    event: "chat.message",
                    payload: serde_json::to_value(stored).unwrap_or(Value::Null),
                });
                let media_state = state.clone();
                let media_content = content.clone();
                let media_self_id = event.self_id;
                tokio::spawn(async move {
                    crate::chat_media::cache_onebot_message_images(
                        media_state,
                        media_self_id,
                        stored_id,
                        media_content,
                    )
                    .await;
                });
            }
            Ok(ChatRecordOutcome::Skipped(reason)) => {
                if normalized.is_command {
                    tracing::info!(
                        self_id = event.self_id,
                        group_id,
                        external_event_id = %event_id,
                        reason = reason.as_str(),
                        "OneBot command was handled without a chat record"
                    );
                } else {
                    tracing::debug!(
                        self_id = event.self_id,
                        group_id,
                        external_event_id = %event_id,
                        reason = reason.as_str(),
                        "OneBot group message was not recorded"
                    );
                }
            }
            Err(error) => {
                tracing::warn!(self_id=event.self_id, group_id, external_event_id=%event_id, %error, "failed to persist OneBot group message");
            }
        }
        if !normalized.is_command {
            if !is_active_responder(&state, event.self_id, group_id).await {
                continue;
            }
            let reply = match keyword_replies::find_exact_keyword_reply(
                state.repo.pool(),
                "one_bot11",
                &group_id.to_string(),
                clean,
            )
            .await
            {
                Ok(reply) => reply,
                Err(error) => {
                    tracing::warn!(
                        %error,
                        self_id = event.self_id,
                        group_id,
                        "failed to look up exact keyword reply"
                    );
                    None
                }
            };
            let Some(reply) = reply else {
                continue;
            };
            let reply_content = reply.content.clone();
            let action = if let Some(asset_id) = reply.image_asset_id {
                match load_media_asset(&state, asset_id).await {
                    Ok((content_type, data)) => onebot_group_rich_message(
                        group_id,
                        reply.content,
                        Some((&content_type, &data)),
                        Uuid::new_v4().to_string(),
                    ),
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            %asset_id,
                            "failed to load OneBot keyword reply image"
                        );
                        onebot_group_message(group_id, reply.content, Uuid::new_v4().to_string())
                    }
                }
            } else {
                onebot_group_message(group_id, reply.content, Uuid::new_v4().to_string())
            };
            tokio::spawn(deliver_onebot_group_reply(
                state.clone(),
                event.self_id,
                action,
                BotGroupReplyRecord {
                    connection_id: None,
                    transport: TransportKind::OneBot11,
                    bot_id: event.self_id.to_string(),
                    group_id: group_id.to_string(),
                    content: reply_content,
                    reply_to: Some(event_id.clone()),
                    upstream: Value::Null,
                },
                "keyword-reply",
            ));
            continue;
        }
        let Some(command) = parse_command(clean, '.') else {
            continue;
        };
        if !is_active_responder(&state, event.self_id, group_id).await {
            continue;
        }
        if !group_bot_enabled(&state, "one_bot11", &group_id.to_string()).await
            && !command_allowed_while_group_disabled(&command)
        {
            continue;
        }
        let hidden_roll = matches!(&command, BotCommand::Roll { hidden: true, .. });
        let hidden_roll_actor = hidden_roll.then(|| onebot_actor_name(&event));
        let response = execute_for_event(&state, &normalized, command).await;
        let mut public_reply_content = None;
        let action = match response {
            Ok(reply) if reply.visibility == Visibility::Public => {
                public_reply_content = Some(reply.content.clone());
                Some(if let Some(nodes) = reply.aggregate {
                    onebot_group_forward_message(
                        group_id,
                        event.self_id,
                        nodes,
                        Uuid::new_v4().to_string(),
                    )
                } else if let Some(asset_id) = reply.image_asset_id {
                    match load_media_asset(&state, asset_id).await {
                        Ok((content_type, data)) => onebot_group_rich_message(
                            group_id,
                            reply.content,
                            Some((&content_type, &data)),
                            Uuid::new_v4().to_string(),
                        ),
                        Err(error) => {
                            tracing::warn!(%error, %asset_id, "failed to load OneBot reply image");
                            onebot_group_message(
                                group_id,
                                reply.content,
                                Uuid::new_v4().to_string(),
                            )
                        }
                    }
                } else {
                    onebot_group_message(group_id, reply.content, Uuid::new_v4().to_string())
                })
            }
            Ok(reply) if hidden_roll => {
                let state_for_delivery = state.clone();
                let self_id = event.self_id;
                let actor_name = hidden_roll_actor.unwrap_or_else(|| "调查员".into());
                let hidden_reply_to = event_id.clone();
                tokio::spawn(async move {
                    deliver_hidden_roll_with_templates(
                        state_for_delivery,
                        self_id,
                        group_id,
                        user_id,
                        actor_name,
                        reply.content,
                        hidden_reply_to,
                    )
                    .await;
                });
                None
            }
            Ok(reply) => {
                let content = format!("私密指令结果（群 {group_id}）：{}", reply.content);
                Some(if let Some(asset_id) = reply.image_asset_id {
                    match load_media_asset(&state, asset_id).await {
                        Ok((content_type, data)) => onebot_private_rich_message(
                            user_id,
                            content,
                            Some((&content_type, &data)),
                            Uuid::new_v4().to_string(),
                        ),
                        Err(error) => {
                            tracing::warn!(%error, %asset_id, "failed to load OneBot private reply image");
                            onebot_private_message(user_id, content, Uuid::new_v4().to_string())
                        }
                    }
                } else {
                    onebot_private_message(user_id, content, Uuid::new_v4().to_string())
                })
            }
            Err(message) => Some(onebot_group_message(
                group_id,
                {
                    let content = format!("指令无法执行：{message}");
                    public_reply_content = Some(content.clone());
                    content
                },
                Uuid::new_v4().to_string(),
            )),
        };
        let Some(action) = action else {
            continue;
        };
        if let Some(content) = public_reply_content {
            tokio::spawn(deliver_onebot_group_reply(
                state.clone(),
                event.self_id,
                action,
                BotGroupReplyRecord {
                    connection_id: None,
                    transport: TransportKind::OneBot11,
                    bot_id: event.self_id.to_string(),
                    group_id: group_id.to_string(),
                    content,
                    reply_to: Some(event_id.clone()),
                    upstream: Value::Null,
                },
                "group-reply",
            ));
            continue;
        }
        if socket
            .send(Message::Text(
                serde_json::to_string(&action).unwrap_or_default().into(),
            ))
            .await
            .is_err()
        {
            break;
        }
    }
    if let Some(self_id) = registered_self_id {
        state
            .onebot
            .unregister(state.repo.pool(), self_id, socket_token)
            .await;
    }
    tracing::warn!("onebot reverse websocket disconnected");
}

fn onebot_actor_name(event: &OneBotEvent) -> String {
    let candidate = event
        .sender
        .get("card")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .or_else(|| event.sender.get("nickname").and_then(Value::as_str))
        .unwrap_or("调查员");
    let name = candidate
        .chars()
        .filter(|character| !character.is_control())
        .take(64)
        .collect::<String>();
    let name = name.trim();
    if name.is_empty() {
        "调查员".into()
    } else {
        name.into()
    }
}

async fn deliver_hidden_roll_with_templates(
    state: AppState,
    self_id: u64,
    group_id: u64,
    user_id: u64,
    actor_name: String,
    result: String,
    reply_to: String,
) {
    let profile_id = effective_reply_profile_id(&state, "one_bot11", &group_id.to_string()).await;
    let group_id_text = group_id.to_string();
    let values = HiddenRollReplyValues {
        name: &actor_name,
        group_id: &group_id_text,
        result: &result,
    };
    let (private_content, private_image) = render_hidden_roll_slot(
        &state,
        profile_id,
        "private_result",
        &values,
        "暗骰结果（群 {group_id}）：{result}",
    )
    .await;
    let private_delivery = if let Some(asset_id) = private_image {
        match load_media_asset(&state, asset_id).await {
            Ok((content_type, data)) => {
                state
                    .onebot
                    .send_group_temporary_rich_message(
                        self_id,
                        group_id,
                        user_id,
                        &private_content,
                        (&content_type, &data),
                    )
                    .await
            }
            Err(error) => {
                tracing::warn!(%error, %asset_id, "failed to load hidden-roll private image");
                state
                    .onebot
                    .send_group_temporary_message(self_id, group_id, user_id, &private_content)
                    .await
            }
        }
    } else {
        state
            .onebot
            .send_group_temporary_message(self_id, group_id, user_id, &private_content)
            .await
    };
    let (notice, notice_image) = match private_delivery {
        Ok(_) => {
            render_hidden_roll_slot(
                &state,
                profile_id,
                "delivered",
                &values,
                "{name}进行了一次暗骰，结果已通过私聊发送。",
            )
            .await
        }
        Err(error) => {
            tracing::warn!(
                %error,
                self_id,
                group_id,
                user_id,
                "failed to deliver hidden roll through a OneBot group temporary chat"
            );
            render_hidden_roll_slot(
                &state,
                profile_id,
                "delivery_failed",
                &values,
                "{name}的暗骰结果无法私发，请先添加机器人好友后重试。",
            )
            .await
        }
    };
    let notice_result = if let Some(asset_id) = notice_image {
        match load_media_asset(&state, asset_id).await {
            Ok((content_type, data)) => {
                state
                    .onebot
                    .send_group_rich_message(self_id, group_id, &notice, (&content_type, &data))
                    .await
            }
            Err(error) => {
                tracing::warn!(%error, %asset_id, "failed to load hidden-roll group notice image");
                state
                    .onebot
                    .send_group_message(self_id, group_id, &notice)
                    .await
            }
        }
    } else {
        state
            .onebot
            .send_group_message(self_id, group_id, &notice)
            .await
    };
    match notice_result {
        Ok(upstream) => {
            record_bot_group_reply(
                &state,
                BotGroupReplyRecord {
                    connection_id: None,
                    transport: TransportKind::OneBot11,
                    bot_id: self_id.to_string(),
                    group_id: group_id.to_string(),
                    content: notice,
                    reply_to: Some(reply_to),
                    upstream,
                },
            )
            .await;
        }
        Err(error) => {
            tracing::warn!(
                %error,
                self_id,
                group_id,
                user_id,
                "failed to send the hidden-roll delivery notice"
            );
        }
    }
}

async fn render_hidden_roll_slot(
    state: &AppState,
    profile_id: Option<Uuid>,
    slot: &str,
    values: &HiddenRollReplyValues<'_>,
    fallback: &str,
) -> (String, Option<Uuid>) {
    let selected = match match profile_id {
        Some(profile_id) => {
            select_reply_template_for_profile(state.repo.pool(), profile_id, "hidden_roll", slot)
                .await
        }
        None => select_reply_template(state.repo.pool(), "hidden_roll", slot).await,
    } {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(%error, slot, "failed to select hidden-roll reply template");
            None
        }
    };
    if let Some(template) = selected {
        match render_hidden_roll_reply_template(&template.template_text, slot, values) {
            Ok(content) => return (content, template.image_asset_id),
            Err(error) => {
                tracing::warn!(%error, slot, "invalid hidden-roll reply template; using fallback")
            }
        }
    }
    let content = default_hidden_roll_template(slot)
        .or(Some(fallback))
        .and_then(|template| render_hidden_roll_reply_template(template, slot, values).ok())
        .unwrap_or_else(|| fallback.to_owned());
    (content, None)
}

pub(crate) async fn effective_reply_profile_id(
    state: &AppState,
    transport_kind: &str,
    group_external_id: &str,
) -> Option<Uuid> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT COALESCE(active_campaign.reply_profile_id,group_record.reply_profile_id,default_profile.id) \
         FROM groups group_record \
         CROSS JOIN reply_profiles default_profile \
         LEFT JOIN campaigns active_campaign \
           ON active_campaign.group_id=group_record.id AND active_campaign.status='active' \
         WHERE default_profile.is_default AND group_record.transport_kind=$1 AND group_record.external_id=$2",
    )
    .bind(transport_kind)
    .bind(group_external_id)
    .fetch_optional(state.repo.pool())
    .await
    .ok()
    .flatten()
}

// The transport-only unit tests exercise delivery privacy without a database.
// Production always uses `deliver_hidden_roll_with_templates` above.
#[cfg(test)]
async fn deliver_hidden_roll(
    onebot: Arc<OneBotHub>,
    self_id: u64,
    group_id: u64,
    user_id: u64,
    actor_name: String,
    result: String,
) {
    let private_content = format!("暗骰结果（群 {group_id}）：{result}");
    let notice = match onebot
        .send_group_temporary_message(self_id, group_id, user_id, &private_content)
        .await
    {
        Ok(_) => format!("{actor_name}进行了一次暗骰，结果已通过私聊发送。"),
        Err(error) => {
            tracing::warn!(
                %error,
                self_id,
                group_id,
                user_id,
                "failed to deliver hidden roll through a OneBot group temporary chat"
            );
            format!("{actor_name}的暗骰结果无法私发，请先添加机器人好友后重试。")
        }
    };
    if let Err(error) = onebot.send_group_message(self_id, group_id, &notice).await {
        tracing::warn!(
            %error,
            self_id,
            group_id,
            user_id,
            "failed to send the hidden-roll delivery notice"
        );
    }
}

pub(crate) async fn load_media_asset(
    state: &AppState,
    asset_id: Uuid,
) -> Result<(String, Vec<u8>), AppError> {
    let row = sqlx::query("SELECT content_type,data FROM media_assets WHERE id=$1")
        .bind(asset_id)
        .fetch_optional(state.repo.pool())
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?
        .ok_or(AppError::NotFound)?;
    Ok((row.get("content_type"), row.get("data")))
}

async fn bot_group_reply_sender_name(state: &AppState, record: &BotGroupReplyRecord) -> String {
    let name = if let Some(connection_id) = record.connection_id {
        sqlx::query_scalar::<_, String>("SELECT name FROM bot_connections WHERE id=$1")
            .bind(connection_id)
            .fetch_optional(state.repo.pool())
            .await
            .ok()
            .flatten()
    } else {
        let kind = match &record.transport {
            TransportKind::OneBot11 => "one_bot11",
            TransportKind::QqOfficial => "qq_official",
            TransportKind::Simulator => "simulator",
        };
        sqlx::query_scalar::<_, String>(
            "SELECT name FROM bot_connections WHERE kind=$1 AND config->>'self_id'=$2 ORDER BY status='connected' DESC,created_at,id LIMIT 1",
        )
        .bind(kind)
        .bind(&record.bot_id)
        .fetch_optional(state.repo.pool())
        .await
        .ok()
        .flatten()
    };
    name.filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "夜骰".into())
}

pub(crate) async fn record_bot_group_reply(state: &AppState, record: BotGroupReplyRecord) {
    let sender_name = bot_group_reply_sender_name(state, &record).await;
    let content = if record.content.trim().is_empty() {
        "[图片]".to_owned()
    } else {
        record.content.clone()
    };
    let event_id = Uuid::now_v7();
    let event = NormalizedChatEvent {
        id: event_id,
        external_event_id: format!("bot-reply:{event_id}"),
        identity: ExternalIdentity {
            transport: record.transport,
            bot_id: record.bot_id.clone(),
            scope_id: record.group_id.clone(),
            external_id: record.bot_id,
        },
        group_id: Some(record.group_id),
        occurred_at: Utc::now(),
        content,
        mentions_bot: false,
        is_command: false,
        raw: json!({
            "source":"bot_reply",
            "sender":{"nickname":sender_name},
            "reply_to":record.reply_to,
            "upstream":record.upstream,
        }),
    };
    match state.repo.record_outbound_chat_event(&event).await {
        Ok(ChatRecordOutcome::Stored(stored)) => {
            let _ = state.events.send(ServerEvent {
                event: "chat.message",
                payload: serde_json::to_value(stored).unwrap_or(Value::Null),
            });
        }
        Ok(ChatRecordOutcome::Skipped(reason)) => {
            tracing::debug!(reason = reason.as_str(), "bot group reply was not recorded");
        }
        Err(error) => {
            tracing::warn!(%error, "failed to persist bot group reply");
        }
    }
}

async fn deliver_onebot_group_reply(
    state: AppState,
    self_id: u64,
    action: OneBotAction,
    mut record: BotGroupReplyRecord,
    echo_prefix: &'static str,
) {
    match state.onebot.send_action(self_id, action, echo_prefix).await {
        Ok(upstream) => {
            record.upstream = upstream;
            record_bot_group_reply(&state, record).await;
        }
        Err(error) => {
            tracing::warn!(%error, self_id, "failed to deliver OneBot group reply");
        }
    }
}

fn is_onebot_heartbeat(event: &OneBotEvent) -> bool {
    event.post_type == "meta_event" && event.meta_event_type.as_deref() == Some("heartbeat")
}

fn is_onebot_self_message(event: &OneBotEvent) -> bool {
    event.user_id == Some(event.self_id)
}

fn private_bot_admin_auth_candidate(event: &OneBotEvent) -> Option<&str> {
    if event.post_type != "message"
        || event.message_type.as_deref() != Some("private")
        || event.group_id.is_some()
        || event.user_id.is_none()
        || is_onebot_self_message(event)
    {
        return None;
    }
    parse_bot_admin_auth_candidate(event.raw_message.as_deref()?)
}

fn parse_bot_admin_auth_candidate(content: &str) -> Option<&str> {
    let content = content.trim();
    let candidate = content
        .strip_prefix("auth ")
        .or_else(|| content.strip_prefix(".auth "))?;
    (!candidate.is_empty() && !candidate.chars().any(char::is_whitespace)).then_some(candidate)
}

async fn is_active_responder(state: &AppState, self_id: u64, group_id: u64) -> bool {
    let preferred = match sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT preferred_bot_id FROM groups WHERE external_id=$1 AND transport_kind='one_bot11'",
    )
    .bind(group_id.to_string())
    .fetch_optional(state.repo.pool())
    .await
    {
        Ok(value) => value.flatten(),
        Err(error) => {
            tracing::warn!(%error, group_id, "failed to load preferred OneBot responder");
            return false;
        }
    };
    let active_self_id: Option<String> = match sqlx::query_scalar(
        "SELECT bc.config->>'self_id' FROM bot_connections bc \
         JOIN group_candidates gc ON gc.connection_id=bc.id AND gc.external_id=$2 \
           AND COALESCE((gc.metadata->>'present')::boolean,true) \
         WHERE bc.kind='one_bot11' AND bc.enabled AND bc.status='connected' \
           AND NULLIF(bc.config->>'self_id','') IS NOT NULL \
         ORDER BY (bc.id IS NOT DISTINCT FROM $1) DESC,bc.created_at,bc.id LIMIT 1",
    )
    .bind(preferred)
    .bind(group_id.to_string())
    .fetch_optional(state.repo.pool())
    .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(%error, group_id, "failed to select active OneBot responder");
            return false;
        }
    };
    active_self_id
        .as_deref()
        .and_then(|value| value.parse::<u64>().ok())
        == Some(self_id)
}

pub(crate) async fn group_bot_enabled(
    state: &AppState,
    transport_kind: &str,
    group_external_id: &str,
) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT bot_enabled FROM groups WHERE external_id=$1 AND transport_kind=$2",
    )
    .bind(group_external_id)
    .bind(transport_kind)
    .fetch_optional(state.repo.pool())
    .await
    .ok()
    .flatten()
    .unwrap_or(true)
}

pub(crate) fn command_allowed_while_group_disabled(command: &BotCommand) -> bool {
    matches!(
        command,
        BotCommand::Bot { action, .. }
            if matches!(action.as_str(), "" | "status" | "状态" | "on" | "enable" | "开启")
    ) || matches!(command, BotCommand::ReplyProfile { .. })
}

fn onebot_command_content(content: &str, self_id: u64) -> &str {
    let original = content.trim_start();
    let self_id = self_id.to_string();
    let mut remainder = original;
    let mut mentions_self = false;
    while let Some((target, after)) = strip_leading_cq_at(remainder) {
        mentions_self |= target == self_id;
        remainder = after.trim_start();
    }
    if mentions_self {
        remainder
    } else {
        original
    }
}

fn strip_leading_cq_at(content: &str) -> Option<(&str, &str)> {
    let rest = content.strip_prefix("[CQ:at,")?;
    let end = rest.find(']')?;
    let params = &rest[..end];
    let target = params
        .split(',')
        .find_map(|param| param.strip_prefix("qq="))?;
    Some((target, &rest[end + 1..]))
}

fn cq_at_mentions(content: &str, self_id: u64) -> bool {
    let self_id = self_id.to_string();
    let mut remainder = content;
    while let Some(start) = remainder.find("[CQ:at,") {
        let candidate = &remainder[start..];
        if let Some((target, after)) = strip_leading_cq_at(candidate) {
            if target == self_id {
                return true;
            }
            remainder = after;
        } else {
            remainder = &candidate["[CQ:at,".len()..];
        }
    }
    false
}

fn has_command_prefix(content: &str) -> bool {
    matches!(
        content.trim_start().chars().next(),
        Some('.' | '。' | '．' | '｡')
    )
}

struct ExecutedCommand {
    content: String,
    visibility: Visibility,
    roll: Option<RollAudit>,
    aggregate: Option<Vec<String>>,
}

pub(crate) struct CommandReply {
    pub(crate) content: String,
    pub(crate) visibility: Visibility,
    pub(crate) aggregate: Option<Vec<String>>,
    pub(crate) image_asset_id: Option<Uuid>,
}

struct RollAudit {
    expression: String,
    result: Value,
    algorithm: String,
}

fn execute(command: BotCommand, public_url: &str) -> Result<ExecutedCommand, String> {
    match command {
        BotCommand::Roll {
            expression,
            reason,
            hidden,
        } => {
            let result =
                roll_secure(&expression, DiceLimits::default()).map_err(|e| e.to_string())?;
            let details = result
                .terms
                .iter()
                .map(|t| format!("{}={:?}", t.notation, t.results))
                .collect::<Vec<_>>()
                .join(", ");
            let content = format!(
                "{}{} = {}{}",
                reason
                    .as_deref()
                    .map(|value| format!("{value}："))
                    .unwrap_or_default(),
                result.expression,
                result.value,
                if details.is_empty() {
                    String::new()
                } else {
                    format!(" ({details})")
                }
            );
            let visibility = if hidden {
                Visibility::KeeperOnly
            } else {
                Visibility::Public
            };
            let mut audit_result =
                serde_json::to_value(&result).map_err(|error| error.to_string())?;
            if let (Some(reason), Some(values)) = (reason, audit_result.as_object_mut()) {
                values.insert("reason".into(), Value::String(reason));
            }
            let audit = RollAudit {
                expression: result.expression.clone(),
                result: audit_result,
                algorithm: result.algorithm.clone(),
            };
            Ok(ExecutedCommand {
                content,
                visibility,
                roll: Some(audit),
                aggregate: None,
            })
        }
        BotCommand::Check { .. }
        | BotCommand::Sanity { .. }
        | BotCommand::TemporaryInsanity
        | BotCommand::SummaryInsanity
        | BotCommand::PermanentInsanity => Err("COC 检定命令缺少活动跑团上下文".into()),
        BotCommand::Help { topic } => {
            let reply = help_reply(&topic);
            Ok(ExecutedCommand {
                content: reply.content,
                visibility: Visibility::Public,
                roll: None,
                aggregate: reply.aggregate,
            })
        }
        BotCommand::GetBook { topic } => {
            let reply = getbook_reply(&topic, public_url);
            Ok(ExecutedCommand {
                content: reply.content,
                visibility: Visibility::Public,
                roll: None,
                aggregate: reply.aggregate,
            })
        }
        BotCommand::GenerateCharacter { .. }
        | BotCommand::Background { .. }
        | BotCommand::Trait { .. }
        | BotCommand::Growth { .. }
        | BotCommand::Character { .. }
        | BotCommand::Team { .. }
        | BotCommand::Log { .. }
        | BotCommand::Clue { .. }
        | BotCommand::Draw { .. }
        | BotCommand::Bot { .. }
        | BotCommand::ReplyProfile { .. } => Err("团务命令缺少数据库上下文".into()),
    }
}

struct HelpReply {
    content: String,
    aggregate: Option<Vec<String>>,
}

fn getbook_reply(topic: &str, public_url: &str) -> HelpReply {
    let normalized = topic
        .trim()
        .to_ascii_lowercase()
        .replace(char::is_whitespace, "");
    let nodes = match normalized.as_str() {
        "card" | "人物卡" | "角色卡" | "人物卡表" => {
            let mut nodes = vec![
                "COC 7 人物卡\n可下载夜骰提供的空白人物卡模板；文件只包含录入栏与派生公式，不包含规则书正文。".to_owned(),
            ];
            if let Some(download_url) = public_character_sheet_url(public_url) {
                nodes.push(format!("下载地址\n{download_url}"));
            } else {
                nodes.push(
                    "当前为仅本机可访问的部署，群成员无法使用 127.0.0.1 下载链接。请管理员在夜骰网页「命令手册」下载人物卡后作为群文件发送；配置可公开访问的 DICE_PUBLIC_URL 后，本命令会返回公开下载地址。"
                        .to_owned(),
                );
            }
            nodes
        }
        "make" | "车卡" | "车卡指南" | "创建人物卡" => vec![
            "COC 7 简明车卡指南（夜骰原创摘要）\n先确定时代、调查员概念、姓名和年龄；职业及技能范围请以你有权使用的规则资料和 KP 房规为准。".to_owned(),
            "生成属性\nSTR/力量、CON/体质、DEX/敏捷、APP/外貌、POW/意志、Luck/幸运：3d6×5。\nSIZ/体型、INT/智力（灵感）、EDU/教育：(2d6+6)×5。\n可用 `.coc` 生成一组，满意后用 `.st 属性...` 录入。".to_owned(),
            "填写派生值\nHP=floor((CON+SIZ)/10)，MP=floor(POW/5)，初始 SAN=POW，SAN 上限=99-克苏鲁神话；闪避=floor(DEX/2)，母语=EDU，兴趣技能点=INT×2。DB/Build 与 MOV 可用 `.help COC规则` 查询。".to_owned(),
            "完成并核对\n按职业和 KP 房规分配职业技能点，再分配兴趣技能点；填写背景与随身物品。用 `.st show` 核对，确认后可 `.st lock` 锁定人物卡。".to_owned(),
        ],
        _ => vec![
            "资料获取\n.getbook card  获取 COC 7 空白人物卡模板\n.getbook make  查看简明原创车卡指南".to_owned(),
            "项目不会打包规则书、第三方人物卡正文或参考骰娘的资料；请只导入和使用你有权使用的内容。".to_owned(),
        ],
    };
    HelpReply {
        content: nodes.join("\n\n"),
        aggregate: Some(nodes),
    }
}

fn public_character_sheet_url(public_url: &str) -> Option<String> {
    let base = public_url.trim().trim_end_matches('/');
    let parsed = url::Url::parse(base).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host()?;
    let local = match host {
        url::Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(address) => address.is_loopback() || address.is_unspecified(),
        url::Host::Ipv6(address) => address.is_loopback() || address.is_unspecified(),
    };
    (!local).then(|| format!("{base}/downloads/DiceKeeper-COC7-Character-Sheet.xlsx"))
}

fn help_reply(topic: &str) -> HelpReply {
    let normalized = topic
        .trim()
        .to_ascii_lowercase()
        .replace(char::is_whitespace, "");
    if let Some(nodes) = coc_rule_help_nodes(&normalized) {
        return HelpReply {
            content: nodes.join("\n\n"),
            aggregate: Some(nodes),
        };
    }
    let content = match normalized.as_str() {
        "" => "夜骰命令\n.r 通用骰  .rd 单骰简写  .rh 暗骰\n.ra/.rc 检定  .rb/.rp 奖惩骰  .sc 理智检定  .ti 即时疯狂  .li 不定时疯狂  .pi 永久疯狂\n.coc 车卡  .bg 背景  .tz 特质  .en 成长\n.st/.nn 人物卡  .getbook 资料\n.persona/.profile/.身份 身份模板  .team 团队  .log 记录  .clue 线索\n.draw/.deck/.drawh 牌堆  .bot 群响应\n使用 .help persona 查看身份模板切换；完整手册请在 KP 网页打开「命令手册」。".into(),
        "r" | "rh" | "通用骰" | "骰点" => "通用骰\n.r [表达式] [原因]  公开骰\n.rh [表达式] [原因]  暗骰\n省略表达式时默认 1d100；支持 NdM、括号和 + - * /。\n兼容全角数字、全角括号、×、÷；例如 .r ２Ｄ６＋３ 伤害。\nOneBot 暗骰优先通过群临时会话私发并在群内提示；私发失败时只提示先添加机器人好友。QQ 官方通道不支持群临时会话，绝不会把暗骰结果发到群里。".into(),
        "rd" | "随机整数" | "随机数" => "单骰简写\n.rd[面数] [原因]  等同于 .r1d[面数] [原因]\n例如 .rd10 完全等同于 .r1d10；.rd 10 抽签等同于 .r 1d10 抽签。\n省略面数时默认 100；面数限制与通用骰相同，支持 1 到 100000，兼容全角数字。".into(),
        "st" | "nn" | "人物卡" | "角色卡" => "人物卡\n.st 属性...  按 QQ 名自动建卡或更新\n.st new [名称] 属性...  新建，可省略名称\n.st show/list/get  查看人物卡、列表或显式录入值\n.st use 名称  切换当前卡\n.st rename 名称 / .nn 名称  改名\n.st lock/unlock  锁定或解锁\n.st cp [接收码]  生成或接收一次性传递码\n.st rm [名称] confirm  删除整张卡\n.st clr confirm  清空属性（clear 同义）\n.st export  私密导出".into(),
        "check" | "ra" | "rc" | "rb" | "rp" | "检定" => "COC 检定\n.ra/.rc 技能 目标值  普通检定\n.rb/.rp 技能 目标值 [1-5]  七版奖惩骰\n.sc 成功损失/失败损失  理智检定\n.ti 进入临时疯狂后抽取即时症状、恐惧/狂躁 D100 子表和持续轮数\n.li 或 .ti 不定  抽取不定时疯狂症状、恐惧/狂躁 D100 子表和持续小时\n.pi 进入永久性疯狂提示；不自动修改人物卡，最终由 KP 处理\n显式目标值无需活动团；省略目标值时从当前角色卡读取。\n.ra help 与 .help ra 都可查看本说明；规则解释请用 .help COC规则。".into(),
        "coc" | "车卡" | "人物生成" => "COC 人物属性生成\n.coc [1-10]  按当前跑团的 COC 5/6/7 规则生成属性；默认 1 组，只生成不自动写入人物卡。\nCOC 7 的基础属性、派生值与边界可用 .help COC规则 查询。".into(),
        "bg" | "背景" | "人物背景" => "人物背景\n.bg [1-10]  从资料库中的「COC7 人物背景」牌堆抽取；默认 1 条。\n该牌堆是可编辑的原创起点，管理员可在网页资料库中增删自己的合法内容。".into(),
        "tz" | "特质" | "非官方特质" => "非官方特质\n.tz [1-10]  从资料库中的「COC7 非官方特质」牌堆抽取；默认 1 条。\n结果会标明非官方；管理员可在网页资料库中编辑牌堆。".into(),
        "getbook" | "book" | "资料" | "资料获取" => "资料获取\n.getbook card  获取 COC 7 空白人物卡模板\n.getbook make  查看简明原创车卡指南\n此命令不要求活动团；项目不打包规则书或第三方版权正文。".into(),
        "en" | "成长" | "成长检定" => "成长检定\n.en 技能 [技能...]  对当前人物卡中已录入的技能逐项成长，支持自定义技能。\n1d100 大于当前值或不小于 96 时成长 1d10；否则不变。核心属性、HP/MP/SAN、幸运、年龄、DB/Build/MOV、技能点等派生/资源值，以及信用评级和克苏鲁神话不能通过本命令成长；角色卡锁定时拒绝修改。骰点、旧值和新值都会记录。".into(),
        "san" | "sc" => "理智检定\n.sc 成功损失/失败损失，例如 .sc 0/1d6\n人物卡可使用 san、SAN、理智或理智值；没有 SAN 时可按 POW/意志初始化。\n一次损失至少 5 点时会用 INT/智力/灵感继续判定临时疯狂；触发后可用 .ti 抽取即时症状。角色卡锁定时不会自动扣除。".into(),
        "ti" | "临时疯狂" | "即时疯狂" | "疯狂症状" => "临时疯狂症状\n.ti  先掷 1d10 抽取即时疯狂症状，再掷 1d10 决定持续轮数。\n抽到恐惧（9）或狂躁（10）时，会继续掷 1d100 查询对应子表，并返回编号、中文名、英文名和说明；例如 96 可得到女巫恐惧症（Wiccaphobia）。\n此命令用于 .sc 已判定进入临时疯狂后的现场发作，不会再次扣除 SAN；即使群尚未建立跑团也可使用。\n.ti 不定 等同于 .li；.li 为不定时/总结疯狂，持续 1d10 小时。\n.pi 为永久性疯狂提示，不会自动扣除或修改 SAN。\n.ti help 与 .help ti 都可查看本说明。".into(),
        "li" | "不定时疯狂" | "总结疯狂" | "不定疯狂" => "不定时疯狂（总结疯狂）\n.li 或 .ti 不定  抽取 1d10 症状、恐惧/狂躁 D100 子表，并给出 1d10 小时持续时间。\n结果只供 KP 叙事参考，不自动改变人物卡状态；可在网页「检定文案集」的「总结疯狂」中自定义每个症状档位。".into(),
        "pi" | "永久疯狂" | "彻底疯狂" => "永久性疯狂\n.pi  提示 SAN 降至 0 后的永久性疯狂状态。\n夜骰只记录状态轨迹，不删除或接管人物卡；最终角色处置由 KP 确认。可在网页「检定文案集」的「永久疯狂」中自定义回复。".into(),
        "team" | "团队" | "团务" => "团队\n.team join/leave  加入或退出\n.team observe/play  旁观或参团\n.team list/status  查看团队\n.team link [绑定码]  跨机器人关联身份".into(),
        "draw" | "deck" | "牌堆" => "牌堆\n.draw/.deck  列出可用牌堆\n.draw/.deck 牌堆名  公开抽取\n.drawh 牌堆名  私密抽取\n名称可使用唯一的部分匹配；无放回状态按跑团隔离。".into(),
        "bot" | "机器人" | "群响应" => "群响应\n.bot status  查看状态\n.bot off/on  停止或恢复响应，仅授权 KP/管理员\n关闭后仍可使用 .bot status/on。".into(),
        "persona" | "profile" | "identity" | "身份" | "模板" | "模版" | "replyprofile" => "身份模板\n.persona list  查看可用身份模板\n.persona current  查看当前模板\n.persona use 模板名  切换当前跑团的回复模板（仅 KP/管理员）\n.persona group 模板名  设置本群默认模板（仅 KP/管理员）\n.persona reset  恢复本群默认模板\n也兼容 .profile、.身份、.模板；模板由网页「资料库 → 身份模板」创建和编辑。".into(),
        "log" | "记录" => "群聊记录\n.log status  查看状态\n.log on/off  开关普通群聊记录，仅 KP\n.log tail [1-10]  查看最近记录".into(),
        "clue" | "线索" => "线索\n.clue list/show  查看可见线索\n.clue add 标题 | 正文  新增 KP 私有线索\n.clue publish/hide/delete  公开、隐藏或删除，仅 KP".into(),
        _ => "没有这个帮助主题；可用主题：r、rd、ra、sc、ti、st、coc、bg、tz、getbook、en、persona、team、draw、bot、log、clue、COC规则；也可查询“大成功、奖励骰、理智、临时疯狂、HP、DB、Build、MOV、闪避、成长、属性映射”等关键词。".into(),
    };
    HelpReply {
        content,
        aggregate: None,
    }
}

fn coc_rule_help_nodes(topic: &str) -> Option<Vec<String>> {
    let is_index = matches!(topic, "coc规则" | "规则" | "规则查询" | "检定规则");
    let contains_any = |keywords: &[&str]| keywords.iter().any(|keyword| topic.contains(keyword));
    let success = contains_any(&["成功", "失败", "困难", "极难", "贯穿", "临界"]);
    let bonus = contains_any(&["奖励骰", "惩罚骰", "奖惩骰"]);
    let sanity = contains_any(&["理智", "san"]);
    let derived = contains_any(&["db", "伤害加值", "build", "体格", "mov", "移动", "闪避"]);
    let growth = contains_any(&["成长", "成长检定"]);
    let attributes = contains_any(&[
        "hp", "生命", "属性", "体质", "体型", "敏捷", "dex", "con", "siz", "映射",
    ]);
    if !(is_index || success || bonus || sanity || attributes || derived || growth) {
        return None;
    }
    let mut nodes = vec![
        "COC 规则查询\n夜骰按跑团选择的 COC 5/6/7 规则包计算；通用骰团只提供表达式骰。可继续查询：成功等级、奖励骰、理智、HP、DB、Build、MOV、闪避、成长、属性映射。".to_owned(),
    ];
    if is_index || success {
        nodes.push("成功等级\n本项目房规：COC 5/6/7 的 01-05 一律为大成功。\nCOC 5/6：从 06 开始，不超过目标值的 1/5 为极难成功，其余不超过目标值为成功。\nCOC 7：从 06 开始，不超过目标值的 1/5 为极难成功，之后不超过 1/2 为困难成功，其余不超过目标值为成功；除法结果向下取整。100 总是大失败，目标值低于 50 时 96-100 均为大失败。\n贯穿不是独立成功等级；在 COC 7 中，它是贯穿类武器攻击取得极难成功时的伤害效果，检定统一显示为极难成功。".to_owned());
    }
    if is_index || bonus {
        nodes.push("奖励骰与惩罚骰\n仅 COC 7 使用 `.rb/.rp 技能 目标值 [1-5]`。奖励骰从候选十位中取更有利结果，惩罚骰取更不利结果；COC 5/6 请使用 `.ra`。".to_owned());
    }
    if is_index || sanity {
        nodes.push("理智与 SAN\n`.sc 成功损失/失败损失` 先按当前 SAN 检定，再掷对应损失并更新人物卡。`理智`、`理智值` 与 `SAN` 互相识别；没有显式 SAN 时，初始值按 POW/意志计算。单次损失至少 5 点并通过 INT 判定后，可用 `.ti` 抽取即时疯狂症状与 1d10 轮持续时间。".to_owned());
    }
    if is_index || attributes {
        nodes.push("属性映射与生存数值\nCON=体质，SIZ=体型，DEX=敏捷，POW=意志，SAN=理智。\nCOC 7：HP=floor((CON+SIZ)/10)，MP=floor(POW/5)，初始 SAN=POW，SAN 上限=99-克苏鲁神话。\nCOC 5/6：HP=ceil((CON+SIZ)/2)，MP=POW，初始 SAN=POW×5。".to_owned());
    }
    if is_index || derived {
        nodes.push("COC 7 派生值\nDB/Build 按 STR+SIZ：2-64 为 -2/-2，65-84 为 -1/-1，85-124 为 0/0，125-164 为 1d4/+1，165-204 为 1d6/+2；之后每增加 80，DB 增加 1d6、Build 增加 1。\nMOV：STR 与 DEX 都小于 SIZ 时为 7，都大于 SIZ 时为 9，其余为 8；40/50/60/70/80 岁起依次减 1/2/3/4/5。闪避=floor(DEX/2)，母语=EDU，兴趣技能点=INT×2。".to_owned());
    }
    if is_index || growth {
        nodes.push("COC 7 成长\n`.en 技能` 掷 1d100；结果大于当前技能值，或结果不小于 96 时，技能增加 1d10，否则不变。支持已录入的自定义技能；核心属性、HP/MP/SAN、幸运、年龄、DB/Build/MOV、技能点等派生/资源值，以及信用评级与克苏鲁神话不通过本命令成长；人物卡锁定时不会修改。".to_owned());
    }
    Some(nodes)
}

pub(crate) async fn execute_for_event(
    state: &AppState,
    event: &NormalizedChatEvent,
    command: BotCommand,
) -> Result<CommandReply, String> {
    if matches!(
        command,
        BotCommand::Check { .. }
            | BotCommand::Sanity { .. }
            | BotCommand::TemporaryInsanity
            | BotCommand::SummaryInsanity
            | BotCommand::PermanentInsanity
            | BotCommand::GenerateCharacter { .. }
            | BotCommand::Background { .. }
            | BotCommand::Trait { .. }
            | BotCommand::Growth { .. }
            | BotCommand::Character { .. }
            | BotCommand::Team { .. }
            | BotCommand::Log { .. }
            | BotCommand::Clue { .. }
            | BotCommand::Draw { .. }
            | BotCommand::Bot { .. }
            | BotCommand::ReplyProfile { .. }
    ) {
        let reply_visibility = database_command_visibility(&command);
        let group_id = event
            .group_id
            .as_deref()
            .ok_or_else(|| "团务命令只能在已配置的群聊中执行".to_owned())?;
        let display_name = event
            .raw
            .pointer("/sender/card")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                event
                    .raw
                    .pointer("/sender/nickname")
                    .and_then(Value::as_str)
            })
            .or_else(|| {
                event
                    .raw
                    .pointer("/author/username")
                    .and_then(Value::as_str)
            })
            .or_else(|| event.raw.pointer("/author/name").and_then(Value::as_str))
            .unwrap_or("调查员");
        let bot_admin_granted = if matches!(
            command,
            BotCommand::Bot { .. } | BotCommand::ReplyProfile { .. }
        ) {
            bot_admin::is_bot_admin(state.repo.pool(), &event.identity)
                .await
                .map_err(command_error_message)?
        } else {
            false
        };
        let reply = state
            .repo
            .execute_campaign_command_output_with_bot_admin(
                &event.identity,
                group_id,
                display_name,
                &command,
                bot_admin_granted,
            )
            .await
            .map_err(command_error_message)?;
        let _ = state.events.send(ServerEvent {
            event: "campaign.command.completed",
            payload: json!({"group_id":group_id}),
        });
        return Ok(CommandReply {
            content: reply.content,
            visibility: reply_visibility,
            aggregate: None,
            image_asset_id: reply.image_asset_id,
        });
    }
    let executed = execute(command, &state.config.public_url)?;
    if let (Some(group_id), Some(roll)) = (event.group_id.as_deref(), executed.roll.as_ref()) {
        let display_name = event
            .raw
            .pointer("/sender/card")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                event
                    .raw
                    .pointer("/sender/nickname")
                    .and_then(Value::as_str)
            })
            .or_else(|| {
                event
                    .raw
                    .pointer("/author/username")
                    .and_then(Value::as_str)
            })
            .or_else(|| event.raw.pointer("/author/name").and_then(Value::as_str))
            .unwrap_or("调查员");
        let recorded = state
            .repo
            .record_roll_result(
                &event.identity,
                group_id,
                display_name,
                RecordedRoll {
                    expression: &roll.expression,
                    result: &roll.result,
                    visibility: executed.visibility,
                    algorithm: &roll.algorithm,
                },
            )
            .await
            .map_err(command_error_message)?;
        if recorded {
            let _ = state.events.send(ServerEvent {
                event: "roll.recorded",
                payload: json!({"group_id":group_id}),
            });
        }
    }
    Ok(CommandReply {
        content: executed.content,
        visibility: executed.visibility,
        aggregate: executed.aggregate,
        image_asset_id: None,
    })
}

fn database_command_visibility(command: &BotCommand) -> Visibility {
    match command {
        BotCommand::Team { action, arguments }
            if matches!(action.as_str(), "link" | "绑定") && arguments.trim().is_empty() =>
        {
            Visibility::Private
        }
        BotCommand::Character { action, .. }
            if matches!(
                action.as_str(),
                "export" | "导出" | "cp" | "transfer" | "传递"
            ) =>
        {
            Visibility::Private
        }
        BotCommand::Draw { hidden: true, .. } => Visibility::Private,
        BotCommand::Roll { .. }
        | BotCommand::Check { .. }
        | BotCommand::Sanity { .. }
        | BotCommand::TemporaryInsanity
        | BotCommand::SummaryInsanity
        | BotCommand::PermanentInsanity
        | BotCommand::GenerateCharacter { .. }
        | BotCommand::Background { .. }
        | BotCommand::Trait { .. }
        | BotCommand::GetBook { .. }
        | BotCommand::Growth { .. }
        | BotCommand::Character { .. }
        | BotCommand::Team { .. }
        | BotCommand::Log { .. }
        | BotCommand::Clue { .. }
        | BotCommand::Bot { .. }
        | BotCommand::ReplyProfile { .. }
        | BotCommand::Draw { hidden: false, .. }
        | BotCommand::Help { .. } => Visibility::Public,
    }
}

fn command_error_message(error: AppError) -> String {
    match error {
        AppError::NotFound => "未找到对应的数据".into(),
        AppError::Unauthenticated => "需要先登录或绑定网页账号".into(),
        AppError::Forbidden => "你没有执行该命令的权限".into(),
        AppError::Conflict(message)
        | AppError::Validation(message)
        | AppError::Upstream(message) => message,
        AppError::Internal(message) => {
            tracing::error!(error = %message, "QQ command failed");
            "服务内部错误，请稍后重试".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Config;
    use sqlx::Row;

    async fn onebot_test_state() -> Option<AppState> {
        let database_url = std::env::var("DATABASE_URL").ok()?;
        Some(
            AppState::new(Config {
                database_url,
                bind: "127.0.0.1:0".into(),
                public_url: "http://127.0.0.1".into(),
                session_secret: "onebot-state-test-session-secret-32-bytes".into(),
                master_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into(),
                static_dir: "frontend/dist".into(),
                onebot_token: "onebot-state-test-token".into(),
            })
            .await
            .expect("OneBot state test state"),
        )
    }

    #[test]
    fn hidden_roll_audit_keeps_the_roll_reason() {
        let executed = execute(
            BotCommand::Roll {
                expression: "1d6".into(),
                reason: Some("侦查".into()),
                hidden: true,
            },
            "http://127.0.0.1",
        )
        .unwrap();

        assert_eq!(executed.visibility, Visibility::KeeperOnly);
        assert!(executed.content.starts_with("侦查：1d6 = "));
        assert_eq!(executed.roll.unwrap().result["reason"], "侦查");
    }

    #[test]
    fn rd_command_reuses_generic_roll_execution_and_audit() {
        let command = parse_command(".rd 10 抽签", '.').unwrap();
        assert_eq!(command, parse_command(".r 1d10 抽签", '.').unwrap());
        let executed = execute(command, "http://127.0.0.1").unwrap();

        assert_eq!(executed.visibility, Visibility::Public);
        assert!(executed.content.starts_with("抽签：1d10 = "));
        assert!(executed.content.contains("(1d10=["));
        let audit = executed.roll.unwrap();
        assert_eq!(audit.expression, "1d10");
        assert_eq!(audit.result["reason"], "抽签");
        assert!((1..=10).contains(&audit.result["value"].as_u64().unwrap()));
        assert_eq!(audit.result["expression"], "1d10");
        assert_eq!(audit.result["terms"][0]["notation"], "1d10");
        assert_eq!(audit.algorithm, "chacha20-v1");

        assert_eq!(
            execute(parse_command(".rd100001", '.').unwrap(), "http://127.0.0.1")
                .err()
                .unwrap(),
            "dice count, faces, or nesting exceeds limits"
        );
    }

    #[tokio::test]
    async fn successful_bot_group_reply_is_recorded_and_broadcast() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let suffix = Uuid::new_v4().simple().to_string();
        let self_id = 1_000_000_000 + (Uuid::new_v4().as_u128() % 3_000_000_000) as u64;
        let group_number = 100_000_000 + (Uuid::new_v4().as_u128() % 800_000_000) as u64;
        let group_external_id = group_number.to_string();
        let connection_name = format!("夜骰测试连接-{suffix}");
        let connection_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,status,config) VALUES($1,'one_bot11','connected',$2) RETURNING id",
        )
        .bind(&connection_name)
        .bind(json!({"self_id":self_id.to_string()}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,recording_enabled,preferred_bot_id) VALUES($1,$2,'one_bot11',false,$3) RETURNING id",
        )
        .bind(format!("Bot reply group {suffix}"))
        .bind(&group_external_id)
        .bind(connection_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'active') RETURNING id",
        )
        .bind(group_id)
        .bind(format!("Bot reply campaign {suffix}"))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let mut events = state.events.subscribe();
        let (sender, mut receiver) = mpsc::channel(1);
        state.onebot.register(self_id, Uuid::new_v4(), sender).await;
        let delivery_state = state.clone();
        let delivery = tokio::spawn(deliver_onebot_group_reply(
            delivery_state,
            self_id,
            onebot_group_message(group_number, "机器人的检定回复", "unused"),
            BotGroupReplyRecord {
                connection_id: None,
                transport: TransportKind::OneBot11,
                bot_id: self_id.to_string(),
                group_id: group_external_id,
                content: "机器人的检定回复".into(),
                reply_to: Some("incoming-message-1".into()),
                upstream: Value::Null,
            },
            "test-group-reply",
        ));
        let action = receiver.recv().await.unwrap();
        assert_eq!(action.action, "send_group_msg");
        assert!(
            state
                .onebot
                .complete(OneBotResponse {
                    status: "ok".into(),
                    retcode: 0,
                    data: json!({"message_id":7788}),
                    echo: Some(action.echo),
                })
                .await
        );
        delivery.await.unwrap();

        let stored = sqlx::query(
            "SELECT sender_name,content,is_command,raw FROM chat_messages WHERE campaign_id=$1",
        )
        .bind(campaign_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(stored.get::<String, _>("sender_name"), connection_name);
        assert_eq!(stored.get::<String, _>("content"), "机器人的检定回复");
        assert!(!stored.get::<bool, _>("is_command"));
        let raw: Value = stored.get("raw");
        assert_eq!(raw["source"], "bot_reply");
        assert_eq!(raw["reply_to"], "incoming-message-1");
        let broadcast = events.recv().await.unwrap();
        assert_eq!(broadcast.event, "chat.message");
        assert_eq!(broadcast.payload["content"], "机器人的检定回复");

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

    #[test]
    fn managed_reverse_websocket_query_selects_and_validates_slots() {
        assert_eq!(
            managed_binding_request(&HashMap::new()).unwrap(),
            ManagedBindingRequest::None
        );
        assert_eq!(
            managed_binding_request(&HashMap::from([("managed".into(), "1".into())])).unwrap(),
            ManagedBindingRequest::Legacy
        );
        assert_eq!(
            managed_binding_request(&HashMap::from([
                ("managed".into(), "1".into()),
                ("slot".into(), "qq-2".into()),
            ]))
            .unwrap(),
            ManagedBindingRequest::Slot("qq-2".into())
        );
        for query in [
            HashMap::from([("slot".into(), "1".into())]),
            HashMap::from([("managed".into(), "0".into()), ("slot".into(), "1".into())]),
            HashMap::from([
                ("managed".into(), "1".into()),
                ("slot".into(), "bad slot".into()),
            ]),
            HashMap::from([("managed".into(), "1".into()), ("slot".into(), "".into())]),
        ] {
            assert!(managed_binding_request(&query).is_err(), "query={query:?}");
        }
    }

    #[test]
    fn onebot_group_events_accept_loose_prefixes_and_leading_mentions() {
        for raw_message in [
            "。ra侦查80",
            "   [CQ:at,qq=10000] 。ra侦查80",
            "[CQ:at,qq=20000][CQ:at,qq=10000]．ra侦查８０",
            "[CQ:at,qq=10000,name=夜骰] ｡ra侦查80",
        ] {
            let event: OneBotEvent = serde_json::from_value(json!({
                "time": 1_700_000_000_i64,
                "self_id": 10000,
                "post_type": "message",
                "message_type": "group",
                "message_id": 1,
                "user_id": 20000,
                "group_id": 30000,
                "raw_message": raw_message,
                "sender": {"nickname": "调查员"}
            }))
            .unwrap();
            let command = parse_command(
                onebot_command_content(event.raw_message.as_deref().unwrap(), event.self_id),
                '.',
            );
            assert_eq!(
                command,
                Some(BotCommand::Check {
                    skill: "侦查".into(),
                    target: Some(80),
                    bonus: 0,
                }),
                "raw_message={raw_message}"
            );
        }
    }

    #[test]
    fn onebot_leading_mentions_do_not_remove_intervening_text() {
        let content = " [CQ:at,qq=10000] 请先看 [CQ:at,qq=20000] 的消息，再执行 。ra侦查80";
        let command_content = onebot_command_content(content, 10000);
        assert_eq!(
            command_content,
            "请先看 [CQ:at,qq=20000] 的消息，再执行 。ra侦查80"
        );
        assert!(parse_command(command_content, '.').is_none());

        let unrelated = " [CQ:at,qq=20000] 。ra侦查80";
        assert_eq!(
            onebot_command_content(unrelated, 10000),
            unrelated.trim_start()
        );
        assert!(parse_command(onebot_command_content(unrelated, 10000), '.').is_none());
    }

    #[test]
    fn onebot_detects_mentions_with_additional_cq_parameters() {
        assert!(cq_at_mentions(
            "[CQ:at,qq=10000,name=夜骰] 。ra侦查80",
            10000
        ));
        assert!(!cq_at_mentions("[CQ:at,qq=20000] 。ra侦查80", 10000));
    }

    #[test]
    fn onebot_header_self_id_requires_a_numeric_account() {
        let mut headers = HeaderMap::new();
        assert_eq!(onebot_header_self_id(&headers).unwrap(), None);
        headers.insert("x-self-id", "123456789".parse().unwrap());
        assert_eq!(onebot_header_self_id(&headers).unwrap(), Some(123456789));
        headers.insert("x-self-id", "not-a-qq-number".parse().unwrap());
        assert!(onebot_header_self_id(&headers).is_err());
    }

    #[test]
    fn empty_onebot_token_disables_the_websocket_endpoint() {
        assert_eq!(
            validate_onebot_token("", None),
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "OneBot integration is disabled"
            ))
        );
        assert_eq!(
            validate_onebot_token("   ", Some("   ")),
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "OneBot integration is disabled"
            ))
        );
        assert_eq!(
            validate_onebot_token("configured-secret", None),
            Err((StatusCode::UNAUTHORIZED, "OneBot access token required"))
        );
        assert_eq!(
            validate_onebot_token("configured-secret", Some("configured-secret")),
            Ok(())
        );
    }

    #[test]
    fn heartbeat_and_self_messages_are_identified_before_commands() {
        let heartbeat: OneBotEvent = serde_json::from_value(json!({
            "time":1_700_000_000_i64,
            "self_id":10000,
            "post_type":"meta_event",
            "meta_event_type":"heartbeat",
            "status":{"online":true,"good":true}
        }))
        .unwrap();
        assert!(is_onebot_heartbeat(&heartbeat));
        assert_eq!(heartbeat.status["online"], true);

        let own_message: OneBotEvent = serde_json::from_value(json!({
            "time":1_700_000_001_i64,
            "self_id":10000,
            "post_type":"message",
            "message_type":"group",
            "message_id":7,
            "user_id":10000,
            "group_id":30000,
            "raw_message":".r 1d100"
        }))
        .unwrap();
        assert!(is_onebot_self_message(&own_message));
        assert!(!is_onebot_heartbeat(&own_message));
    }

    #[test]
    fn bot_admin_auth_is_exact_and_private_only() {
        let key = "a".repeat(43);
        for raw_message in [format!("auth {key}"), format!(".auth {key}")] {
            let private: OneBotEvent = serde_json::from_value(json!({
                "time":1_700_000_000_i64,
                "self_id":10000,
                "post_type":"message",
                "message_type":"private",
                "message_id":7,
                "user_id":20000,
                "raw_message":raw_message
            }))
            .unwrap();
            assert_eq!(
                private_bot_admin_auth_candidate(&private),
                Some(key.as_str())
            );

            let mut group = private.clone();
            group.message_type = Some("group".into());
            group.group_id = Some(30000);
            assert_eq!(private_bot_admin_auth_candidate(&group), None);
        }

        for content in [
            format!("auth  {key}"),
            format!(".auth {key} extra"),
            format!("AUTH {key}"),
            format!("。auth {key}"),
            format!("prefix auth {key}"),
        ] {
            assert_eq!(parse_bot_admin_auth_candidate(&content), None, "{content}");
        }
    }

    #[test]
    fn disabled_group_only_allows_status_and_recovery_commands() {
        for input in [".bot", ".bot status", ".bot on", "。bot状态", "。bot开启"] {
            assert!(command_allowed_while_group_disabled(
                &parse_command(input, '.').unwrap()
            ));
        }
        for input in [".bot off", "。bot关闭", ".r 1d100", ".st show"] {
            assert!(!command_allowed_while_group_disabled(
                &parse_command(input, '.').unwrap()
            ));
        }
    }

    #[test]
    fn command_errors_do_not_expose_internal_error_prefixes() {
        assert_eq!(
            command_error_message(AppError::Validation("本群尚未配置进行中的跑团".into())),
            "本群尚未配置进行中的跑团"
        );
        assert_eq!(
            command_error_message(AppError::Conflict("角色卡已锁定".into())),
            "角色卡已锁定"
        );
        assert_eq!(
            command_error_message(AppError::Forbidden),
            "你没有执行该命令的权限"
        );
        assert_eq!(
            command_error_message(AppError::Internal("database password leaked here".into())),
            "服务内部错误，请稍后重试"
        );
    }

    #[test]
    fn hidden_draws_character_exports_and_transfer_codes_are_private() {
        assert_eq!(
            database_command_visibility(&parse_command(".drawh 线索牌", '.').unwrap()),
            Visibility::Private
        );
        assert_eq!(
            database_command_visibility(&parse_command(".draw 线索牌", '.').unwrap()),
            Visibility::Public
        );
        assert_eq!(
            database_command_visibility(&parse_command(".deck 线索牌", '.').unwrap()),
            Visibility::Public
        );
        assert_eq!(
            database_command_visibility(&parse_command(".st export", '.').unwrap()),
            Visibility::Private
        );
        for command in [".st cp", ".st transfer", ".st 传递"] {
            assert_eq!(
                database_command_visibility(&parse_command(command, '.').unwrap()),
                Visibility::Private,
                "{command} must deliver the generated transfer code privately"
            );
        }
        for command in [
            ".st cp DKC-EXAMPLE",
            ".st transfer DKC-EXAMPLE",
            "。st传递 DKC-EXAMPLE",
        ] {
            assert_eq!(
                database_command_visibility(&parse_command(command, '.').unwrap()),
                Visibility::Private,
                "{command} must deliver the transfer receipt privately"
            );
        }
    }

    #[test]
    fn help_topics_stay_short_and_specific() {
        let public_url = "https://dice.example.test/base/";
        let draw = execute(parse_command(".help draw", '.').unwrap(), public_url).unwrap();
        assert!(draw.content.contains(".deck"));
        assert!(draw.content.contains(".drawh"));
        assert!(!draw.content.contains(".team link"));
        let unknown = execute(parse_command(".help 不存在", '.').unwrap(), public_url).unwrap();
        assert!(unknown.content.contains("可用主题"));

        let ra = execute(parse_command(".ra help", '.').unwrap(), public_url).unwrap();
        assert!(ra.content.contains(".ra/.rc"));
        assert!(ra.content.contains(".help COC规则"));

        let rd = execute(parse_command(".rd help", '.').unwrap(), public_url).unwrap();
        assert!(rd.content.contains(".rd10"));
        assert!(rd.content.contains("完全等同于 .r1d10"));
        assert!(rd.content.contains("1 到 100000"));

        let persona = execute(parse_command(".persona help", '.').unwrap(), public_url).unwrap();
        assert!(persona.content.contains(".persona list"));
        assert!(persona.content.contains(".persona use 模板名"));
        assert!(persona.content.contains("资料库 → 身份模板"));

        let rules = execute(parse_command(".helpCOC规则", '.').unwrap(), public_url).unwrap();
        assert!(rules.content.contains("CON=体质"));
        assert!(rules.content.contains("HP=floor((CON+SIZ)/10)"));
        assert!(rules.content.contains("DB/Build"));
        assert!(rules.content.contains("MOV"));
        assert!(rules.content.contains("闪避=floor(DEX/2)"));
        assert!(rules.content.contains("结果不小于 96"));
        assert!(rules
            .aggregate
            .as_ref()
            .is_some_and(|nodes| nodes.len() >= 7));

        let keyword = execute(parse_command(".help 大成功", '.').unwrap(), public_url).unwrap();
        assert!(keyword.content.contains("成功等级"));
        assert!(keyword.aggregate.is_some());

        let coc = execute(parse_command(".help coc", '.').unwrap(), public_url).unwrap();
        assert!(coc.content.contains(".coc [1-10]"));
        assert!(!coc.content.contains("奖励骰与惩罚骰"));

        let growth = execute(parse_command(".help en", '.').unwrap(), public_url).unwrap();
        assert!(growth.content.contains("信用评级"));
        assert!(growth.content.contains("骰点、旧值和新值都会记录"));

        let temporary = execute(parse_command("。ti help", '.').unwrap(), public_url).unwrap();
        assert!(temporary.content.contains("1d10"));
        assert!(temporary.content.contains("不会再次扣除 SAN"));
        let summary = execute(parse_command("。li help", '.').unwrap(), public_url).unwrap();
        assert!(summary.content.contains("1d10 小时"));
        assert!(summary.content.contains("总结疯狂"));
        let permanent = execute(parse_command("。pi help", '.').unwrap(), public_url).unwrap();
        assert!(permanent.content.contains("不删除或接管人物卡"));
    }

    #[test]
    fn getbook_is_context_free_and_uses_the_configured_public_url() {
        let public_url = "https://dice.example.test/root/";
        let card = execute(parse_command(".getbook card", '.').unwrap(), public_url).unwrap();
        assert_eq!(card.visibility, Visibility::Public);
        assert!(card.content.contains(
            "https://dice.example.test/root/downloads/DiceKeeper-COC7-Character-Sheet.xlsx"
        ));
        assert!(card.aggregate.is_some());

        for local_url in [
            "http://127.0.0.1:8080",
            "http://localhost:8080",
            "http://[::1]:8080",
            "http://0.0.0.0:8080",
            "file:///tmp/dice-keeper",
            "ftp://dice.example.test",
            "",
        ] {
            let local = execute(parse_command(".getbook card", '.').unwrap(), local_url).unwrap();
            assert!(!local.content.contains("/downloads/"));
            assert!(local.content.contains("仅本机可访问"));
            assert!(local.content.contains("命令手册"));
        }

        let make = execute(parse_command(".getbook make", '.').unwrap(), public_url).unwrap();
        assert!(make.content.contains("3d6×5"));
        assert!(make.content.contains(".st show"));
        assert!(make
            .aggregate
            .as_ref()
            .is_some_and(|nodes| nodes.len() == 4));

        let help = execute(parse_command(".getbook unknown", '.').unwrap(), public_url).unwrap();
        assert!(help.content.contains(".getbook card"));
        assert!(help.content.contains(".getbook make"));
    }

    #[tokio::test]
    async fn getbook_does_not_require_a_configured_group_or_active_campaign() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let scope_id = format!("unconfigured-group-{}", Uuid::new_v4());
        let event = NormalizedChatEvent {
            id: Uuid::now_v7(),
            external_event_id: Uuid::new_v4().to_string(),
            identity: ExternalIdentity {
                transport: TransportKind::OneBot11,
                bot_id: "10001".into(),
                scope_id: scope_id.clone(),
                external_id: "20002".into(),
            },
            group_id: Some(scope_id),
            occurred_at: Utc::now(),
            content: ".getbook card".into(),
            mentions_bot: false,
            is_command: true,
            raw: json!({"sender":{"nickname":"调查员"}}),
        };

        let reply = execute_for_event(&state, &event, parse_command(".getbook card", '.').unwrap())
            .await
            .unwrap();
        assert_eq!(reply.visibility, Visibility::Public);
        assert!(!reply.content.contains("/downloads/"));
        assert!(reply.content.contains("仅本机可访问"));
        assert!(reply.aggregate.is_some());
    }

    #[tokio::test]
    async fn temporary_insanity_is_context_free_and_notifies_live_workbenches() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let scope_id = format!("unconfigured-ti-group-{}", Uuid::new_v4());
        let event = NormalizedChatEvent {
            id: Uuid::now_v7(),
            external_event_id: Uuid::new_v4().to_string(),
            identity: ExternalIdentity {
                transport: TransportKind::OneBot11,
                bot_id: "10001".into(),
                scope_id: scope_id.clone(),
                external_id: "20002".into(),
            },
            group_id: Some(scope_id.clone()),
            occurred_at: Utc::now(),
            content: "。ti".into(),
            mentions_bot: false,
            is_command: true,
            raw: json!({"sender":{"card":"","nickname":"示例玩家"}}),
        };
        let mut events = state.events.subscribe();

        let reply = execute_for_event(&state, &event, parse_command("。ti", '.').unwrap())
            .await
            .unwrap();
        assert_eq!(reply.visibility, Visibility::Public);
        assert!(reply.content.starts_with("示例玩家的临时疯狂"));
        assert!(reply.content.contains("症状 1d10="));
        assert!(reply.content.contains("持续 1d10="));

        let notification = events.recv().await.unwrap();
        assert_eq!(notification.event, "campaign.command.completed");
        assert_eq!(notification.payload["group_id"], scope_id);

        let summary = execute_for_event(&state, &event, parse_command("。li", '.').unwrap())
            .await
            .unwrap();
        assert_eq!(summary.visibility, Visibility::Public);
        assert!(summary.content.starts_with("示例玩家的不定时疯狂"));
        assert!(summary.content.contains("小时后恢复清醒"));
        assert_eq!(
            events.recv().await.unwrap().event,
            "campaign.command.completed"
        );

        let permanent = execute_for_event(&state, &event, parse_command("。pi", '.').unwrap())
            .await
            .unwrap();
        assert_eq!(permanent.visibility, Visibility::Public);
        assert!(permanent.content.contains("进入永久性疯狂"));
        assert!(permanent.content.contains("最终结局由 KP 决定"));
        assert_eq!(
            events.recv().await.unwrap().event,
            "campaign.command.completed"
        );
    }

    #[tokio::test]
    async fn group_list_response_is_correlated_by_echo() {
        let hub = std::sync::Arc::new(OneBotHub::default());
        let (sender, mut receiver) = mpsc::channel(1);
        hub.register(10001, Uuid::nil(), sender).await;
        let request_hub = hub.clone();
        let request = tokio::spawn(async move { request_hub.request_group_list(10001).await });
        let action = receiver.recv().await.unwrap();
        assert_eq!(action.action, "get_group_list");
        assert!(action.echo.starts_with("group-sync:"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!([{"group_id":123,"group_name":"Test"}]),
                echo: Some(action.echo),
            })
            .await
        );
        assert_eq!(request.await.unwrap().unwrap()[0]["group_id"], 123);
    }

    #[tokio::test]
    async fn image_request_uses_cq_file_identifier_and_correlates_response() {
        let hub = std::sync::Arc::new(OneBotHub::default());
        let (sender, mut receiver) = mpsc::channel(1);
        hub.register(10001, Uuid::nil(), sender).await;
        let request_hub = hub.clone();
        let request =
            tokio::spawn(async move { request_hub.request_image(10001, "57177DCE.png").await });

        let action = receiver.recv().await.unwrap();
        assert_eq!(action.action, "get_image");
        assert_eq!(action.params, json!({"file":"57177DCE.png"}));
        assert!(action.echo.starts_with("chat-image:"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!({"base64":"iVBORw0KGgo="}),
                echo: Some(action.echo),
            })
            .await
        );
        assert_eq!(request.await.unwrap().unwrap()["base64"], "iVBORw0KGgo=");
    }

    #[tokio::test]
    async fn group_temporary_message_is_correlated_and_carries_both_ids() {
        let hub = std::sync::Arc::new(OneBotHub::default());
        let (sender, mut receiver) = mpsc::channel(1);
        hub.register(10001, Uuid::nil(), sender).await;
        let request_hub = hub.clone();
        let request = tokio::spawn(async move {
            request_hub
                .send_group_temporary_message(10001, 20002, 30003, "暗骰结果")
                .await
        });
        let action = receiver.recv().await.unwrap();
        assert_eq!(action.action, "send_private_msg");
        assert_eq!(action.params["group_id"], 20002);
        assert_eq!(action.params["user_id"], 30003);
        assert_eq!(
            action.params["message"],
            json!([{"type":"text","data":{"text":"暗骰结果"}}])
        );
        assert!(action.echo.starts_with("hidden-roll-private-delivery:"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!({"message_id":88}),
                echo: Some(action.echo),
            })
            .await
        );
        assert_eq!(request.await.unwrap().unwrap()["message_id"], 88);
    }

    #[tokio::test]
    async fn successful_hidden_roll_delivery_sends_only_a_safe_group_notice() {
        let hub = std::sync::Arc::new(OneBotHub::default());
        let (sender, mut receiver) = mpsc::channel(2);
        hub.register(10001, Uuid::nil(), sender).await;
        let delivery_hub = hub.clone();
        let delivery = tokio::spawn(async move {
            deliver_hidden_roll(
                delivery_hub,
                10001,
                20002,
                30003,
                "示例玩家".into(),
                "SECRET_ROLL=1".into(),
            )
            .await;
        });

        let private = receiver.recv().await.unwrap();
        assert_eq!(private.action, "send_private_msg");
        assert_eq!(private.params["group_id"], 20002);
        assert_eq!(private.params["user_id"], 30003);
        assert!(private.params.to_string().contains("SECRET_ROLL=1"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!({"message_id":89}),
                echo: Some(private.echo),
            })
            .await
        );

        let notice = receiver.recv().await.unwrap();
        assert_eq!(notice.action, "send_group_msg");
        assert_eq!(notice.params["group_id"], 20002);
        assert_eq!(
            notice.params["message"][0]["data"]["text"],
            "示例玩家进行了一次暗骰，结果已通过私聊发送。"
        );
        assert!(!serde_json::to_string(&notice)
            .unwrap()
            .contains("SECRET_ROLL=1"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!({"message_id":90}),
                echo: Some(notice.echo),
            })
            .await
        );
        delivery.await.unwrap();
    }

    #[tokio::test]
    async fn failed_hidden_roll_delivery_sends_only_the_add_friend_notice() {
        let hub = std::sync::Arc::new(OneBotHub::default());
        let (sender, mut receiver) = mpsc::channel(2);
        hub.register(10001, Uuid::nil(), sender).await;
        let delivery_hub = hub.clone();
        let delivery = tokio::spawn(async move {
            deliver_hidden_roll(
                delivery_hub,
                10001,
                20002,
                30003,
                "示例玩家".into(),
                "SECRET_ROLL=2".into(),
            )
            .await;
        });

        let private = receiver.recv().await.unwrap();
        assert!(
            hub.complete(OneBotResponse {
                status: "failed".into(),
                retcode: 1200,
                data: Value::Null,
                echo: Some(private.echo),
            })
            .await
        );

        let notice = receiver.recv().await.unwrap();
        assert_eq!(notice.action, "send_group_msg");
        assert_eq!(
            notice.params["message"][0]["data"]["text"],
            "示例玩家的暗骰结果无法私发，请先添加机器人好友后重试。"
        );
        assert!(!serde_json::to_string(&notice)
            .unwrap()
            .contains("SECRET_ROLL=2"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!({"message_id":91}),
                echo: Some(notice.echo),
            })
            .await
        );
        delivery.await.unwrap();
    }

    #[tokio::test]
    async fn timed_out_hidden_roll_delivery_uses_the_same_safe_failure_notice() {
        let hub = std::sync::Arc::new(OneBotHub {
            pending_cleanup_delay: Duration::from_millis(40),
            request_timeout: Duration::from_millis(20),
            ..OneBotHub::default()
        });
        let (sender, mut receiver) = mpsc::channel(2);
        hub.register(10001, Uuid::nil(), sender).await;
        let delivery_hub = hub.clone();
        let delivery = tokio::spawn(async move {
            deliver_hidden_roll(
                delivery_hub,
                10001,
                20002,
                30003,
                "调查员".into(),
                "SECRET_ROLL=3".into(),
            )
            .await;
        });

        let private = receiver.recv().await.unwrap();
        assert_eq!(private.action, "send_private_msg");
        let notice = receiver.recv().await.unwrap();
        assert_eq!(
            notice.params["message"][0]["data"]["text"],
            "调查员的暗骰结果无法私发，请先添加机器人好友后重试。"
        );
        assert!(!serde_json::to_string(&notice)
            .unwrap()
            .contains("SECRET_ROLL=3"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!({"message_id":92}),
                echo: Some(notice.echo),
            })
            .await
        );
        delivery.await.unwrap();
    }

    #[tokio::test]
    async fn replayed_message_ids_are_only_accepted_once_per_bot() {
        let hub = OneBotHub::default();
        assert!(hub.remember_message(10001, 77).await);
        assert!(!hub.remember_message(10001, 77).await);
        assert!(hub.remember_message(10002, 77).await);
        assert!(hub.remember_message(10001, 78).await);
    }

    #[tokio::test]
    async fn persisted_event_receipt_survives_in_memory_deduplication() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let self_id = 8_000_000_000_u64 + (Uuid::new_v4().as_u128() % 1_000_000_000) as u64;
        let event_id = format!("receipt-{}", Uuid::new_v4());
        assert!(claim_onebot_event(&state, self_id, &event_id)
            .await
            .unwrap());
        assert!(!claim_onebot_event(&state, self_id, &event_id)
            .await
            .unwrap());
        let official_bot_id = format!("official-{self_id}");
        let first_official =
            claim_transport_event(&state, "qq_official", &official_bot_id, &event_id)
                .await
                .unwrap();
        let replayed_official =
            claim_transport_event(&state, "qq_official", &official_bot_id, &event_id)
                .await
                .unwrap();
        assert!(first_official);
        assert!(!replayed_official);
        sqlx::query(
            "DELETE FROM transport_event_receipts WHERE external_event_id=$1 AND (\
               (transport_kind='one_bot11' AND bot_id=$2) OR \
               (transport_kind='qq_official' AND bot_id=$3)\
             )",
        )
        .bind(event_id)
        .bind(self_id.to_string())
        .bind(official_bot_id)
        .execute(state.repo.pool())
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn failed_action_returns_connector_message_and_wording() {
        let hub = std::sync::Arc::new(OneBotHub::default());
        let (sender, mut receiver) = mpsc::channel(1);
        hub.register(10001, Uuid::nil(), sender).await;
        let request_hub = hub.clone();
        let request = tokio::spawn(async move { request_hub.request_group_list(10001).await });
        let action = receiver.recv().await.unwrap();
        let response: OneBotResponse = serde_json::from_value(json!({
            "status":"failed",
            "retcode":1404,
            "data":null,
            "message":"unsupported action",
            "wording":"不支持的 API",
            "echo":action.echo
        }))
        .unwrap();
        assert!(hub.complete(response).await);
        let error = request.await.unwrap().unwrap_err().to_string();
        assert!(error.contains("retcode=1404"));
        assert!(error.contains("message=unsupported action"));
        assert!(error.contains("wording=不支持的 API"));
    }

    #[tokio::test]
    async fn web_group_message_uses_live_connection_and_correlates_response() {
        let hub = std::sync::Arc::new(OneBotHub::default());
        let (sender, mut receiver) = mpsc::channel(1);
        hub.register(10001, Uuid::nil(), sender).await;
        let request_hub = hub.clone();
        let request = tokio::spawn(async move {
            request_hub
                .send_group_message(10001, 20002, "来自 KP 工作台")
                .await
        });
        let action = receiver.recv().await.unwrap();
        assert_eq!(action.action, "send_group_msg");
        assert_eq!(action.params["group_id"], 20002);
        assert_eq!(
            action.params["message"],
            json!([{"type":"text","data":{"text":"来自 KP 工作台"}}])
        );
        assert!(action.echo.starts_with("web-send:"));
        assert!(
            hub.complete(OneBotResponse {
                status: "ok".into(),
                retcode: 0,
                data: json!({"message_id":88}),
                echo: Some(action.echo),
            })
            .await
        );
        assert_eq!(request.await.unwrap().unwrap()["message_id"], 88);
    }

    #[tokio::test]
    async fn cancelled_request_still_cleans_pending_echo() {
        let hub = std::sync::Arc::new(OneBotHub {
            pending_cleanup_delay: Duration::from_millis(20),
            ..OneBotHub::default()
        });
        let (sender, mut receiver) = mpsc::channel(1);
        hub.register(10001, Uuid::new_v4(), sender).await;
        let request_hub = hub.clone();
        let request = tokio::spawn(async move { request_hub.request_group_list(10001).await });
        let action = receiver.recv().await.unwrap();
        assert!(hub.pending.lock().await.contains_key(&action.echo));

        request.abort();
        let _ = request.await;
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(!hub.pending.lock().await.contains_key(&action.echo));
    }

    #[tokio::test]
    async fn onebot_handshake_only_claims_unknown_accounts_for_managed_requests() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let _managed_connection_guard = crate::state::MANAGED_CONNECTION_TEST_LOCK.lock().await;
        let suffix = Uuid::new_v4().simple().to_string();
        let known_self_id = 6_000_000_000_u64 + (Uuid::new_v4().as_u128() % 500_000_000) as u64;
        let managed_self_id = known_self_id + 500_000_000;
        let unknown_self_id = managed_self_id + 500_000_000;
        let known_connection_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) VALUES($1,'one_bot11',$2) RETURNING id",
        )
        .bind(format!("known-onebot-{suffix}"))
        .bind(json!({"self_id":known_self_id.to_string()}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let pending_connection_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) \
             VALUES($1,'one_bot11','{\"managed\":true,\"risk_acknowledged\":true}'::jsonb) RETURNING id",
        )
        .bind(format!("pending-onebot-{suffix}"))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();

        assert_eq!(
            authorize_onebot_connection(&state, known_self_id, &ManagedBindingRequest::None)
                .await
                .unwrap(),
            known_connection_id
        );
        assert!(matches!(
            authorize_onebot_connection(&state, unknown_self_id, &ManagedBindingRequest::None)
                .await,
            Err(AppError::Forbidden)
        ));
        assert_eq!(
            authorize_onebot_connection(&state, managed_self_id, &ManagedBindingRequest::Legacy)
                .await
                .unwrap(),
            pending_connection_id
        );
        let claimed_self_id: String =
            sqlx::query_scalar("SELECT config->>'self_id' FROM bot_connections WHERE id=$1")
                .bind(pending_connection_id)
                .fetch_one(state.repo.pool())
                .await
                .unwrap();
        assert_eq!(claimed_self_id, managed_self_id.to_string());
        assert_eq!(
            claim_pending_managed_connection(&state, managed_self_id)
                .await
                .unwrap(),
            Some(pending_connection_id)
        );

        sqlx::query("DELETE FROM bot_connections WHERE id IN ($1,$2)")
            .bind(known_connection_id)
            .bind(pending_connection_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn websocket_upgrade_is_not_blocked_by_managed_binding_row_lock() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let _managed_connection_guard = crate::state::MANAGED_CONNECTION_TEST_LOCK.lock().await;
        let suffix = Uuid::new_v4().simple().to_string();
        let slot = format!("upgrade-{}", &suffix[..8]);
        let self_id = 9_000_000_000_u64 + (Uuid::new_v4().as_u128() % 500_000_000) as u64;
        let connection_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) VALUES($1,'one_bot11',$2) RETURNING id",
        )
        .bind(format!("upgrade-lock-{suffix}"))
        .bind(json!({
            "managed": true,
            "managed_slot": slot,
            "risk_acknowledged": true
        }))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();

        let mut lock_transaction = state.repo.pool().begin().await.unwrap();
        sqlx::query("SELECT id FROM bot_connections WHERE id=$1 FOR UPDATE")
            .bind(connection_id)
            .fetch_one(&mut *lock_transaction)
            .await
            .unwrap();

        let app = crate::routes::router(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let url = format!(
            "ws://{address}/integrations/onebot/v11/ws?access_token={}&managed=1&slot={slot}",
            state.config.onebot_token
        );
        let mut request =
            tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url)
                .unwrap();
        request.headers_mut().insert(
            "X-Self-ID",
            http::HeaderValue::from_str(&self_id.to_string()).unwrap(),
        );
        let started = Instant::now();
        let (mut socket, response) = tokio::time::timeout(
            Duration::from_secs(1),
            tokio_tungstenite::connect_async(request),
        )
        .await
        .expect("WebSocket upgrade must finish before the database binding is released")
        .expect("OneBot WebSocket handshake");
        assert_eq!(response.status(), http::StatusCode::SWITCHING_PROTOCOLS);
        assert!(started.elapsed() < Duration::from_secs(1));

        // Let the upgraded handler reach the locked binding query before
        // releasing the row. It must not be observable as connected yet.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let status_before_release: String =
            sqlx::query_scalar("SELECT status FROM bot_connections WHERE id=$1")
                .bind(connection_id)
                .fetch_one(state.repo.pool())
                .await
                .unwrap();
        assert_ne!(status_before_release, "connected");
        lock_transaction.commit().await.unwrap();

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let status: String =
                    sqlx::query_scalar("SELECT status FROM bot_connections WHERE id=$1")
                        .bind(connection_id)
                        .fetch_one(state.repo.pool())
                        .await
                        .unwrap();
                if status == "connected" {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("managed OneBot binding should finish after the lock is released");

        let _ = futures_util::SinkExt::close(&mut socket).await;
        server.abort();
        sqlx::query("DELETE FROM bot_connections WHERE id=$1")
            .bind(connection_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn managed_slots_bind_distinct_accounts_and_reject_duplicate_accounts() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let _managed_connection_guard = crate::state::MANAGED_CONNECTION_TEST_LOCK.lock().await;
        let suffix = Uuid::new_v4().simple().to_string();
        let short_suffix = &suffix[..8];
        let slot_a = format!("test-{short_suffix}-a");
        let slot_b = format!("test-{short_suffix}-b");
        let account_a = 7_000_000_000_u64 + (Uuid::new_v4().as_u128() % 300_000_000) as u64;
        let account_b = account_a + 300_000_000;
        let replacement_account = account_b + 300_000_000;
        let connection_a: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) VALUES($1,'one_bot11',$2) RETURNING id",
        )
        .bind(format!("managed-slot-a-{suffix}"))
        .bind(json!({
            "managed": true,
            "managed_slot": slot_a,
            "risk_acknowledged": true
        }))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let connection_b: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) VALUES($1,'one_bot11',$2) RETURNING id",
        )
        .bind(format!("managed-slot-b-{suffix}"))
        .bind(json!({
            "managed": true,
            "managed_slot": slot_b,
            "risk_acknowledged": true
        }))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();

        assert_eq!(
            authorize_onebot_connection(
                &state,
                account_a,
                &ManagedBindingRequest::Slot(slot_a.clone()),
            )
            .await
            .unwrap(),
            connection_a
        );
        assert_eq!(
            authorize_onebot_connection(
                &state,
                account_b,
                &ManagedBindingRequest::Slot(slot_b.clone()),
            )
            .await
            .unwrap(),
            connection_b
        );
        assert!(matches!(
            authorize_onebot_connection(
                &state,
                account_a,
                &ManagedBindingRequest::Slot(slot_b.clone()),
            )
            .await,
            Err(AppError::Conflict(_))
        ));

        sqlx::query(
            "INSERT INTO group_candidates(connection_id,transport_kind,external_id,name,source) \
             VALUES($1,'one_bot11',$2,'old account group','onebot_api')",
        )
        .bind(connection_a)
        .bind(format!("group-{suffix}"))
        .execute(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(
            authorize_onebot_connection(
                &state,
                replacement_account,
                &ManagedBindingRequest::Slot(slot_a.clone()),
            )
            .await
            .unwrap(),
            connection_a
        );

        let rows = sqlx::query(
            "SELECT id,config->>'self_id' AS self_id, \
                    (SELECT count(*) FROM group_candidates WHERE connection_id=bot_connections.id) AS candidate_count \
             FROM bot_connections WHERE id IN ($1,$2) ORDER BY id",
        )
        .bind(connection_a)
        .bind(connection_b)
        .fetch_all(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(rows.len(), 2);
        for row in rows {
            let connection_id: Uuid = row.get("id");
            if connection_id == connection_a {
                assert_eq!(
                    row.get::<String, _>("self_id"),
                    replacement_account.to_string()
                );
                assert_eq!(row.get::<i64, _>("candidate_count"), 0);
            } else {
                assert_eq!(row.get::<String, _>("self_id"), account_b.to_string());
            }
        }

        sqlx::query("DELETE FROM bot_connections WHERE id IN ($1,$2)")
            .bind(connection_a)
            .bind(connection_b)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn legacy_managed_binding_rejects_ambiguous_pending_connections() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let _managed_connection_guard = crate::state::MANAGED_CONNECTION_TEST_LOCK.lock().await;
        let suffix = Uuid::new_v4().simple().to_string();
        let short_suffix = &suffix[..8];
        let first: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) VALUES($1,'one_bot11',$2) RETURNING id",
        )
        .bind(format!("legacy-pending-a-{suffix}"))
        .bind(json!({"managed":true,"managed_slot":format!("legacy-{short_suffix}-a")}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let second: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) VALUES($1,'one_bot11',$2) RETURNING id",
        )
        .bind(format!("legacy-pending-b-{suffix}"))
        .bind(json!({"managed":true,"managed_slot":format!("legacy-{short_suffix}-b")}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let self_id = 8_000_000_000_u64 + (Uuid::new_v4().as_u128() % 900_000_000) as u64;

        assert!(matches!(
            authorize_onebot_connection(&state, self_id, &ManagedBindingRequest::Legacy).await,
            Err(AppError::Conflict(_))
        ));
        let assigned: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM bot_connections WHERE id IN ($1,$2) \
             AND NULLIF(BTRIM(config->>'self_id'),'') IS NOT NULL",
        )
        .bind(first)
        .bind(second)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(assigned, 0);

        sqlx::query("DELETE FROM bot_connections WHERE id IN ($1,$2)")
            .bind(first)
            .bind(second)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn observed_onebot_group_is_upserted_with_event_source() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let suffix = Uuid::new_v4().simple().to_string();
        let self_id = 4_000_000_000_u64 + (Uuid::new_v4().as_u128() % 1_000_000_000) as u64;
        let group_id = 5_000_000_000_u64 + (Uuid::new_v4().as_u128() % 1_000_000_000) as u64;
        let connection_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,config) \
             VALUES($1,'one_bot11',$2) RETURNING id",
        )
        .bind(format!("observed-group-onebot-{suffix}"))
        .bind(json!({"self_id":self_id.to_string()}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();

        observe_onebot_group(&state, self_id, group_id)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE group_candidates SET metadata='{\"present\":false}'::jsonb \
             WHERE connection_id=$1 AND external_id=$2",
        )
        .bind(connection_id)
        .bind(group_id.to_string())
        .execute(state.repo.pool())
        .await
        .unwrap();
        observe_onebot_group(&state, self_id, group_id)
            .await
            .unwrap();

        let candidate = sqlx::query(
            "SELECT source,metadata,(SELECT count(*) FROM group_candidates \
             WHERE connection_id=$1 AND external_id=$2) AS candidate_count \
             FROM group_candidates WHERE connection_id=$1 AND external_id=$2",
        )
        .bind(connection_id)
        .bind(group_id.to_string())
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(candidate.get::<String, _>("source"), "onebot_event");
        assert_eq!(candidate.get::<i64, _>("candidate_count"), 1);
        assert!(candidate.get::<Value, _>("metadata")["present"]
            .as_bool()
            .unwrap());

        sqlx::query("DELETE FROM bot_connections WHERE id=$1")
            .bind(connection_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn connected_fallback_and_socket_token_control_onebot_status() {
        let Some(state) = onebot_test_state().await else {
            return;
        };
        let suffix = Uuid::new_v4().simple().to_string();
        let preferred_self_id =
            2_000_000_000_u64 + (Uuid::new_v4().as_u128() % 1_000_000_000) as u64;
        let fallback_self_id = preferred_self_id + 1_000_000_000;
        let preferred_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,status,config) \
             VALUES($1,'one_bot11','disconnected',$2) RETURNING id",
        )
        .bind(format!("offline-onebot-preferred-{suffix}"))
        .bind(json!({"self_id":preferred_self_id.to_string()}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let fallback_id: Uuid = sqlx::query_scalar(
            "INSERT INTO bot_connections(name,kind,status,config,created_at) \
             VALUES($1,'one_bot11','connected',$2,'1970-01-01 00:00:00+00') RETURNING id",
        )
        .bind(format!("online-onebot-fallback-{suffix}"))
        .bind(json!({"self_id":fallback_self_id.to_string()}))
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        let group_number = 5_000_000_000_u64 + (Uuid::new_v4().as_u128() % 1_000_000_000) as u64;
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,preferred_bot_id) \
             VALUES($1,$2,'one_bot11',$3) RETURNING id",
        )
        .bind(format!("OneBot responder test {suffix}"))
        .bind(group_number.to_string())
        .bind(preferred_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        assert!(!is_active_responder(&state, fallback_self_id, group_number).await);
        for connection_id in [preferred_id, fallback_id] {
            sqlx::query(
                "INSERT INTO group_candidates(connection_id,transport_kind,external_id,name,source) \
                 VALUES($1,'one_bot11',$2,'Responder test group','onebot_api')",
            )
            .bind(connection_id)
            .bind(group_number.to_string())
            .execute(state.repo.pool())
            .await
            .unwrap();
        }

        assert!(is_active_responder(&state, fallback_self_id, group_number).await);
        assert!(!is_active_responder(&state, preferred_self_id, group_number).await);
        sqlx::query(
            "UPDATE group_candidates SET metadata='{\"present\":false}'::jsonb \
             WHERE connection_id=$1 AND external_id=$2",
        )
        .bind(fallback_id)
        .bind(group_number.to_string())
        .execute(state.repo.pool())
        .await
        .unwrap();
        assert!(!is_active_responder(&state, fallback_self_id, group_number).await);
        sqlx::query(
            "UPDATE group_candidates SET metadata='{\"present\":true}'::jsonb \
             WHERE connection_id=$1 AND external_id=$2",
        )
        .bind(fallback_id)
        .bind(group_number.to_string())
        .execute(state.repo.pool())
        .await
        .unwrap();

        let old_token = Uuid::new_v4();
        let new_token = Uuid::new_v4();
        let (old_sender, _old_receiver) = mpsc::channel(1);
        let (new_sender, _new_receiver) = mpsc::channel(1);
        state
            .onebot
            .register(fallback_self_id, old_token, old_sender)
            .await;
        state
            .onebot
            .register(fallback_self_id, new_token, new_sender)
            .await;
        assert!(
            !state
                .onebot
                .unregister(state.repo.pool(), fallback_self_id, old_token)
                .await
        );
        let status: String = sqlx::query_scalar("SELECT status FROM bot_connections WHERE id=$1")
            .bind(fallback_id)
            .fetch_one(state.repo.pool())
            .await
            .unwrap();
        assert_eq!(status, "connected");

        let offline_heartbeat: OneBotEvent = serde_json::from_value(json!({
            "time":1_700_000_000_i64,
            "self_id":fallback_self_id,
            "post_type":"meta_event",
            "meta_event_type":"heartbeat",
            "status":{"online":false,"good":true}
        }))
        .unwrap();
        assert!(is_onebot_heartbeat(&offline_heartbeat));
        assert_eq!(offline_heartbeat.status["online"], false);
        refresh_onebot_heartbeat(&state, offline_heartbeat.self_id)
            .await
            .unwrap();
        let heartbeat_status: String =
            sqlx::query_scalar("SELECT status FROM bot_connections WHERE id=$1")
                .bind(fallback_id)
                .fetch_one(state.repo.pool())
                .await
                .unwrap();
        assert_eq!(heartbeat_status, "connected");
        assert!(
            state
                .onebot
                .unregister(state.repo.pool(), fallback_self_id, new_token)
                .await
        );
        let disconnected = sqlx::query(
            "SELECT status,last_seen_at IS NOT NULL AS has_last_seen FROM bot_connections WHERE id=$1",
        )
        .bind(fallback_id)
        .fetch_one(state.repo.pool())
        .await
        .unwrap();
        assert_eq!(disconnected.get::<String, _>("status"), "disconnected");
        assert!(disconnected.get::<bool, _>("has_last_seen"));

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM bot_connections WHERE id IN ($1,$2)")
            .bind(preferred_id)
            .bind(fallback_id)
            .execute(state.repo.pool())
            .await
            .unwrap();
    }
}
