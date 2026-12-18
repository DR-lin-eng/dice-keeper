use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    QqOfficial,
    OneBot11,
    Simulator,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct ExternalIdentity {
    pub transport: TransportKind,
    pub bot_id: String,
    pub scope_id: String,
    pub external_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedChatEvent {
    pub id: Uuid,
    pub external_event_id: String,
    pub identity: ExternalIdentity,
    pub group_id: Option<String>,
    pub occurred_at: DateTime<Utc>,
    pub content: String,
    pub mentions_bot: bool,
    pub is_command: bool,
    pub raw: Value,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    KeeperOnly,
    Private,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollRecord {
    pub id: Uuid,
    pub campaign_id: Uuid,
    pub actor_id: Option<Uuid>,
    pub expression: String,
    pub result: Value,
    pub visibility: Visibility,
    pub algorithm: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    pub message_id: Uuid,
    pub excerpt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionStatus {
    Pending,
    Applied,
    Rejected,
    Reverted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateSuggestion {
    pub id: Uuid,
    pub campaign_id: Uuid,
    pub character_id: Uuid,
    pub field: String,
    pub old_value: Value,
    pub new_value: Value,
    pub rationale: String,
    pub evidence: Vec<Evidence>,
    pub status: SuggestionStatus,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: Uuid,
    pub actor_id: Option<Uuid>,
    pub action: String,
    pub resource_type: String,
    pub resource_id: Option<Uuid>,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub occurred_at: DateTime<Utc>,
    pub request_id: Option<String>,
}
