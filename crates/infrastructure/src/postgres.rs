use async_trait::async_trait;
use dice_application::{
    AppError, CampaignSummary, CharacterSummary, ChatMessage, ChatRecordOutcome,
    ChatRecordSkipReason, Dashboard, GroupSummary, NewUser, Repository, ResourceKind, Session,
    SuggestionAction, User, UserRole,
};
use dice_domain::{
    normalize_character_values, AuditEvent, Evidence, NormalizedChatEvent, StateSuggestion,
    SuggestionStatus, TransportKind,
};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct PgRepository {
    pool: PgPool,
}

impl PgRepository {
    pub async fn connect(url: &str) -> Result<Self, AppError> {
        let pool = PgPoolOptions::new()
            .max_connections(16)
            .connect(url)
            .await
            .map_err(internal)?;
        sqlx::migrate!("../../migrations")
            .run(&pool)
            .await
            .map_err(internal)?;
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

fn internal(error: impl std::fmt::Display) -> AppError {
    AppError::Internal(error.to_string())
}
fn role_text(role: UserRole) -> &'static str {
    match role {
        UserRole::Owner => "owner",
        UserRole::Admin => "admin",
        UserRole::Keeper => "keeper",
    }
}
fn parse_role(value: &str) -> UserRole {
    match value {
        "owner" => UserRole::Owner,
        "admin" => UserRole::Admin,
        _ => UserRole::Keeper,
    }
}
fn transport_text(kind: &TransportKind) -> &'static str {
    match kind {
        TransportKind::QqOfficial => "qq_official",
        TransportKind::OneBot11 => "one_bot11",
        TransportKind::Simulator => "simulator",
    }
}

fn default_campaign_name(group_name: &str) -> String {
    const SUFFIX: &str = " 当前跑团";
    let trimmed = group_name.trim();
    let base = if trimmed.is_empty() {
        "默认"
    } else {
        trimmed
    };
    let max_base_chars = 160usize.saturating_sub(SUFFIX.chars().count());
    let mut value: String = base.chars().take(max_base_chars).collect();
    value.push_str(SUFFIX);
    value
}

fn row_user(row: &sqlx::postgres::PgRow) -> User {
    User {
        id: row.get("id"),
        username: row.get("username"),
        display_name: row.get("display_name"),
        role: parse_role(row.get::<String, _>("role").as_str()),
        created_at: row.get("created_at"),
    }
}

fn row_suggestion(row: &sqlx::postgres::PgRow) -> StateSuggestion {
    let evidence: Value = row.get("evidence");
    StateSuggestion {
        id: row.get("id"),
        campaign_id: row.get("campaign_id"),
        character_id: row.get("character_id"),
        field: row.get("field"),
        old_value: row.get("old_value"),
        new_value: row.get("new_value"),
        rationale: row.get("rationale"),
        evidence: serde_json::from_value::<Vec<Evidence>>(evidence).unwrap_or_default(),
        status: match row.get::<String, _>("status").as_str() {
            "applied" => SuggestionStatus::Applied,
            "rejected" => SuggestionStatus::Rejected,
            "reverted" => SuggestionStatus::Reverted,
            _ => SuggestionStatus::Pending,
        },
        created_by: row.get("created_by"),
        created_at: row.get("created_at"),
    }
}

