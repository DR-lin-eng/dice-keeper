use async_trait::async_trait;
use chrono::{DateTime, Utc};
use dice_domain::{AuditEvent, NormalizedChatEvent, StateSuggestion, TransportKind};
use futures_util::Stream;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::pin::Pin;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("not found")]
    NotFound,
    #[error("authentication required")]
    Unauthenticated,
    #[error("not authorized")]
    Forbidden,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("validation failed: {0}")]
    Validation(String),
    #[error("upstream unavailable: {0}")]
    Upstream(String),
    #[error("internal error: {0}")]
    Internal(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    Owner,
    Admin,
    Keeper,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: UserRole,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewUser {
    pub username: String,
    pub display_name: String,
    pub role: UserRole,
    pub password_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub user_id: Uuid,
    pub token_hash: String,
    pub csrf_token: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupSummary {
    pub id: Uuid,
    pub name: String,
    pub external_id: String,
    pub transport_kind: String,
    pub rule_pack: String,
    pub bot_enabled: bool,
    pub recording_enabled: bool,
    pub ai_enabled: bool,
    pub requires_bot_mention: bool,
    pub active_campaign_id: Option<Uuid>,
    pub active_campaign_name: Option<String>,
    pub member_count: i64,
    #[serde(default)]
    pub reply_profile_id: Option<Uuid>,
    #[serde(default)]
    pub reply_profile_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CampaignSummary {
    pub id: Uuid,
    pub group_id: Uuid,
    pub group_name: String,
    pub group_external_id: String,
    pub name: String,
    pub rule_pack: String,
    pub status: String,
    pub secret_mode: bool,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub reply_profile_id: Option<Uuid>,
    #[serde(default)]
    pub reply_profile_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterSummary {
    pub id: Uuid,
    pub campaign_id: Uuid,
    pub owner_identity_id: Option<Uuid>,
    #[serde(default)]
    pub owner_display_name: Option<String>,
    #[serde(default)]
    pub owner_external_id: Option<String>,
    #[serde(default)]
    pub owner_transport_kind: Option<String>,
    #[serde(default)]
    pub owner_bot_id: Option<String>,
    pub name: String,
    pub locked: bool,
    pub current: bool,
    pub values: Value,
    pub revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessageMedia {
    pub id: Uuid,
    pub source_file: String,
    pub content_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: Uuid,
    pub campaign_id: Uuid,
    pub sender_name: String,
    pub content: String,
    pub is_command: bool,
    pub occurred_at: DateTime<Utc>,
    #[serde(default)]
    pub media: Vec<ChatMessageMedia>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatRecordSkipReason {
    NotGroupMessage,
    GroupNotConfigured,
    NoActiveCampaign,
    RecordingDisabled,
    Duplicate,
}

impl ChatRecordSkipReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotGroupMessage => "not_group_message",
            Self::GroupNotConfigured => "group_not_configured",
            Self::NoActiveCampaign => "no_active_campaign",
            Self::RecordingDisabled => "recording_disabled",
            Self::Duplicate => "duplicate",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum ChatRecordOutcome {
    Stored(ChatMessage),
    Skipped(ChatRecordSkipReason),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dashboard {
    pub groups: Vec<GroupSummary>,
    pub active_campaigns: Vec<CampaignSummary>,
    pub pending_suggestions: i64,
    pub connected_bots: i64,
    pub messages_today: i64,
}

#[async_trait]
pub trait Repository: Send + Sync {
    async fn is_bootstrapped(&self) -> Result<bool, AppError>;
    async fn create_user(&self, user: NewUser) -> Result<User, AppError>;
    async fn user_with_password(&self, username: &str) -> Result<(User, String), AppError>;
    async fn create_session(&self, session: Session) -> Result<(), AppError>;
    async fn user_by_session_hash(&self, token_hash: &str) -> Result<User, AppError>;
    async fn delete_session(&self, token_hash: &str) -> Result<(), AppError>;
    async fn dashboard(&self, user: &User) -> Result<Dashboard, AppError>;
    async fn list_groups(&self, user: &User) -> Result<Vec<GroupSummary>, AppError>;
    async fn list_campaigns(&self, user: &User) -> Result<Vec<CampaignSummary>, AppError>;
    async fn list_characters(
        &self,
        user: &User,
        campaign_id: Uuid,
    ) -> Result<Vec<CharacterSummary>, AppError>;
    async fn list_messages(
        &self,
        user: &User,
        campaign_id: Uuid,
        limit: i64,
    ) -> Result<Vec<ChatMessage>, AppError>;
    async fn record_chat_event(
        &self,
        event: &NormalizedChatEvent,
    ) -> Result<ChatRecordOutcome, AppError>;
    async fn record_outbound_chat_event(
        &self,
        event: &NormalizedChatEvent,
    ) -> Result<ChatRecordOutcome, AppError>;
    async fn record_chat_event_with_policy(
        &self,
        event: &NormalizedChatEvent,
        outbound: bool,
    ) -> Result<ChatRecordOutcome, AppError>;
    async fn create_suggestion(&self, suggestion: &StateSuggestion) -> Result<(), AppError>;
    async fn list_suggestions(
        &self,
        user: &User,
        campaign_id: Option<Uuid>,
    ) -> Result<Vec<StateSuggestion>, AppError>;
    async fn transition_suggestion(
        &self,
        user: &User,
        id: Uuid,
        action: SuggestionAction,
    ) -> Result<StateSuggestion, AppError>;
    async fn append_audit(&self, event: &AuditEvent) -> Result<(), AppError>;
    async fn recent_audit(&self, user: &User, limit: i64) -> Result<Vec<AuditEvent>, AppError>;
    async fn generic_list(
        &self,
        user: &User,
        resource: ResourceKind,
        campaign_id: Option<Uuid>,
    ) -> Result<Vec<Value>, AppError>;
    async fn generic_create(
        &self,
        user: &User,
        resource: ResourceKind,
        value: Value,
    ) -> Result<Value, AppError>;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionAction {
    Apply,
    Reject,
    Revert,
}

#[derive(Debug, Clone, Copy)]
pub enum ResourceKind {
    Clue,
    Npc,
    Deck,
    Knowledge,
    Announcement,
    Connection,
    AiProfile,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportCapabilities {
    pub receives_all_group_messages: bool,
    pub direct_messages: bool,
    pub edit_group_card: bool,
    pub mention_everyone: bool,
    pub requires_bot_mention: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundMessage {
    pub group_id: Option<String>,
    pub recipient_id: Option<String>,
    pub reply_to: Option<String>,
    pub content: String,
}

#[async_trait]
pub trait ChatTransport: Send + Sync {
    fn kind(&self) -> TransportKind;
    fn capabilities(&self) -> TransportCapabilities;
    async fn send(&self, message: OutboundMessage) -> Result<String, AppError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiContext {
    pub campaign_id: Uuid,
    pub question: String,
    pub messages: Vec<ChatMessage>,
    pub characters: Vec<CharacterSummary>,
    pub clues: Vec<Value>,
    pub knowledge: Vec<Value>,
}

pub struct AiProfile {
    pub id: Uuid,
    pub name: String,
    pub base_url: String,
    pub api_key: SecretString,
    pub model: String,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub timeout_seconds: u64,
    pub monthly_token_budget: Option<u64>,
    pub system_prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiSuggestionCandidate {
    pub character_id: Uuid,
    pub field: String,
    pub new_value: Value,
    pub rationale: String,
    #[serde(default)]
    pub message_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiAnalysis {
    pub answer: String,
    #[serde(default)]
    pub suggestions: Vec<AiSuggestionCandidate>,
}

pub type AiStream = Pin<Box<dyn Stream<Item = Result<String, AppError>> + Send>>;

#[async_trait]
pub trait AiProvider: Send + Sync {
    async fn stream_keeper_answer(
        &self,
        profile: &AiProfile,
        context: AiContext,
    ) -> Result<AiStream, AppError>;

    async fn analyze_state_changes(
        &self,
        profile: &AiProfile,
        context: AiContext,
    ) -> Result<AiAnalysis, AppError>;
}

pub fn choose_transport<'a>(
    preferred_kind: Option<TransportKind>,
    transports: &'a [&'a dyn ChatTransport],
) -> Option<&'a dyn ChatTransport> {
    preferred_kind
        .and_then(|kind| transports.iter().copied().find(|t| t.kind() == kind))
        .or_else(|| transports.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Stub(TransportKind);
    #[async_trait]
    impl ChatTransport for Stub {
        fn kind(&self) -> TransportKind {
            self.0.clone()
        }
        fn capabilities(&self) -> TransportCapabilities {
            TransportCapabilities {
                receives_all_group_messages: true,
                direct_messages: true,
                edit_group_card: false,
                mention_everyone: false,
                requires_bot_mention: false,
            }
        }
        async fn send(&self, _: OutboundMessage) -> Result<String, AppError> {
            Ok("ok".into())
        }
    }

    #[test]
    fn prefers_requested_transport_and_falls_back() {
        let official = Stub(TransportKind::QqOfficial);
        let onebot = Stub(TransportKind::OneBot11);
        let transports: [&dyn ChatTransport; 2] = [&official, &onebot];
        assert_eq!(
            choose_transport(Some(TransportKind::OneBot11), &transports)
                .unwrap()
                .kind(),
            TransportKind::OneBot11
        );
        assert_eq!(
            choose_transport(Some(TransportKind::Simulator), &transports)
                .unwrap()
                .kind(),
            TransportKind::QqOfficial
        );
    }

    #[test]
    fn character_summary_deserializes_legacy_payload_without_owner_details() {
        let summary: CharacterSummary = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(),
            "campaign_id": Uuid::nil(),
            "owner_identity_id": null,
            "name": "旧人物卡",
            "locked": false,
            "current": false,
            "values": {},
            "revision": 1
        }))
        .unwrap();

        assert!(summary.owner_display_name.is_none());
        assert!(summary.owner_external_id.is_none());
        assert!(summary.owner_transport_kind.is_none());
        assert!(summary.owner_bot_id.is_none());
    }
}