async fn lock_suggestion_character(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    suggestion: &StateSuggestion,
) -> Result<Value, AppError> {
    let row =
        sqlx::query("SELECT campaign_id,locked,values FROM characters WHERE id=$1 FOR UPDATE")
            .bind(suggestion.character_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(internal)?
            .ok_or_else(|| AppError::Conflict("character no longer exists".into()))?;
    if row.get::<Uuid, _>("campaign_id") != suggestion.campaign_id {
        return Err(AppError::Conflict(
            "character no longer belongs to the suggestion campaign".into(),
        ));
    }
    if row.get::<bool, _>("locked") {
        return Err(AppError::Conflict("character is locked".into()));
    }
    Ok(row.get("values"))
}

#[async_trait]
impl Repository for PgRepository {
    async fn is_bootstrapped(&self) -> Result<bool, AppError> {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE role = 'owner'")
            .fetch_one(&self.pool)
            .await
            .map_err(internal)?;
        Ok(count > 0)
    }

    async fn create_user(&self, user: NewUser) -> Result<User, AppError> {
        let row = sqlx::query("INSERT INTO users (username, display_name, password_hash, role) VALUES ($1,$2,$3,$4::user_role) RETURNING id,username,display_name,role::text AS role,created_at")
            .bind(user.username.trim().to_lowercase()).bind(user.display_name.trim()).bind(user.password_hash).bind(role_text(user.role))
            .fetch_one(&self.pool).await.map_err(|e| if e.to_string().contains("duplicate") { AppError::Conflict("username already exists".into()) } else { internal(e) })?;
        Ok(row_user(&row))
    }

    async fn user_with_password(&self, username: &str) -> Result<(User, String), AppError> {
        let row = sqlx::query("SELECT id,username,display_name,password_hash,role::text AS role,created_at FROM users WHERE username=$1 AND NOT disabled")
            .bind(username.trim().to_lowercase()).fetch_optional(&self.pool).await.map_err(internal)?.ok_or(AppError::Unauthenticated)?;
        let hash = row.get("password_hash");
        Ok((row_user(&row), hash))
    }

    async fn create_session(&self, session: Session) -> Result<(), AppError> {
        sqlx::query("INSERT INTO sessions (id,user_id,token_hash,csrf_token,expires_at) VALUES ($1,$2,$3,$4,$5)")
            .bind(session.id).bind(session.user_id).bind(session.token_hash).bind(session.csrf_token).bind(session.expires_at)
            .execute(&self.pool).await.map_err(internal)?;
        Ok(())
    }

    async fn user_by_session_hash(&self, token_hash: &str) -> Result<User, AppError> {
        let row = sqlx::query("SELECT u.id,u.username,u.display_name,u.role::text AS role,u.created_at FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=$1 AND s.expires_at>now() AND NOT u.disabled")
            .bind(token_hash).fetch_optional(&self.pool).await.map_err(internal)?.ok_or(AppError::Unauthenticated)?;
        Ok(row_user(&row))
    }

    async fn delete_session(&self, token_hash: &str) -> Result<(), AppError> {
        sqlx::query("DELETE FROM sessions WHERE token_hash=$1")
            .bind(token_hash)
            .execute(&self.pool)
            .await
            .map_err(internal)?;
        Ok(())
    }

    async fn dashboard(&self, user: &User) -> Result<Dashboard, AppError> {
        let groups = self.list_groups(user).await?;
        let active_campaigns = self
            .list_campaigns(user)
            .await?
            .into_iter()
            .filter(|c| c.status == "active")
            .collect();
        let access = if user.role == UserRole::Keeper {
            "AND EXISTS (SELECT 1 FROM group_access ga JOIN campaigns c ON c.group_id=ga.group_id WHERE ga.user_id=$1 AND c.id=s.campaign_id)"
        } else {
            ""
        };
        let pending_sql =
            format!("SELECT count(*) FROM state_suggestions s WHERE status='pending' {access}");
        let mut pending_query = sqlx::query_scalar(&pending_sql);
        if user.role == UserRole::Keeper {
            pending_query = pending_query.bind(user.id);
        }
        let pending_suggestions: i64 = pending_query
            .fetch_one(&self.pool)
            .await
            .map_err(internal)?;
        let connected_bots: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM bot_connections WHERE enabled AND status='connected'",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(internal)?;
        let mut messages_query = if user.role == UserRole::Keeper {
            sqlx::query_scalar(
                "SELECT count(*) FROM chat_messages m JOIN campaigns c ON c.id=m.campaign_id JOIN group_access ga ON ga.group_id=c.group_id WHERE ga.user_id=$1 AND m.occurred_at >= date_trunc('day', now())",
            )
        } else {
            sqlx::query_scalar(
                "SELECT count(*) FROM chat_messages WHERE occurred_at >= date_trunc('day', now())",
            )
        };
        if user.role == UserRole::Keeper {
            messages_query = messages_query.bind(user.id);
        }
        let messages_today: i64 = messages_query
            .fetch_one(&self.pool)
            .await
            .map_err(internal)?;
        Ok(Dashboard {
            groups,
            active_campaigns,
            pending_suggestions,
            connected_bots,
            messages_today,
        })
    }

    async fn list_groups(&self, user: &User) -> Result<Vec<GroupSummary>, AppError> {
        let select = r#"SELECT
            g.id,g.name,g.external_id,g.transport_kind,g.default_rule_pack,
            g.bot_enabled,g.recording_enabled,g.ai_enabled,
            CASE WHEN g.transport_kind='qq_official' THEN NOT COALESCE((
                SELECT (bot.capabilities->>'receives_all_group_messages')::boolean
                FROM bot_connections bot
                WHERE bot.enabled AND bot.status='connected' AND bot.kind=g.transport_kind
                  AND (EXISTS(
                    SELECT 1 FROM group_candidates candidate
                    WHERE candidate.connection_id=bot.id
                      AND candidate.transport_kind=g.transport_kind
                      AND candidate.external_id=g.external_id
                      AND COALESCE((candidate.metadata->>'present')::boolean,true)
                  ) OR NOT EXISTS(
                    SELECT 1 FROM group_candidates known
                    WHERE known.transport_kind=g.transport_kind
                      AND known.external_id=g.external_id
                  ))
                ORDER BY (bot.id=g.preferred_bot_id) DESC,bot.created_at,bot.id
                LIMIT 1
            ),false) ELSE false END AS requires_bot_mention,
            campaign.id AS campaign_id,campaign.name AS campaign_name,
            COALESCE(group_profile.id,default_profile.id) AS reply_profile_id,
            COALESCE(group_profile.name,default_profile.name) AS reply_profile_name,
            (SELECT count(*) FROM campaign_members member
             WHERE member.campaign_id=campaign.id) AS member_count
            FROM groups g
            LEFT JOIN reply_profiles group_profile ON group_profile.id=g.reply_profile_id
            LEFT JOIN reply_profiles default_profile ON default_profile.is_default"#;
        let sql = if user.role == UserRole::Keeper {
            format!(
                "{select} JOIN group_access access \
                 ON access.group_id=g.id AND access.user_id=$1 \
                 LEFT JOIN campaigns campaign \
                 ON campaign.group_id=g.id AND campaign.status='active' ORDER BY g.name"
            )
        } else {
            format!(
                "{select} LEFT JOIN campaigns campaign \
                 ON campaign.group_id=g.id AND campaign.status='active' ORDER BY g.name"
            )
        };
        let mut query = sqlx::query(&sql);
        if user.role == UserRole::Keeper {
            query = query.bind(user.id);
        }
        let rows = query.fetch_all(&self.pool).await.map_err(internal)?;
        Ok(rows
            .into_iter()
            .map(|r| GroupSummary {
                id: r.get("id"),
                name: r.get("name"),
                external_id: r.get("external_id"),
                transport_kind: r.get("transport_kind"),
                rule_pack: r.get("default_rule_pack"),
                bot_enabled: r.get("bot_enabled"),
                recording_enabled: r.get("recording_enabled"),
                ai_enabled: r.get("ai_enabled"),
                requires_bot_mention: r.get("requires_bot_mention"),
                active_campaign_id: r.try_get("campaign_id").ok(),
                active_campaign_name: r.try_get("campaign_name").ok(),
                member_count: r.get("member_count"),
                reply_profile_id: r.try_get("reply_profile_id").ok(),
                reply_profile_name: r.try_get("reply_profile_name").ok(),
            })
            .collect())
    }

    async fn list_campaigns(&self, user: &User) -> Result<Vec<CampaignSummary>, AppError> {
        let sql = if user.role == UserRole::Keeper {
            "SELECT c.id,c.group_id,g.name AS group_name,g.external_id AS group_external_id,c.name,c.rule_pack,c.status::text AS status,c.secret_mode,c.started_at, \
             COALESCE(campaign_profile.id,group_profile.id,default_profile.id) AS reply_profile_id, \
             COALESCE(campaign_profile.name,group_profile.name,default_profile.name) AS reply_profile_name \
             FROM campaigns c JOIN groups g ON g.id=c.group_id \
             LEFT JOIN reply_profiles campaign_profile ON campaign_profile.id=c.reply_profile_id \
             LEFT JOIN reply_profiles group_profile ON group_profile.id=g.reply_profile_id \
             LEFT JOIN reply_profiles default_profile ON default_profile.is_default \
             JOIN group_access ga ON ga.group_id=c.group_id AND ga.user_id=$1 ORDER BY c.started_at DESC"
        } else {
            "SELECT c.id,c.group_id,g.name AS group_name,g.external_id AS group_external_id,c.name,c.rule_pack,c.status::text AS status,c.secret_mode,c.started_at, \
             COALESCE(campaign_profile.id,group_profile.id,default_profile.id) AS reply_profile_id, \
             COALESCE(campaign_profile.name,group_profile.name,default_profile.name) AS reply_profile_name \
             FROM campaigns c JOIN groups g ON g.id=c.group_id \
             LEFT JOIN reply_profiles campaign_profile ON campaign_profile.id=c.reply_profile_id \
             LEFT JOIN reply_profiles group_profile ON group_profile.id=g.reply_profile_id \
             LEFT JOIN reply_profiles default_profile ON default_profile.is_default \
             ORDER BY c.started_at DESC"
        };
        let mut query = sqlx::query(sql);
        if user.role == UserRole::Keeper {
            query = query.bind(user.id);
        }
        Ok(query
            .fetch_all(&self.pool)
            .await
            .map_err(internal)?
            .into_iter()
            .map(|r| CampaignSummary {
                id: r.get("id"),
                group_id: r.get("group_id"),
                group_name: r.get("group_name"),
                group_external_id: r.get("group_external_id"),
                name: r.get("name"),
                rule_pack: r.get("rule_pack"),
                status: r.get("status"),
                secret_mode: r.get("secret_mode"),
                started_at: r.get("started_at"),
                reply_profile_id: r.try_get("reply_profile_id").ok(),
                reply_profile_name: r.try_get("reply_profile_name").ok(),
            })
            .collect())
    }

    async fn list_characters(
        &self,
        user: &User,
        campaign_id: Uuid,
    ) -> Result<Vec<CharacterSummary>, AppError> {
        ensure_campaign_access(&self.pool, user, campaign_id).await?;
        let rows = sqlx::query(
            "SELECT c.id,c.campaign_id,c.owner_identity_id,ei.display_name AS owner_display_name, \
             ei.external_id AS owner_external_id,ei.transport_kind AS owner_transport_kind, \
             ei.bot_id AS owner_bot_id,c.name,c.locked,c.values,c.revision, \
             c.owner_identity_id IS NOT NULL AND row_number() OVER ( \
                 PARTITION BY c.owner_identity_id ORDER BY c.updated_at DESC,c.id DESC \
             )=1 AS current \
             FROM characters c \
             LEFT JOIN external_identities ei ON ei.id=c.owner_identity_id \
             WHERE c.campaign_id=$1 ORDER BY c.name",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await
        .map_err(internal)?;
        Ok(rows
            .into_iter()
            .map(|r| CharacterSummary {
                id: r.get("id"),
                campaign_id: r.get("campaign_id"),
                owner_identity_id: r.get("owner_identity_id"),
                owner_display_name: r.get("owner_display_name"),
                owner_external_id: r.get("owner_external_id"),
                owner_transport_kind: r.get("owner_transport_kind"),
                owner_bot_id: r.get("owner_bot_id"),
                name: r.get("name"),
                locked: r.get("locked"),
                current: r.get("current"),
                values: normalize_character_values(&r.get("values")),
                revision: r.get("revision"),
            })
            .collect())
    }

    async fn list_messages(
        &self,
        user: &User,
        campaign_id: Uuid,
        limit: i64,
    ) -> Result<Vec<ChatMessage>, AppError> {
        ensure_campaign_access(&self.pool, user, campaign_id).await?;
        let mut values: Vec<ChatMessage> = sqlx::query(
            "SELECT cm.id,cm.campaign_id,cm.sender_name,cm.content,cm.is_command,cm.occurred_at, \
             COALESCE((SELECT jsonb_agg(jsonb_build_object( \
               'id',media.id,'source_file',media.source_file,'content_type',media.content_type \
             ) ORDER BY media.created_at,media.id) FROM chat_message_media media \
             WHERE media.message_id=cm.id),'[]'::jsonb) AS media \
             FROM chat_messages cm WHERE cm.campaign_id=$1 \
             ORDER BY cm.occurred_at DESC LIMIT $2",
        )
        .bind(campaign_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|row| ChatMessage {
            id: row.get("id"),
            campaign_id: row.get("campaign_id"),
            sender_name: row.get("sender_name"),
            content: row.get("content"),
            is_command: row.get("is_command"),
            occurred_at: row.get("occurred_at"),
            media: serde_json::from_value(row.get("media")).unwrap_or_default(),
        })
        .collect();
        values.reverse();
        Ok(values)
    }

    async fn record_chat_event(
        &self,
        event: &NormalizedChatEvent,
    ) -> Result<ChatRecordOutcome, AppError> {
        self.record_chat_event_with_policy(event, false).await
    }

    async fn record_outbound_chat_event(
        &self,
        event: &NormalizedChatEvent,
    ) -> Result<ChatRecordOutcome, AppError> {
        self.record_chat_event_with_policy(event, true).await
    }
    async fn record_chat_event_with_policy(
        &self,
        event: &NormalizedChatEvent,
        outbound: bool,
    ) -> Result<ChatRecordOutcome, AppError> {
        let Some(group_external_id) = &event.group_id else {
            return Ok(ChatRecordOutcome::Skipped(
                ChatRecordSkipReason::NotGroupMessage,
            ));
        };
        let kind = transport_text(&event.identity.transport);
        let mut tx = self.pool.begin().await.map_err(internal)?;
        let group = sqlx::query(
            "SELECT g.id,g.name,g.default_rule_pack,g.recording_enabled, \
             (SELECT c.id FROM campaigns c WHERE c.group_id=g.id AND c.status='active') AS campaign_id \
             FROM groups g WHERE g.external_id=$1 AND g.transport_kind=$2 FOR UPDATE",
        )
            .bind(group_external_id).bind(kind).fetch_optional(&mut *tx).await.map_err(internal)?;
        let Some(group) = group else {
            tx.rollback().await.ok();
            return Ok(ChatRecordOutcome::Skipped(
                ChatRecordSkipReason::GroupNotConfigured,
            ));
        };
        let group_id: Uuid = group.get("id");
        let campaign_id: Uuid = if let Ok(existing_campaign_id) = group.try_get("campaign_id") {
            existing_campaign_id
        } else if event.is_command && !outbound {
            sqlx::query_scalar(
                "INSERT INTO campaigns(group_id,name,rule_pack,status,secret_mode) \
                 VALUES($1,$2,$3,'active',false) RETURNING id",
            )
            .bind(group_id)
            .bind(default_campaign_name(
                group.get::<String, _>("name").as_str(),
            ))
            .bind(group.get::<String, _>("default_rule_pack"))
            .fetch_one(&mut *tx)
            .await
            .map_err(internal)?
        } else {
            tx.rollback().await.ok();
            return Ok(ChatRecordOutcome::Skipped(
                ChatRecordSkipReason::NoActiveCampaign,
            ));
        };
        if !outbound && !group.get::<bool, _>("recording_enabled") && !event.is_command {
            tx.rollback().await.ok();
            return Ok(ChatRecordOutcome::Skipped(
                ChatRecordSkipReason::RecordingDisabled,
            ));
        }
        let identity_id: Uuid = sqlx::query_scalar("INSERT INTO external_identities (transport_kind,bot_id,scope_id,external_id,display_name) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (transport_kind,bot_id,scope_id,external_id) DO UPDATE SET display_name=EXCLUDED.display_name RETURNING id")
            .bind(kind).bind(&event.identity.bot_id).bind(&event.identity.scope_id).bind(&event.identity.external_id).bind(chat_event_display_name(event))
            .fetch_one(&mut *tx).await.map_err(internal)?;
        let sender_name: String =
            sqlx::query_scalar("SELECT display_name FROM external_identities WHERE id=$1")
                .bind(identity_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(internal)?;
        let inserted = sqlx::query("INSERT INTO chat_messages (id,campaign_id,external_event_id,identity_id,sender_name,content,is_command,raw,occurred_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (campaign_id,external_event_id) DO NOTHING RETURNING id")
            .bind(event.id).bind(campaign_id).bind(&event.external_event_id).bind(identity_id).bind(&sender_name).bind(&event.content).bind(event.is_command).bind(&event.raw).bind(event.occurred_at)
            .fetch_optional(&mut *tx).await.map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        Ok(match inserted {
            Some(_) => ChatRecordOutcome::Stored(ChatMessage {
                id: event.id,
                campaign_id,
                sender_name,
                content: event.content.clone(),
                is_command: event.is_command,
                occurred_at: event.occurred_at,
                media: Vec::new(),
            }),
            None => ChatRecordOutcome::Skipped(ChatRecordSkipReason::Duplicate),
        })
    }

    async fn create_suggestion(&self, suggestion: &StateSuggestion) -> Result<(), AppError> {
        let mut tx = self.pool.begin().await.map_err(internal)?;
        let values: Value = sqlx::query_scalar(
            "SELECT values FROM characters WHERE id=$1 AND campaign_id=$2 AND NOT locked FOR UPDATE",
        )
        .bind(suggestion.character_id)
        .bind(suggestion.campaign_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(internal)?
        .ok_or(AppError::NotFound)?;
        if values.get(&suggestion.field).unwrap_or(&Value::Null) != &suggestion.old_value {
            return Err(AppError::Conflict(
                "character changed before suggestion was created".into(),
            ));
        }
        let evidence_ids = suggestion
            .evidence
            .iter()
            .map(|evidence| evidence.message_id)
            .collect::<Vec<_>>();
        if evidence_ids.is_empty() {
            return Err(AppError::Validation(
                "suggestion evidence is required".into(),
            ));
        }
        let matching_evidence: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM chat_messages WHERE campaign_id=$1 AND id=ANY($2)",
        )
        .bind(suggestion.campaign_id)
        .bind(&evidence_ids)
        .fetch_one(&mut *tx)
        .await
        .map_err(internal)?;
        if matching_evidence != evidence_ids.len() as i64 {
            return Err(AppError::Validation(
                "suggestion evidence must belong to the campaign".into(),
            ));
        }
        let already_pending: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM state_suggestions WHERE character_id=$1 AND field=$2 AND status='pending')",
        )
        .bind(suggestion.character_id)
        .bind(&suggestion.field)
        .fetch_one(&mut *tx)
        .await
        .map_err(internal)?;
        if already_pending {
            return Err(AppError::Conflict(
                "a pending suggestion already exists for this field".into(),
            ));
        }
        sqlx::query("INSERT INTO state_suggestions (id,campaign_id,character_id,field,old_value,new_value,rationale,evidence,status,created_by,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9::suggestion_status,$10,$11)")
            .bind(suggestion.id).bind(suggestion.campaign_id).bind(suggestion.character_id).bind(&suggestion.field).bind(&suggestion.old_value).bind(&suggestion.new_value).bind(&suggestion.rationale).bind(serde_json::to_value(&suggestion.evidence).map_err(internal)?).bind("pending").bind(suggestion.created_by).bind(suggestion.created_at)
            .execute(&mut *tx).await.map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        Ok(())
    }

    async fn list_suggestions(
        &self,
        user: &User,
        campaign_id: Option<Uuid>,
    ) -> Result<Vec<StateSuggestion>, AppError> {
        if let Some(id) = campaign_id {
            ensure_campaign_access(&self.pool, user, id).await?;
        }
        let rows = if let Some(id) = campaign_id {
            sqlx::query("SELECT id,campaign_id,character_id,field,old_value,new_value,rationale,evidence,status::text AS status,created_by,created_at FROM state_suggestions WHERE campaign_id=$1 ORDER BY created_at DESC").bind(id).fetch_all(&self.pool).await
        } else if user.role == UserRole::Keeper {
            sqlx::query("SELECT s.id,s.campaign_id,s.character_id,s.field,s.old_value,s.new_value,s.rationale,s.evidence,s.status::text AS status,s.created_by,s.created_at FROM state_suggestions s JOIN campaigns c ON c.id=s.campaign_id JOIN group_access ga ON ga.group_id=c.group_id AND ga.user_id=$1 ORDER BY s.created_at DESC LIMIT 200").bind(user.id).fetch_all(&self.pool).await
        } else {
            sqlx::query("SELECT id,campaign_id,character_id,field,old_value,new_value,rationale,evidence,status::text AS status,created_by,created_at FROM state_suggestions ORDER BY created_at DESC LIMIT 200").fetch_all(&self.pool).await
        };
        Ok(rows.map_err(internal)?.iter().map(row_suggestion).collect())
    }

    async fn transition_suggestion(
        &self,
        user: &User,
        id: Uuid,
        action: SuggestionAction,
    ) -> Result<StateSuggestion, AppError> {
        let mut tx = self.pool.begin().await.map_err(internal)?;
        let row=sqlx::query("SELECT s.id,s.campaign_id,s.character_id,s.field,s.old_value,s.new_value,s.rationale,s.evidence,s.status::text AS status,s.created_by,s.created_at FROM state_suggestions s WHERE s.id=$1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await.map_err(internal)?.ok_or(AppError::NotFound)?;
        let mut suggestion = row_suggestion(&row);
        ensure_campaign_access(&self.pool, user, suggestion.campaign_id).await?;
        let (next, character_audit) = match (suggestion.status.clone(), action) {
            (SuggestionStatus::Pending, SuggestionAction::Apply) => {
                let values = lock_suggestion_character(&mut tx, &suggestion).await?;
                if values.get(&suggestion.field).unwrap_or(&Value::Null) != &suggestion.old_value {
                    return Err(AppError::Conflict(
                        "character changed since suggestion was created".into(),
                    ));
                }
                let updated = sqlx::query("UPDATE characters SET values=jsonb_set(values,ARRAY[$2],$3,true),revision=revision+1,updated_at=now() WHERE id=$1 AND campaign_id=$4").bind(suggestion.character_id).bind(&suggestion.field).bind(&suggestion.new_value).bind(suggestion.campaign_id).execute(&mut *tx).await.map_err(internal)?;
                if updated.rows_affected() != 1 {
                    return Err(AppError::Conflict(
                        "character no longer belongs to the suggestion campaign".into(),
                    ));
                }
                (
                    SuggestionStatus::Applied,
                    Some((
                        "character.ai_suggestion.applied",
                        json!({"field":suggestion.field,"old":suggestion.old_value,"suggestion_id":suggestion.id}),
                        json!({"field":suggestion.field,"new":suggestion.new_value,"suggestion_id":suggestion.id}),
                    )),
                )
            }
            (SuggestionStatus::Pending, SuggestionAction::Reject) => {
                (SuggestionStatus::Rejected, None)
            }
            (SuggestionStatus::Applied, SuggestionAction::Revert) => {
                let values = lock_suggestion_character(&mut tx, &suggestion).await?;
                if values.get(&suggestion.field).unwrap_or(&Value::Null) != &suggestion.new_value {
                    return Err(AppError::Conflict(
                        "character changed since suggestion was applied".into(),
                    ));
                }
                let updated = sqlx::query("UPDATE characters SET values=jsonb_set(values,ARRAY[$2],$3,true),revision=revision+1,updated_at=now() WHERE id=$1 AND campaign_id=$4").bind(suggestion.character_id).bind(&suggestion.field).bind(&suggestion.old_value).bind(suggestion.campaign_id).execute(&mut *tx).await.map_err(internal)?;
                if updated.rows_affected() != 1 {
                    return Err(AppError::Conflict(
                        "character no longer belongs to the suggestion campaign".into(),
                    ));
                }
                (
                    SuggestionStatus::Reverted,
                    Some((
                        "character.ai_suggestion.reverted",
                        json!({"field":suggestion.field,"old":suggestion.new_value,"suggestion_id":suggestion.id}),
                        json!({"field":suggestion.field,"new":suggestion.old_value,"suggestion_id":suggestion.id}),
                    )),
                )
            }
            _ => return Err(AppError::Conflict("invalid suggestion transition".into())),
        };
        let next_text = match next {
            SuggestionStatus::Applied => "applied",
            SuggestionStatus::Rejected => "rejected",
            SuggestionStatus::Reverted => "reverted",
            SuggestionStatus::Pending => "pending",
        };
        sqlx::query("UPDATE state_suggestions SET status=$2::suggestion_status,applied_by=$3,transitioned_at=now() WHERE id=$1").bind(id).bind(next_text).bind(user.id).execute(&mut *tx).await.map_err(internal)?;
        if let Some((audit_action, before, after)) = character_audit {
            sqlx::query(
                "INSERT INTO audit_events \
                 (id,actor_id,action,resource_type,resource_id,before_value,after_value,request_id) \
                 VALUES($1,$2,$3,'character',$4,$5,$6,$7)",
            )
            .bind(Uuid::now_v7())
            .bind(user.id)
            .bind(audit_action)
            .bind(suggestion.character_id)
            .bind(before)
            .bind(after)
            .bind(format!("ai-suggestion:{id}"))
            .execute(&mut *tx)
            .await
            .map_err(internal)?;
        }
        tx.commit().await.map_err(internal)?;
        suggestion.status = next;
        Ok(suggestion)
    }

    async fn append_audit(&self, event: &AuditEvent) -> Result<(), AppError> {
        sqlx::query("INSERT INTO audit_events (id,actor_id,action,resource_type,resource_id,before_value,after_value,occurred_at,request_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(event.id).bind(event.actor_id).bind(&event.action).bind(&event.resource_type).bind(event.resource_id).bind(&event.before).bind(&event.after).bind(event.occurred_at).bind(&event.request_id).execute(&self.pool).await.map_err(internal)?;
        Ok(())
    }

    async fn recent_audit(&self, user: &User, limit: i64) -> Result<Vec<AuditEvent>, AppError> {
        if user.role == UserRole::Keeper {
            return Err(AppError::Forbidden);
        }
        Ok(sqlx::query("SELECT id,actor_id,action,resource_type,resource_id,before_value,after_value,occurred_at,request_id FROM audit_events ORDER BY occurred_at DESC LIMIT $1").bind(limit.clamp(1,500)).fetch_all(&self.pool).await.map_err(internal)?.into_iter().map(|r| AuditEvent { id:r.get("id"),actor_id:r.try_get("actor_id").ok(),action:r.get("action"),resource_type:r.get("resource_type"),resource_id:r.try_get("resource_id").ok(),before:r.try_get("before_value").ok(),after:r.try_get("after_value").ok(),occurred_at:r.get("occurred_at"),request_id:r.try_get("request_id").ok() }).collect())
    }

    async fn generic_list(
        &self,
        user: &User,
        resource: ResourceKind,
        campaign_id: Option<Uuid>,
    ) -> Result<Vec<Value>, AppError> {
        if let Some(id) = campaign_id {
            ensure_campaign_access(&self.pool, user, id).await?;
        }
        if matches!(
            resource,
            ResourceKind::Connection | ResourceKind::Announcement
        ) && user.role == UserRole::Keeper
        {
            return Err(AppError::Forbidden);
        }
        if matches!(resource, ResourceKind::Connection) {
            let values = sqlx::query_scalar::<_, Value>(
                "SELECT jsonb_build_object('id',id,'name',name,'kind',kind,'enabled',enabled,'status',status,'capabilities',capabilities,'config',config,'last_seen_at',last_seen_at,'created_at',created_at) FROM bot_connections ORDER BY created_at DESC",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(internal)?;
            return Ok(values);
        }
        if matches!(resource, ResourceKind::AiProfile) {
            let values = sqlx::query_scalar::<_, Value>(
                "SELECT jsonb_build_object('id',id,'name',name,'base_url',base_url,'model',model,'temperature',temperature,'max_output_tokens',max_output_tokens,'enabled',enabled,'created_at',created_at) FROM ai_profiles ORDER BY name",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(internal)?;
            return Ok(values);
        }
        if matches!(resource, ResourceKind::Deck) {
            let deck_json = "to_jsonb(d)||jsonb_build_object('entry_count',CASE WHEN EXISTS(SELECT 1 FROM deck_entries de WHERE de.deck_id=d.id) THEN (SELECT count(*) FROM deck_entries de WHERE de.deck_id=d.id) ELSE jsonb_array_length(d.entries) END)";
            let sql = if let Some(campaign_id) = campaign_id {
                ensure_campaign_access(&self.pool, user, campaign_id).await?;
                format!(
                    "SELECT {deck_json} FROM decks d WHERE d.campaign_id IS NULL OR d.campaign_id=$1 ORDER BY d.created_at DESC"
                )
            } else if user.role == UserRole::Keeper {
                format!(
                    "SELECT {deck_json} FROM decks d LEFT JOIN campaigns c ON c.id=d.campaign_id LEFT JOIN group_access ga ON ga.group_id=c.group_id AND ga.user_id=$1 WHERE d.campaign_id IS NULL OR ga.user_id IS NOT NULL ORDER BY d.created_at DESC LIMIT 500"
                )
            } else {
                format!("SELECT {deck_json} FROM decks d ORDER BY d.created_at DESC LIMIT 500")
            };
            let mut query = sqlx::query_scalar::<_, Value>(&sql);
            if let Some(campaign_id) = campaign_id {
                query = query.bind(campaign_id);
            } else if user.role == UserRole::Keeper {
                query = query.bind(user.id);
            }
            return query.fetch_all(&self.pool).await.map_err(internal);
        }
        let (table, has_campaign) = resource_table(resource);
        let includes_global = matches!(resource, ResourceKind::Deck | ResourceKind::Knowledge);
        let sql = if has_campaign && campaign_id.is_some() {
            if includes_global {
                format!(
                    "SELECT to_jsonb(t) FROM {table} t WHERE campaign_id IS NULL OR campaign_id=$1 ORDER BY created_at DESC"
                )
            } else {
                format!(
                    "SELECT to_jsonb(t) FROM {table} t WHERE campaign_id=$1 ORDER BY created_at DESC"
                )
            }
        } else if has_campaign && user.role == UserRole::Keeper {
            if includes_global {
                format!(
                    "SELECT to_jsonb(t) FROM {table} t LEFT JOIN campaigns c ON c.id=t.campaign_id LEFT JOIN group_access ga ON ga.group_id=c.group_id AND ga.user_id=$1 WHERE t.campaign_id IS NULL OR ga.user_id IS NOT NULL ORDER BY t.created_at DESC LIMIT 500"
                )
            } else {
                format!(
                    "SELECT to_jsonb(t) FROM {table} t JOIN campaigns c ON c.id=t.campaign_id JOIN group_access ga ON ga.group_id=c.group_id WHERE ga.user_id=$1 ORDER BY t.created_at DESC LIMIT 500"
                )
            }
        } else {
            format!("SELECT to_jsonb(t) FROM {table} t ORDER BY created_at DESC LIMIT 500")
        };
        let mut query = sqlx::query_scalar::<_, Value>(&sql);
        if let Some(id) = campaign_id.filter(|_| has_campaign) {
            query = query.bind(id);
        } else if has_campaign && user.role == UserRole::Keeper {
            query = query.bind(user.id);
        }
        query.fetch_all(&self.pool).await.map_err(internal)
    }

    async fn generic_create(
        &self,
        user: &User,
        resource: ResourceKind,
        value: Value,
    ) -> Result<Value, AppError> {
        if matches!(
            resource,
            ResourceKind::AiProfile | ResourceKind::Connection | ResourceKind::Announcement
        ) && user.role == UserRole::Keeper
        {
            return Err(AppError::Forbidden);
        }
        let campaign = match value.get("campaign_id") {
            Some(Value::String(id)) => Some(
                Uuid::parse_str(id)
                    .map_err(|_| AppError::Validation("invalid campaign_id".into()))?,
            ),
            Some(Value::Null) | None => None,
            Some(_) => {
                return Err(AppError::Validation(
                    "campaign_id must be a UUID string".into(),
                ))
            }
        };
        if user.role == UserRole::Keeper
            && matches!(resource, ResourceKind::Deck | ResourceKind::Knowledge)
            && campaign.is_none()
        {
            return Err(AppError::Validation(
                "keepers must select an authorized campaign".into(),
            ));
        }
        if let Some(id) = campaign {
            ensure_campaign_access(&self.pool, user, id).await?;
        }
        let bounded_text = |field: &str, maximum: usize| {
            value
                .get(field)
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty() && text.chars().count() <= maximum)
        };
        match resource {
            ResourceKind::Clue => {
                if bounded_text("title", 200).is_none()
                    || value
                        .get("body")
                        .and_then(Value::as_str)
                        .is_some_and(|body| body.chars().count() > 10_000)
                    || !matches!(
                        value.get("visibility").and_then(Value::as_str),
                        None | Some("keeper_only" | "public")
                    )
                {
                    return Err(AppError::Validation("invalid clue".into()));
                }
            }
            ResourceKind::Npc => {
                if bounded_text("name", 200).is_none()
                    || value
                        .get("notes")
                        .and_then(Value::as_str)
                        .is_some_and(|notes| notes.chars().count() > 10_000)
                    || !matches!(
                        value.get("kind").and_then(Value::as_str),
                        None | Some("npc" | "monster")
                    )
                {
                    return Err(AppError::Validation("invalid NPC".into()));
                }
            }
            ResourceKind::Deck => {
                let entries = value.get("entries").and_then(Value::as_array);
                if bounded_text("name", 200).is_none()
                    || entries.is_some_and(|entries| {
                        entries.len() > 10_000
                            || entries.iter().any(|entry| {
                                entry.as_str().is_none_or(|text| {
                                    text.trim().is_empty() || text.chars().count() > 2_000
                                })
                            })
                    })
                    || serde_json::to_vec(value.get("entries").unwrap_or(&Value::Null))
                        .is_ok_and(|encoded| encoded.len() > 1_000_000)
                    || !matches!(
                        value.get("draw_mode").and_then(Value::as_str),
                        None | Some("with_replacement" | "without_replacement")
                    )
                {
                    return Err(AppError::Validation("invalid deck".into()));
                }
            }
            ResourceKind::Knowledge => {
                if bounded_text("title", 300).is_none()
                    || bounded_text("body_markdown", 200_000).is_none()
                {
                    return Err(AppError::Validation("invalid knowledge entry".into()));
                }
            }
            ResourceKind::Announcement => {
                if bounded_text("title", 200).is_none() || bounded_text("body", 20_000).is_none() {
                    return Err(AppError::Validation("invalid announcement".into()));
                }
            }
            ResourceKind::Connection | ResourceKind::AiProfile => {}
        }
        let row:Value=match resource {
            ResourceKind::Clue=>sqlx::query_scalar("INSERT INTO clues(campaign_id,title,body,visibility) VALUES($1,$2,$3,$4) RETURNING to_jsonb(clues)").bind(campaign.ok_or_else(||AppError::Validation("campaign_id required".into()))?).bind(value["title"].as_str().unwrap_or("未命名线索")).bind(value["body"].as_str().unwrap_or("")).bind(value["visibility"].as_str().unwrap_or("keeper_only")).fetch_one(&self.pool).await,
            ResourceKind::Npc=>sqlx::query_scalar("INSERT INTO npcs(campaign_id,name,kind,values,notes) VALUES($1,$2,$3,$4,$5) RETURNING to_jsonb(npcs)").bind(campaign.ok_or_else(||AppError::Validation("campaign_id required".into()))?).bind(value["name"].as_str().unwrap_or("未命名NPC")).bind(value["kind"].as_str().unwrap_or("npc")).bind(value.get("values").cloned().unwrap_or_else(||json!({}))).bind(value["notes"].as_str().unwrap_or("")).fetch_one(&self.pool).await,
            ResourceKind::Deck=>sqlx::query_scalar("INSERT INTO decks(campaign_id,name,entries,draw_mode) VALUES($1,$2,$3,$4) RETURNING to_jsonb(decks)").bind(campaign).bind(value["name"].as_str().unwrap_or("未命名牌堆")).bind(value.get("entries").cloned().unwrap_or_else(||json!([]))).bind(value["draw_mode"].as_str().unwrap_or("with_replacement")).fetch_one(&self.pool).await,
            ResourceKind::Knowledge=>sqlx::query_scalar("INSERT INTO knowledge_entries(campaign_id,title,aliases,body_markdown,source_label) VALUES($1,$2,$3,$4,$5) RETURNING to_jsonb(knowledge_entries)").bind(campaign).bind(value["title"].as_str().unwrap_or("未命名词条")).bind(value["aliases"].as_array().map(|a|a.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default()).bind(value["body_markdown"].as_str().unwrap_or("")).bind(value["source_label"].as_str()).fetch_one(&self.pool).await,
            ResourceKind::Announcement=>sqlx::query_scalar("INSERT INTO announcements(title,body,active) VALUES($1,$2,$3) RETURNING to_jsonb(announcements)").bind(value["title"].as_str().unwrap_or("公告")).bind(value["body"].as_str().unwrap_or("")).bind(value["active"].as_bool().unwrap_or(true)).fetch_one(&self.pool).await,
            _=>return Err(AppError::Validation("use the dedicated endpoint for this resource".into())),
        }.map_err(internal)?;
        Ok(row)
    }
}

fn chat_event_display_name(event: &NormalizedChatEvent) -> &str {
    [
        "/sender/card",
        "/sender/nickname",
        "/author/username",
        "/author/name",
    ]
    .into_iter()
    .find_map(|pointer| {
        event
            .raw
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    })
    .unwrap_or("调查员")
}

fn resource_table(kind: ResourceKind) -> (&'static str, bool) {
    match kind {
        ResourceKind::Clue => ("clues", true),
        ResourceKind::Npc => ("npcs", true),
        ResourceKind::Deck => ("decks", true),
        ResourceKind::Knowledge => ("knowledge_entries", true),
        ResourceKind::Announcement => ("announcements", false),
        ResourceKind::Connection => ("bot_connections", false),
        ResourceKind::AiProfile => ("ai_profiles", false),
    }
}

async fn ensure_campaign_access(
    pool: &PgPool,
    user: &User,
    campaign_id: Uuid,
) -> Result<(), AppError> {
    if user.role != UserRole::Keeper {
        return Ok(());
    }
    let allowed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM campaigns c JOIN group_access ga ON ga.group_id=c.group_id WHERE c.id=$1 AND ga.user_id=$2)").bind(campaign_id).bind(user.id).fetch_one(pool).await.map_err(internal)?;
    if allowed {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat_event(external_group: Option<String>, suffix: &str) -> NormalizedChatEvent {
        let scope_id = external_group
            .clone()
            .unwrap_or_else(|| format!("direct-{suffix}"));
        NormalizedChatEvent {
            id: Uuid::now_v7(),
            external_event_id: format!("message-{suffix}"),
            identity: dice_domain::ExternalIdentity {
                transport: TransportKind::OneBot11,
                bot_id: "10000".into(),
                scope_id,
                external_id: format!("user-{suffix}"),
            },
            group_id: external_group,
            occurred_at: chrono::Utc::now(),
            content: "普通群聊消息".into(),
            mentions_bot: false,
            is_command: false,
            raw: json!({"sender":{"card":"","nickname":"调查员昵称"}}),
        }
    }

    #[test]
    fn chat_sender_uses_nickname_when_group_card_is_empty() {
        let event = chat_event(Some("group".into()), "display-name");
        assert_eq!(chat_event_display_name(&event), "调查员昵称");
        let mut event = event;
        event.raw = json!({"sender":{"card":"群名片","nickname":"QQ昵称"}});
        assert_eq!(chat_event_display_name(&event), "群名片");
    }

    #[tokio::test]
    async fn chat_record_outcome_distinguishes_privacy_and_configuration_skips() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();

        let direct = chat_event(None, &format!("direct-{suffix}"));
        assert!(matches!(
            repository.record_chat_event(&direct).await.unwrap(),
            ChatRecordOutcome::Skipped(ChatRecordSkipReason::NotGroupMessage)
        ));

        let external_group = format!("record-outcome-{suffix}");
        let event = chat_event(Some(external_group.clone()), &suffix);
        assert!(matches!(
            repository.record_chat_event(&event).await.unwrap(),
            ChatRecordOutcome::Skipped(ChatRecordSkipReason::GroupNotConfigured)
        ));

        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,recording_enabled) \
             VALUES($1,$2,'one_bot11',false) RETURNING id",
        )
        .bind(format!("Record outcome {suffix}"))
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert!(matches!(
            repository.record_chat_event(&event).await.unwrap(),
            ChatRecordOutcome::Skipped(ChatRecordSkipReason::NoActiveCampaign)
        ));

        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,'Record outcome','active') \
             RETURNING id",
        )
        .bind(group_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert!(matches!(
            repository.record_chat_event(&event).await.unwrap(),
            ChatRecordOutcome::Skipped(ChatRecordSkipReason::RecordingDisabled)
        ));

        let mut bot_reply = event.clone();
        bot_reply.id = Uuid::now_v7();
        bot_reply.external_event_id = format!("bot-reply-{suffix}");
        bot_reply.identity.external_id = "10000".into();
        bot_reply.content = "这是机器人回复".into();
        bot_reply.raw = json!({"source":"bot_reply","sender":{"nickname":"夜骰"}});
        assert!(matches!(
            repository.record_outbound_chat_event(&bot_reply).await.unwrap(),
            ChatRecordOutcome::Stored(ChatMessage {
                campaign_id: stored_campaign_id,
                sender_name,
                content,
                is_command: false,
                ..
            }) if stored_campaign_id == campaign_id
                && sender_name == "夜骰"
                && content == "这是机器人回复"
        ));

        sqlx::query("UPDATE groups SET recording_enabled=true WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
        assert!(matches!(
            repository.record_chat_event(&event).await.unwrap(),
            ChatRecordOutcome::Stored(ChatMessage {
                campaign_id: stored_campaign_id,
                sender_name,
                ..
            }) if stored_campaign_id == campaign_id && sender_name == "调查员昵称"
        ));
        assert!(matches!(
            repository.record_chat_event(&event).await.unwrap(),
            ChatRecordOutcome::Skipped(ChatRecordSkipReason::Duplicate)
        ));

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn command_messages_create_an_active_campaign_for_configured_groups() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("record-command-autocampaign-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack,recording_enabled) \
             VALUES($1,$2,'one_bot11','coc6',false) RETURNING id",
        )
        .bind(format!("Auto campaign {suffix}"))
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let mut event = chat_event(Some(external_group.clone()), &suffix);
        event.id = Uuid::now_v7();
        event.external_event_id = format!("command-event-{suffix}");
        event.content = ".st力量65".into();
        event.mentions_bot = true;
        event.is_command = true;

        assert!(matches!(
            repository.record_chat_event(&event).await.unwrap(),
            ChatRecordOutcome::Stored(_)
        ));
        let active_campaigns: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM campaigns WHERE group_id=$1 AND status='active'",
        )
        .bind(group_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(active_campaigns, 1);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn character_summaries_include_bound_external_identity_details() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) \
             VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind(format!("Character identity {suffix}"))
        .bind(format!("character-identity-{suffix}"))
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'planned') RETURNING id",
        )
        .bind(group_id)
        .bind(format!("Character identity {suffix}"))
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let identity_id: Uuid = sqlx::query_scalar(
            "INSERT INTO external_identities(transport_kind,bot_id,scope_id,external_id,display_name) \
             VALUES('one_bot11',$1,$2,$3,$4) RETURNING id",
        )
        .bind(format!("bot-{suffix}"))
        .bind(format!("group-{suffix}"))
        .bind(format!("qq-{suffix}"))
        .bind("调查员 QQ 名称")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let bound_character_id: Uuid = sqlx::query_scalar(
            "INSERT INTO characters(campaign_id,owner_identity_id,name,values) \
             VALUES($1,$2,$3,'{}'::jsonb) RETURNING id",
        )
        .bind(campaign_id)
        .bind(identity_id)
        .bind(format!("已绑定-{suffix}"))
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let unbound_character_id: Uuid = sqlx::query_scalar(
            "INSERT INTO characters(campaign_id,name,values) \
             VALUES($1,$2,'{}'::jsonb) RETURNING id",
        )
        .bind(campaign_id)
        .bind(format!("未绑定-{suffix}"))
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let user = User {
            id: Uuid::new_v4(),
            username: "test-owner".into(),
            display_name: "Test owner".into(),
            role: UserRole::Owner,
            created_at: chrono::Utc::now(),
        };

        let characters = repository
            .list_characters(&user, campaign_id)
            .await
            .unwrap();
        let bound = characters
            .iter()
            .find(|character| character.id == bound_character_id)
            .unwrap();
        let expected_external_id = format!("qq-{suffix}");
        let expected_bot_id = format!("bot-{suffix}");
        assert_eq!(bound.owner_identity_id, Some(identity_id));
        assert_eq!(bound.owner_display_name.as_deref(), Some("调查员 QQ 名称"));
        assert_eq!(
            bound.owner_external_id.as_deref(),
            Some(expected_external_id.as_str())
        );
        assert_eq!(bound.owner_transport_kind.as_deref(), Some("one_bot11"));
        assert_eq!(
            bound.owner_bot_id.as_deref(),
            Some(expected_bot_id.as_str())
        );
        assert!(bound.current);

        let unbound = characters
            .iter()
            .find(|character| character.id == unbound_character_id)
            .unwrap();
        assert!(unbound.owner_identity_id.is_none());
        assert!(unbound.owner_display_name.is_none());
        assert!(unbound.owner_external_id.is_none());
        assert!(unbound.owner_transport_kind.is_none());
        assert!(unbound.owner_bot_id.is_none());
        assert!(!unbound.current);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM external_identities WHERE id=$1")
            .bind(identity_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn reply_template_defaults_cover_every_result_slot() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let rows: Vec<(String, String, bool)> = sqlx::query_as(
            "SELECT event_kind,success_level,is_default FROM reply_templates \
             WHERE is_default ORDER BY event_kind,success_level",
        )
        .fetch_all(repository.pool())
        .await
        .unwrap();
        let slots = rows
            .iter()
            .map(|(event, level, _)| format!("{event}:{level}"))
            .collect::<std::collections::BTreeSet<_>>();
        let expected = [
            "coc_check:critical",
            "coc_check:extreme",
            "coc_check:hard",
            "coc_check:regular",
            "coc_check:failure",
            "coc_check:fumble",
            "san_check:critical",
            "san_check:success",
            "san_check:failure",
            "san_check:fumble",
            "growth_check:success",
            "growth_check:failure",
            "character_rename:renamed",
            "hidden_roll:private_result",
            "hidden_roll:delivered",
            "hidden_roll:delivery_failed",
            "hidden_roll:official_notice",
            "temporary_insanity:triggered",
            "temporary_insanity:avoided",
            "insanity_realtime:symptom_1",
            "insanity_realtime:symptom_2",
            "insanity_realtime:symptom_3",
            "insanity_realtime:symptom_4",
            "insanity_realtime:symptom_5",
            "insanity_realtime:symptom_6",
            "insanity_realtime:symptom_7",
            "insanity_realtime:symptom_8",
            "insanity_realtime:symptom_9",
            "insanity_realtime:symptom_10",
            "insanity_summary:symptom_1",
            "insanity_summary:symptom_2",
            "insanity_summary:symptom_3",
            "insanity_summary:symptom_4",
            "insanity_summary:symptom_5",
            "insanity_summary:symptom_6",
            "insanity_summary:symptom_7",
            "insanity_summary:symptom_8",
            "insanity_summary:symptom_9",
            "insanity_summary:symptom_10",
            "permanent_insanity:permanent",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(rows.len(), expected.len());
        assert_eq!(slots, expected);
        assert!(rows.iter().all(|(_, _, is_default)| *is_default));
        let avoided: String = sqlx::query_scalar(
            "SELECT template_text FROM reply_templates \
             WHERE event_kind='temporary_insanity' AND success_level='avoided' AND is_default",
        )
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert!(avoided.contains("傻人有傻福也是一种好事"));
    }
}
