use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use dice_application::AppError;
use dice_domain::{
    canonical_character_field, character_field_value, generate_character, growth_check,
    normalize_character_field_key, normalize_character_values, roll_check, roll_coc7_bonus,
    roll_summary_insanity, roll_temporary_insanity, sanity_check, BotCommand, BuiltinRulePack,
    ExternalIdentity, RulePack, SummaryInsanityRoll, TemporaryInsanityRoll, TransportKind,
    Visibility,
};
use rand_chacha::{rand_core::SeedableRng, ChaCha20Rng};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::{postgres::PgRow, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::{
    draw_deck_entry,
    reply_templates::{
        random_template_index, render_character_rename_reply_template, render_check_reply_template,
        render_growth_check_reply_template, render_insanity_bout_reply_template,
        render_permanent_insanity_reply_template, render_san_check_reply_template,
        render_temporary_insanity_reply_template, success_level_key, CharacterRenameReplyValues,
        CheckReplyValues, GrowthCheckReplyValues, InsanityBoutReplyValues, SanCheckReplyValues,
        TemporaryInsanityReplyValues,
    },
    PgRepository,
};

const MAX_REPLY_CHARS: usize = 1_500;
const MAX_CHARACTER_FIELDS: usize = 128;

struct CampaignContext {
    group_id: Uuid,
    campaign_id: Uuid,
    campaign_name: String,
    rule_pack: BuiltinRulePack,
    identity_id: Uuid,
    display_name: String,
    actor_user_id: Option<Uuid>,
    is_member: bool,
    is_keeper: bool,
    recording_enabled: bool,
    reply_profile_id: Uuid,
}

struct GroupBotContext {
    group_id: Uuid,
    actor_user_id: Option<Uuid>,
    identity_id: Uuid,
    is_keeper: bool,
    enabled: bool,
    current_reply_profile_id: Uuid,
    current_reply_profile_name: String,
    active_campaign_id: Option<Uuid>,
}

struct CharacterRecord {
    id: Uuid,
    owner_identity_id: Uuid,
    name: String,
    locked: bool,
    values: Value,
}

pub struct RecordedRoll<'a> {
    pub expression: &'a str,
    pub result: &'a Value,
    pub visibility: Visibility,
    pub algorithm: &'a str,
}

#[derive(Debug, Clone)]
pub struct CampaignCommandOutput {
    pub content: String,
    pub image_asset_id: Option<Uuid>,
}

impl CampaignCommandOutput {
    fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            image_asset_id: None,
        }
    }
}

struct SelectedReplyTemplate {
    template_text: String,
    image_asset_id: Option<Uuid>,
}

struct InsanityBoutOutput<'a> {
    event_kind: &'a str,
    profile_id: Uuid,
    name: &'a str,
    symptom_roll: u8,
    symptom_title: &'a str,
    symptom_english_title: &'a str,
    symptom_description: &'a str,
    duration: u8,
    duration_unit: &'a str,
    secondary_table: Option<dice_domain::TemporaryInsanitySubtableKind>,
    secondary_roll: Option<u8>,
    secondary_symptom: Option<dice_domain::SecondaryInsanitySymptom>,
    fallback: String,
}

// Prefer enabled custom text. Built-in examples are a deterministic fallback
// so every result slot still has a useful reply when a pool is empty.
const REPLY_TEMPLATE_SELECTION_SQL: &str =
    "SELECT template_text,image_asset_id FROM reply_templates \
     WHERE profile_id=$1 AND event_kind=$2 AND success_level=$3 AND enabled \
       AND (NOT is_default OR NOT EXISTS (\
         SELECT 1 FROM reply_templates custom \
         WHERE custom.profile_id=reply_templates.profile_id \
           AND custom.event_kind=reply_templates.event_kind \
           AND custom.success_level=reply_templates.success_level \
           AND custom.enabled AND NOT custom.is_default\
       )) \
     ORDER BY position,created_at,id";

fn choose_reply_template(rows: &[PgRow], rng: &mut ChaCha20Rng) -> Option<SelectedReplyTemplate> {
    let row = rows.get(random_template_index(rows.len(), rng)?)?;
    Some(SelectedReplyTemplate {
        template_text: row.get("template_text"),
        image_asset_id: row
            .try_get::<Option<Uuid>, _>("image_asset_id")
            .unwrap_or(None),
    })
}

impl PgRepository {
    pub async fn execute_campaign_command(
        &self,
        identity: &ExternalIdentity,
        group_external_id: &str,
        display_name: &str,
        command: &BotCommand,
    ) -> Result<String, AppError> {
        Ok(self
            .execute_campaign_command_output(identity, group_external_id, display_name, command)
            .await?
            .content)
    }

    pub async fn execute_campaign_command_output(
        &self,
        identity: &ExternalIdentity,
        group_external_id: &str,
        display_name: &str,
        command: &BotCommand,
    ) -> Result<CampaignCommandOutput, AppError> {
        self.execute_campaign_command_output_with_bot_admin(
            identity,
            group_external_id,
            display_name,
            command,
            false,
        )
        .await
    }

    pub async fn execute_campaign_command_output_with_bot_admin(
        &self,
        identity: &ExternalIdentity,
        group_external_id: &str,
        display_name: &str,
        command: &BotCommand,
        bot_admin_granted: bool,
    ) -> Result<CampaignCommandOutput, AppError> {
        if !is_campaign_command(command) {
            return Err(AppError::Validation("该命令不属于团务数据库命令".into()));
        }
        if identity.scope_id != group_external_id {
            return Err(AppError::Validation("消息身份与群作用域不一致".into()));
        }
        if let BotCommand::Bot { action, arguments } = command {
            return execute_group_bot_command(
                self,
                identity,
                group_external_id,
                normalized_display_name(display_name),
                action,
                arguments,
                bot_admin_granted,
            )
            .await
            .map(CampaignCommandOutput::text);
        }
        if let BotCommand::ReplyProfile { action, arguments } = command {
            return execute_group_reply_profile_command(
                self,
                identity,
                group_external_id,
                normalized_display_name(display_name),
                action,
                arguments,
                bot_admin_granted,
            )
            .await
            .map(CampaignCommandOutput::text);
        }

        if let BotCommand::Check {
            skill,
            target: Some(target),
            bonus,
        } = command
        {
            let has_active_campaign: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM groups g JOIN campaigns c ON c.group_id=g.id AND c.status='active' \
                 WHERE g.external_id=$1 AND g.transport_kind=$2)",
            )
            .bind(group_external_id)
            .bind(transport_text(&identity.transport))
            .fetch_one(self.pool())
            .await
            .map_err(internal)?;
            if !has_active_campaign {
                return context_free_check(
                    self,
                    identity,
                    group_external_id,
                    normalized_display_name(display_name),
                    skill,
                    *target,
                    *bonus,
                )
                .await;
            }
        }

        if matches!(
            command,
            BotCommand::TemporaryInsanity
                | BotCommand::SummaryInsanity
                | BotCommand::PermanentInsanity
        ) {
            let has_active_campaign: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM groups g JOIN campaigns c ON c.group_id=g.id AND c.status='active' \
                 WHERE g.external_id=$1 AND g.transport_kind=$2)",
            )
            .bind(group_external_id)
            .bind(transport_text(&identity.transport))
            .fetch_one(self.pool())
            .await
            .map_err(internal)?;
            if !has_active_campaign {
                return Ok(context_free_insanity(
                    normalized_display_name(display_name),
                    command,
                ));
            }
        }

        let mut tx = self.pool().begin().await.map_err(internal)?;
        let context = resolve_context(
            &mut tx,
            identity,
            group_external_id,
            normalized_display_name(display_name),
        )
        .await?;
        let mut output = match command {
            BotCommand::Check {
                skill,
                target,
                bonus,
            } => check_command(&mut tx, &context, skill, *target, *bonus).await?,
            BotCommand::Sanity {
                success_loss,
                failure_loss,
            } => sanity_command(&mut tx, &context, success_loss, failure_loss).await?,
            BotCommand::TemporaryInsanity => temporary_insanity_command(&mut tx, &context).await?,
            BotCommand::SummaryInsanity => summary_insanity_command(&mut tx, &context).await?,
            BotCommand::PermanentInsanity => permanent_insanity_command(&mut tx, &context).await?,
            BotCommand::GenerateCharacter { count } => CampaignCommandOutput::text(
                generate_character_command(&mut tx, &context, *count).await?,
            ),
            BotCommand::Background { count } => {
                library_deck_command(&mut tx, &context, "COC7 人物背景", *count, false).await?
            }
            BotCommand::Trait { count } => {
                library_deck_command(&mut tx, &context, "COC7 非官方特质", *count, true).await?
            }
            BotCommand::Growth { skills } => growth_command(&mut tx, &context, skills).await?,
            BotCommand::Character { action, arguments }
                if matches!(action.as_str(), "rename" | "改名") =>
            {
                rename_character(&mut tx, &context, arguments).await?
            }
            BotCommand::Character { action, arguments } => CampaignCommandOutput::text(
                character_command(&mut tx, &context, action, arguments).await?,
            ),
            BotCommand::Team { action, arguments } => CampaignCommandOutput::text(
                team_command(&mut tx, &context, action, arguments).await?,
            ),
            BotCommand::Log { action, arguments } => CampaignCommandOutput::text(
                log_command(&mut tx, &context, action, arguments).await?,
            ),
            BotCommand::Clue { action, arguments } => CampaignCommandOutput::text(
                clue_command(&mut tx, &context, action, arguments).await?,
            ),
            BotCommand::Draw { deck, .. } => {
                let draw = draw_command(&mut tx, &context, deck).await?;
                CampaignCommandOutput {
                    content: draw.content,
                    image_asset_id: draw.image_asset_id,
                }
            }
            BotCommand::Bot { .. } => unreachable!("bot command handled before campaign context"),
            BotCommand::ReplyProfile { .. } => {
                unreachable!("reply profile command handled before campaign context")
            }
            _ => unreachable!("campaign command checked above"),
        };
        tx.commit().await.map_err(internal)?;
        output.content = truncate_chars(&output.content, MAX_REPLY_CHARS);
        Ok(output)
    }

    pub async fn record_roll_result(
        &self,
        identity: &ExternalIdentity,
        group_external_id: &str,
        display_name: &str,
        roll: RecordedRoll<'_>,
    ) -> Result<bool, AppError> {
        if identity.scope_id != group_external_id {
            return Err(AppError::Validation("消息身份与群作用域不一致".into()));
        }
        let mut tx = self.pool().begin().await.map_err(internal)?;
        let configured: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM groups g JOIN campaigns c ON c.group_id=g.id AND c.status='active' \
             WHERE g.external_id=$1 AND g.transport_kind=$2)",
        )
        .bind(group_external_id)
        .bind(transport_text(&identity.transport))
        .fetch_one(&mut *tx)
        .await
        .map_err(internal)?;
        if !configured {
            tx.rollback().await.ok();
            return Ok(false);
        }
        let context = resolve_context(
            &mut tx,
            identity,
            group_external_id,
            normalized_display_name(display_name),
        )
        .await?;
        insert_roll_record(
            &mut tx,
            &context,
            roll.expression,
            roll.result,
            roll.visibility,
            roll.algorithm,
        )
        .await?;
        tx.commit().await.map_err(internal)?;
        Ok(true)
    }
}

fn is_campaign_command(command: &BotCommand) -> bool {
    matches!(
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
    )
}

fn context_free_insanity(display_name: &str, command: &BotCommand) -> CampaignCommandOutput {
    let mut rng = ChaCha20Rng::from_entropy();
    match command {
        BotCommand::TemporaryInsanity => {
            let result = roll_temporary_insanity(&mut rng);
            CampaignCommandOutput::text(format_temporary_insanity_reply(display_name, &result))
        }
        BotCommand::SummaryInsanity => {
            let result = roll_summary_insanity(&mut rng);
            CampaignCommandOutput::text(format_summary_insanity_reply(display_name, &result))
        }
        BotCommand::PermanentInsanity => {
            CampaignCommandOutput::text(format_permanent_insanity_reply(display_name))
        }
        _ => CampaignCommandOutput::text("不是疯狂抽取命令"),
    }
}

async fn temporary_insanity_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
) -> Result<CampaignCommandOutput, AppError> {
    let character = owned_character(tx, context, None).await?;
    let name = character
        .as_ref()
        .map(|character| character.name.as_str())
        .unwrap_or(&context.display_name);
    let mut rng = ChaCha20Rng::from_entropy();
    let result = roll_temporary_insanity(&mut rng);
    let secondary = result.secondary_symptom.map(|symptom| {
        json!({
            "table": result.secondary_table.map(|table| table.key()),
            "table_title": result.secondary_table.map(|table| table.title()),
            "roll": symptom.roll,
            "title": symptom.title,
            "english_title": symptom.english_title,
            "description": symptom.description,
        })
    });
    let result_json = json!({
        "symptom_roll": result.symptom_roll,
        "symptom_title": result.symptom.title,
        "title": result.symptom.title,
        "duration_rounds": result.duration_rounds,
        "symptom_description": result.symptom.description,
        "description": result.symptom.description,
        "secondary_table": result.secondary_table.map(|table| table.key()),
        "secondary_roll": result.secondary_roll,
        "secondary": secondary,
    });
    let expression = if result.secondary_table.is_some() {
        format!(
            "{}-temporary-insanity:1d10+1d100+1d10",
            context.rule_pack.id()
        )
    } else {
        format!("{}-temporary-insanity:1d10+1d10", context.rule_pack.id())
    };
    insert_roll_record(
        tx,
        context,
        &expression,
        &result_json,
        Visibility::Public,
        "chacha20-temporary-insanity-v2",
    )
    .await?;
    let fallback = format_temporary_insanity_reply(name, &result);
    render_insanity_bout_output(
        tx,
        &mut rng,
        InsanityBoutOutput {
            event_kind: "insanity_realtime",
            profile_id: context.reply_profile_id,
            name,
            symptom_roll: result.symptom_roll,
            symptom_title: result.symptom.title,
            symptom_english_title: "",
            symptom_description: result.symptom.description,
            duration: result.duration_rounds,
            duration_unit: "轮",
            secondary_table: result.secondary_table,
            secondary_roll: result.secondary_roll,
            secondary_symptom: result.secondary_symptom,
            fallback,
        },
    )
    .await
}

async fn summary_insanity_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
) -> Result<CampaignCommandOutput, AppError> {
    let character = owned_character(tx, context, None).await?;
    let name = character
        .as_ref()
        .map(|character| character.name.as_str())
        .unwrap_or(&context.display_name);
    let mut rng = ChaCha20Rng::from_entropy();
    let result = roll_summary_insanity(&mut rng);
    let secondary = secondary_insanity_json(result.secondary_table, result.secondary_symptom);
    let result_json = json!({
        "symptom_roll": result.symptom_roll,
        "symptom_title": result.symptom.title,
        "symptom_english_title": result.symptom.english_title,
        "symptom_description": result.symptom.description,
        "title": result.symptom.title,
        "duration_hours": result.duration_hours,
        "duration": result.duration_hours,
        "duration_unit": "小时",
        "secondary_table": result.secondary_table.map(|table| table.key()),
        "secondary_roll": result.secondary_roll,
        "secondary": secondary,
    });
    let expression = if result.secondary_table.is_some() {
        format!(
            "{}-summary-insanity:1d10+1d100+1d10",
            context.rule_pack.id()
        )
    } else {
        format!("{}-summary-insanity:1d10+1d10", context.rule_pack.id())
    };
    insert_roll_record(
        tx,
        context,
        &expression,
        &result_json,
        Visibility::Public,
        "chacha20-summary-insanity-v1",
    )
    .await?;
    let fallback = format_summary_insanity_reply(name, &result);
    render_insanity_bout_output(
        tx,
        &mut rng,
        InsanityBoutOutput {
            event_kind: "insanity_summary",
            profile_id: context.reply_profile_id,
            name,
            symptom_roll: result.symptom_roll,
            symptom_title: result.symptom.title,
            symptom_english_title: result.symptom.english_title,
            symptom_description: result.symptom.description,
            duration: result.duration_hours,
            duration_unit: "小时",
            secondary_table: result.secondary_table,
            secondary_roll: result.secondary_roll,
            secondary_symptom: result.secondary_symptom,
            fallback,
        },
    )
    .await
}

async fn permanent_insanity_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
) -> Result<CampaignCommandOutput, AppError> {
    let character = owned_character(tx, context, None).await?;
    let name = character
        .as_ref()
        .map(|character| character.name.as_str())
        .unwrap_or(&context.display_name);
    let result_json = json!({
        "status": "permanent_insanity",
        "san_change": "由 KP 按规则处理",
    });
    insert_roll_record(
        tx,
        context,
        &format!("{}-permanent-insanity", context.rule_pack.id()),
        &result_json,
        Visibility::Public,
        "rule-permanent-insanity-v1",
    )
    .await?;
    let templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
        .bind(context.reply_profile_id)
        .bind("permanent_insanity")
        .bind("permanent")
        .fetch_all(&mut **tx)
        .await
        .map_err(internal)?;
    let mut rng = ChaCha20Rng::from_entropy();
    if let Some(template) = choose_reply_template(&templates, &mut rng) {
        return Ok(CampaignCommandOutput {
            content: render_permanent_insanity_reply_template(&template.template_text, name)?,
            image_asset_id: template.image_asset_id,
        });
    }
    Ok(CampaignCommandOutput::text(
        format_permanent_insanity_reply(name),
    ))
}

async fn render_insanity_bout_output(
    tx: &mut Transaction<'_, Postgres>,
    rng: &mut ChaCha20Rng,
    output: InsanityBoutOutput<'_>,
) -> Result<CampaignCommandOutput, AppError> {
    let slot = format!("symptom_{}", output.symptom_roll);
    let templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
        .bind(output.profile_id)
        .bind(output.event_kind)
        .bind(&slot)
        .fetch_all(&mut **tx)
        .await
        .map_err(internal)?;
    let Some(template) = choose_reply_template(&templates, rng) else {
        return Ok(CampaignCommandOutput::text(output.fallback));
    };
    let secondary_detail =
        format_secondary_insanity_detail(output.secondary_table, output.secondary_symptom);
    let (secondary_table_text, secondary_title, secondary_english_title, secondary_description) =
        output.secondary_symptom.map_or(("", "", "", ""), |detail| {
            (
                output
                    .secondary_table
                    .map(|table| table.title())
                    .unwrap_or(""),
                detail.title,
                detail.english_title,
                detail.description,
            )
        });
    Ok(CampaignCommandOutput {
        content: render_insanity_bout_reply_template(
            output.event_kind,
            &template.template_text,
            &InsanityBoutReplyValues {
                name: output.name,
                symptom_roll: output.symptom_roll,
                symptom_title: output.symptom_title,
                symptom_english_title: output.symptom_english_title,
                symptom_description: output.symptom_description,
                duration: output.duration,
                duration_unit: output.duration_unit,
                secondary_detail: &secondary_detail,
                secondary_table: secondary_table_text,
                secondary_roll: output.secondary_roll,
                secondary_title,
                secondary_english_title,
                secondary_description,
            },
        )?,
        image_asset_id: template.image_asset_id,
    })
}

fn secondary_insanity_json(
    table: Option<dice_domain::TemporaryInsanitySubtableKind>,
    symptom: Option<dice_domain::SecondaryInsanitySymptom>,
) -> Value {
    symptom.map_or(Value::Null, |detail| {
        json!({
            "table": table.map(|table| table.key()),
            "table_title": table.map(|table| table.title()),
            "roll": detail.roll,
            "title": detail.title,
            "english_title": detail.english_title,
            "description": detail.description,
        })
    })
}

fn format_secondary_insanity_detail(
    table: Option<dice_domain::TemporaryInsanitySubtableKind>,
    symptom: Option<dice_domain::SecondaryInsanitySymptom>,
) -> String {
    match (table, symptom) {
        (Some(table), Some(detail)) => format!(
            "\n{}：1d100={} 【{}（{}）】{}",
            table.title(),
            detail.roll,
            detail.title,
            detail.english_title,
            detail.description
        ),
        _ => String::new(),
    }
}

fn format_summary_insanity_reply(name: &str, result: &SummaryInsanityRoll) -> String {
    format!(
        "{name}的不定时疯狂：症状 1d10={} 【{}（{}）】{}{}\n调查员将在 1d10={} 小时后恢复清醒。",
        result.symptom_roll,
        result.symptom.title,
        result.symptom.english_title,
        result.symptom.description,
        format_secondary_insanity_detail(result.secondary_table, result.secondary_symptom),
        result.duration_hours,
    )
}

fn format_permanent_insanity_reply(name: &str) -> String {
    format!(
        "{name}的 SAN 已降至 0，进入永久性疯狂。按照 COC 规则，该角色不再由玩家操纵，最终结局由 KP 决定。"
    )
}

fn format_temporary_insanity_reply(name: &str, result: &TemporaryInsanityRoll) -> String {
    let mut lines = vec![format!(
        "{name}的临时疯狂：症状 1d10={}\n【{}】{}",
        result.symptom_roll, result.symptom.title, result.symptom.description,
    )];
    if let (Some(table), Some(detail)) = (result.secondary_table, result.secondary_symptom) {
        lines.push(format!(
            "{}：1d100={}\n【{}（{}）】{}",
            table.title(),
            detail.roll,
            detail.title,
            detail.english_title,
            detail.description,
        ));
    }
    lines.push(format!(
        "这一发作会持续 1d10={} 轮。",
        result.duration_rounds
    ));
    lines.join("\n")
}

async fn context_free_check(
    repository: &PgRepository,
    identity: &ExternalIdentity,
    group_external_id: &str,
    display_name: &str,
    skill: &str,
    target: u8,
    bonus: i8,
) -> Result<CampaignCommandOutput, AppError> {
    validate_name(skill, "检定技能", 64)?;
    validate_check_target(target)?;
    let rule_pack_id = sqlx::query_scalar::<_, String>(
        "SELECT default_rule_pack FROM groups WHERE external_id=$1 AND transport_kind=$2",
    )
    .bind(group_external_id)
    .bind(transport_text(&identity.transport))
    .fetch_optional(repository.pool())
    .await
    .map_err(internal)?
    .unwrap_or_else(|| "coc7".into());
    let rule_pack = BuiltinRulePack::from_id(&rule_pack_id)
        .ok_or_else(|| AppError::Validation(format!("不支持的规则包：{rule_pack_id}")))?;
    if bonus != 0 && !rule_pack.supports_bonus_dice() {
        return Err(AppError::Validation(format!(
            "{}不支持奖励骰或惩罚骰；请使用普通 .ra 检定",
            rule_pack.display_name()
        )));
    }
    let mut rng = ChaCha20Rng::from_entropy();
    let result = if bonus == 0 {
        roll_check(rule_pack, target, &mut rng)
    } else {
        roll_coc7_bonus(target, bonus, &mut rng)
    };
    let dice = if bonus > 0 {
        format!("（{bonus} 个奖励骰）")
    } else if bonus < 0 {
        format!("（{} 个惩罚骰）", bonus.unsigned_abs())
    } else {
        String::new()
    };
    let level = success_level_text(result.level);
    let profile_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT COALESCE(g.reply_profile_id,default_profile.id) \
         FROM groups g CROSS JOIN reply_profiles default_profile \
         WHERE default_profile.is_default AND g.external_id=$1 AND g.transport_kind=$2",
    )
    .bind(group_external_id)
    .bind(transport_text(&identity.transport))
    .fetch_optional(repository.pool())
    .await
    .map_err(internal)?
    .unwrap_or_else(Uuid::nil);
    let templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
        .bind(profile_id)
        .bind("coc_check")
        .bind(success_level_key(result.level))
        .fetch_all(repository.pool())
        .await
        .map_err(internal)?;
    let (content, image_asset_id) =
        if let Some(template) = choose_reply_template(&templates, &mut rng) {
            let rendered = render_check_reply_template(
                &template.template_text,
                &CheckReplyValues {
                    name: display_name,
                    skill,
                    expression: "1d100",
                    roll: result.roll,
                    target: result.target,
                    level,
                    dice: &dice,
                    rule_pack: rule_pack.display_name(),
                },
            )?;
            (rendered, template.image_asset_id)
        } else {
            (
                format!(
                    "{display_name} 的 {skill} 检定{dice}：{}/{}, {level}",
                    result.roll, result.target
                ),
                None,
            )
        };
    Ok(CampaignCommandOutput {
        content: format!("{content}（未开启跑团，使用 {}）", rule_pack.display_name()),
        image_asset_id,
    })
}

async fn execute_group_bot_command(
    repository: &PgRepository,
    identity: &ExternalIdentity,
    group_external_id: &str,
    display_name: &str,
    action: &str,
    arguments: &str,
    bot_admin_granted: bool,
) -> Result<String, AppError> {
    let mut tx = repository.pool().begin().await.map_err(internal)?;
    let context = load_group_bot_context(
        &mut tx,
        identity,
        group_external_id,
        display_name,
        bot_admin_granted,
    )
    .await?;
    let reply = bot_command(&mut tx, &context, action, arguments).await?;
    tx.commit().await.map_err(internal)?;
    Ok(truncate_chars(&reply, MAX_REPLY_CHARS))
}

async fn execute_group_reply_profile_command(
    repository: &PgRepository,
    identity: &ExternalIdentity,
    group_external_id: &str,
    display_name: &str,
    action: &str,
    arguments: &str,
    bot_admin_granted: bool,
) -> Result<String, AppError> {
    let mut tx = repository.pool().begin().await.map_err(internal)?;
    let context = load_group_bot_context(
        &mut tx,
        identity,
        group_external_id,
        display_name,
        bot_admin_granted,
    )
    .await?;
    let reply = reply_profile_command(&mut tx, &context, action, arguments).await?;
    tx.commit().await.map_err(internal)?;
    Ok(truncate_chars(&reply, MAX_REPLY_CHARS))
}

async fn load_group_bot_context(
    tx: &mut Transaction<'_, Postgres>,
    identity: &ExternalIdentity,
    group_external_id: &str,
    display_name: &str,
    bot_admin_granted: bool,
) -> Result<GroupBotContext, AppError> {
    let group = sqlx::query(
        "SELECT g.id,g.bot_enabled, \
                COALESCE(active_campaign.reply_profile_id,g.reply_profile_id,default_profile.id) AS current_reply_profile_id, \
                COALESCE(current_profile.name,default_profile.name) AS current_reply_profile_name, \
                active_campaign.id AS active_campaign_id \
         FROM groups g CROSS JOIN reply_profiles default_profile \
         LEFT JOIN campaigns active_campaign ON active_campaign.group_id=g.id AND active_campaign.status='active' \
         LEFT JOIN reply_profiles current_profile ON current_profile.id=COALESCE(active_campaign.reply_profile_id,g.reply_profile_id) \
         WHERE default_profile.is_default AND g.external_id=$1 AND g.transport_kind=$2 FOR UPDATE OF g",
    )
    .bind(group_external_id)
    .bind(transport_text(&identity.transport))
    .fetch_optional(&mut **tx)
    .await
    .map_err(internal)?
    .ok_or_else(|| {
        AppError::Validation("本群尚未同步到网页，请先在「群与机器人」中同步或添加".into())
    })?;
    let group_id: Uuid = group.get("id");
    let current: bool = group.get("bot_enabled");
    let current_reply_profile_id: Uuid = group.get("current_reply_profile_id");
    let current_reply_profile_name: String = group.get("current_reply_profile_name");
    let active_campaign_id: Option<Uuid> = group.try_get("active_campaign_id").ok();
    let identity_row = sqlx::query(
        "INSERT INTO external_identities \
         (transport_kind,bot_id,scope_id,external_id,display_name) VALUES ($1,$2,$3,$4,$5) \
         ON CONFLICT (transport_kind,bot_id,scope_id,external_id) DO UPDATE SET \
         display_name=CASE WHEN EXCLUDED.display_name='' THEN external_identities.display_name ELSE EXCLUDED.display_name END \
         RETURNING id,linked_user_id",
    )
    .bind(transport_text(&identity.transport))
    .bind(&identity.bot_id)
    .bind(&identity.scope_id)
    .bind(&identity.external_id)
    .bind(display_name)
    .fetch_one(&mut **tx)
    .await
    .map_err(internal)?;
    let identity_id: Uuid = identity_row.get("id");
    let actor_user_id: Option<Uuid> = identity_row.try_get("linked_user_id").ok();
    let campaign_keeper: bool = sqlx::query_scalar(
        "WITH RECURSIVE edges(a,b) AS ( \
           SELECT source_identity_id,consumed_by FROM identity_link_codes WHERE consumed_by IS NOT NULL \
           UNION ALL SELECT consumed_by,source_identity_id FROM identity_link_codes WHERE consumed_by IS NOT NULL \
         ), linked(id) AS (SELECT $2::uuid UNION SELECT edges.b FROM edges JOIN linked ON edges.a=linked.id) \
         SELECT EXISTS(SELECT 1 FROM campaign_members cm JOIN campaigns c ON c.id=cm.campaign_id \
         WHERE c.group_id=$1 AND c.status='active' AND cm.identity_id IN (SELECT id FROM linked) AND cm.role='keeper')",
    )
    .bind(group_id)
    .bind(identity_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(internal)?;
    let linked_keeper = if let Some(user_id) = actor_user_id {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM users u WHERE u.id=$1 AND NOT u.disabled AND \
             (u.role IN ('owner','admin') OR EXISTS(SELECT 1 FROM group_access ga \
             WHERE ga.user_id=u.id AND ga.group_id=$2 AND ga.access_role='keeper')))",
        )
        .bind(user_id)
        .bind(group_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(internal)?
    } else {
        false
    };
    Ok(GroupBotContext {
        group_id,
        actor_user_id,
        identity_id,
        is_keeper: campaign_keeper || linked_keeper || bot_admin_granted,
        enabled: current,
        current_reply_profile_id,
        current_reply_profile_name,
        active_campaign_id,
    })
}

async fn resolve_context(
    tx: &mut Transaction<'_, Postgres>,
    identity: &ExternalIdentity,
    group_external_id: &str,
    display_name: &str,
) -> Result<CampaignContext, AppError> {
    let row = sqlx::query(
        "SELECT g.id AS group_id,g.name AS group_name,g.default_rule_pack,g.recording_enabled, \
                c.id AS campaign_id,c.name AS campaign_name,c.rule_pack, \
                COALESCE(c.reply_profile_id,g.reply_profile_id,default_profile.id) AS reply_profile_id \
         FROM groups g CROSS JOIN reply_profiles default_profile \
              LEFT JOIN campaigns c ON c.group_id=g.id AND c.status='active' \
         WHERE default_profile.is_default AND g.external_id=$1 AND g.transport_kind=$2 FOR UPDATE OF g",
    )
    .bind(group_external_id)
    .bind(transport_text(&identity.transport))
    .fetch_optional(&mut **tx)
    .await
    .map_err(internal)?
    .ok_or_else(|| AppError::Validation("本群尚未配置进行中的跑团".into()))?;
    let group_id: Uuid = row.get("group_id");
    let group_name: String = row.get("group_name");
    let mut campaign_name: String = row
        .try_get("campaign_name")
        .unwrap_or_else(|_| default_campaign_name(&group_name));
    let rule_pack_id: String = row
        .try_get("rule_pack")
        .unwrap_or_else(|_| row.get("default_rule_pack"));
    let reply_profile_id: Uuid = row.try_get("reply_profile_id").map_err(internal)?;
    let campaign_id: Uuid = if let Ok(existing_campaign_id) = row.try_get("campaign_id") {
        existing_campaign_id
    } else {
        campaign_name = default_campaign_name(&group_name);
        sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,rule_pack,status,secret_mode) \
             VALUES($1,$2,$3,'active',false) RETURNING id",
        )
        .bind(group_id)
        .bind(&campaign_name)
        .bind(&rule_pack_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(internal)?
    };

    let identity_row = sqlx::query(
        "INSERT INTO external_identities \
         (transport_kind,bot_id,scope_id,external_id,display_name) VALUES ($1,$2,$3,$4,$5) \
         ON CONFLICT (transport_kind,bot_id,scope_id,external_id) DO UPDATE SET \
         display_name=CASE WHEN EXCLUDED.display_name='' THEN external_identities.display_name ELSE EXCLUDED.display_name END \
         RETURNING id,linked_user_id",
    )
    .bind(transport_text(&identity.transport))
    .bind(&identity.bot_id)
    .bind(&identity.scope_id)
    .bind(&identity.external_id)
    .bind(display_name)
    .fetch_one(&mut **tx)
    .await
    .map_err(internal)?;
    let identity_id: Uuid = identity_row.get("id");
    let actor_user_id: Option<Uuid> = identity_row.try_get("linked_user_id").ok();

    let membership = sqlx::query(
        "WITH RECURSIVE edges(a,b) AS ( \
           SELECT source_identity_id,consumed_by FROM identity_link_codes WHERE consumed_by IS NOT NULL \
           UNION ALL SELECT consumed_by,source_identity_id FROM identity_link_codes WHERE consumed_by IS NOT NULL \
         ), linked(id) AS (SELECT $2::uuid UNION SELECT edges.b FROM edges JOIN linked ON edges.a=linked.id) \
         SELECT EXISTS(SELECT 1 FROM campaign_members cm WHERE cm.campaign_id=$1 AND cm.identity_id IN (SELECT id FROM linked)) AS is_member, \
         EXISTS(SELECT 1 FROM campaign_members cm WHERE cm.campaign_id=$1 AND cm.identity_id IN (SELECT id FROM linked) AND cm.role='keeper') AS campaign_keeper",
    )
    .bind(campaign_id)
    .bind(identity_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(internal)?;
    let is_member: bool = membership.get("is_member");
    let campaign_keeper: bool = membership.get("campaign_keeper");
    let linked_keeper = if let Some(user_id) = actor_user_id {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM users u WHERE u.id=$1 AND NOT u.disabled AND \
             (u.role IN ('owner','admin') OR EXISTS(SELECT 1 FROM group_access ga WHERE ga.user_id=u.id AND ga.group_id=$2)))",
        )
        .bind(user_id)
        .bind(group_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(internal)?
    } else {
        false
    };

    let rule_pack = BuiltinRulePack::from_id(&rule_pack_id)
        .ok_or_else(|| AppError::Validation(format!("不支持的规则包：{rule_pack_id}")))?;

    Ok(CampaignContext {
        group_id,
        campaign_id,
        campaign_name,
        rule_pack,
        identity_id,
        display_name: default_character_name(display_name),
        actor_user_id,
        is_member,
        is_keeper: campaign_keeper || linked_keeper,
        recording_enabled: row.get("recording_enabled"),
        reply_profile_id,
    })
}

async fn check_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    skill: &str,
    explicit_target: Option<u8>,
    bonus: i8,
) -> Result<CampaignCommandOutput, AppError> {
    validate_name(skill, "检定技能", 64)?;
    if bonus != 0 && !context.rule_pack.supports_bonus_dice() {
        return Err(AppError::Validation(format!(
            "{}不支持奖励骰或惩罚骰；请使用普通 .ra 检定",
            context.rule_pack.display_name()
        )));
    }
    let (target, character_name) = if let Some(target) = explicit_target {
        validate_check_target(target)?;
        (target, None)
    } else {
        let character = owned_character(tx, context, None).await?.ok_or_else(|| {
            AppError::Validation(format!(
                "未提供目标值，也没有绑定角色卡；请使用 .ra {skill} 目标值"
            ))
        })?;
        let target =
            character_numeric_or_derived_field(&character.values, skill, context.rule_pack)
                .ok_or_else(|| {
                    AppError::Validation(format!(
                        "角色卡 {} 中没有可用于检定的数值属性 {skill}",
                        character.name
                    ))
                })?;
        (target, Some(character.name))
    };
    let mut rng = ChaCha20Rng::from_entropy();
    let result = if bonus == 0 {
        roll_check(context.rule_pack, target, &mut rng)
    } else {
        roll_coc7_bonus(target, bonus, &mut rng)
    };
    let result_json = serde_json::to_value(&result).map_err(internal)?;
    let expression = format!(
        "{}-check:{skill}:{target}:bonus={bonus}",
        context.rule_pack.id()
    );
    let algorithm = format!("chacha20-{}-check-v1", context.rule_pack.id());
    insert_roll_record(
        tx,
        context,
        &expression,
        &result_json,
        Visibility::Public,
        &algorithm,
    )
    .await?;
    let name = character_name.as_deref().unwrap_or(&context.display_name);
    let dice = if bonus > 0 {
        format!("（{bonus} 个奖励骰）")
    } else if bonus < 0 {
        format!("（{} 个惩罚骰）", bonus.unsigned_abs())
    } else {
        String::new()
    };
    let level = success_level_text(result.level);
    let templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
        .bind(context.reply_profile_id)
        .bind("coc_check")
        .bind(success_level_key(result.level))
        .fetch_all(&mut **tx)
        .await
        .map_err(internal)?;
    if let Some(template) = choose_reply_template(&templates, &mut rng) {
        return Ok(CampaignCommandOutput {
            content: render_check_reply_template(
                &template.template_text,
                &CheckReplyValues {
                    name,
                    skill,
                    expression: "1d100",
                    roll: result.roll,
                    target,
                    level,
                    dice: &dice,
                    rule_pack: context.rule_pack.display_name(),
                },
            )?,
            image_asset_id: template.image_asset_id,
        });
    }
    Ok(CampaignCommandOutput::text(format!(
        "{name} 的 {skill} 检定{dice}：{}/{target}，{level}",
        result.roll
    )))
}

fn validate_check_target(target: u8) -> Result<(), AppError> {
    if (1..=100).contains(&target) {
        Ok(())
    } else {
        Err(AppError::Validation(
            "检定目标值必须在 1 到 100 之间".into(),
        ))
    }
}

async fn sanity_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    success_loss: &str,
    failure_loss: &str,
) -> Result<CampaignCommandOutput, AppError> {
    if matches!(context.rule_pack, BuiltinRulePack::Generic) {
        return Err(AppError::Validation("通用骰规则包不提供理智检定".into()));
    }
    if success_loss.trim().is_empty() || failure_loss.trim().is_empty() {
        return Err(AppError::Validation(
            "请使用 .sc 成功损失/失败损失，例如 .sc 0/1d6".into(),
        ));
    }
    let Some(character) = owned_character(tx, context, None).await? else {
        return Ok(CampaignCommandOutput::text(
            "尚未绑定当前跑团的角色卡；可直接使用 .st san=理智值 自动建卡",
        ));
    };
    if character.locked {
        return Err(AppError::Conflict("角色卡已锁定，不能自动扣除 SAN".into()));
    }
    let (san_key, current_san) = character_numeric_field_with_key(&character.values, "san")
        .or_else(|| {
            character_field_value(&character.values, "pow")?;
            let derived = context.rule_pack.derived(&character.values);
            let value = derived.get("san_initial")?.as_i64()?;
            Some(("san".into(), value.clamp(0, 100) as u8))
        })
        .ok_or_else(|| {
            AppError::Validation(format!("角色卡 {} 中没有有效的 SAN 数值", character.name))
        })?;
    let intelligence = character_numeric_field(&character.values, "int");
    let mut rng = ChaCha20Rng::from_entropy();
    let result = sanity_check(
        context.rule_pack,
        current_san,
        success_loss.trim(),
        failure_loss.trim(),
        &mut rng,
    )
    .map_err(|error| AppError::Validation(format!("理智损失表达式无效：{error}")))?;
    let loss = result.loss.value.max(0);
    let temporary_check = if loss >= 5 {
        intelligence.map(|target| (target, roll_check(context.rule_pack, target, &mut rng)))
    } else {
        None
    };
    let mut values = character
        .values
        .as_object()
        .cloned()
        .ok_or_else(|| AppError::Conflict("角色卡属性不是对象格式".into()))?;
    values.insert(san_key.clone(), json!(result.remaining));
    sqlx::query("UPDATE characters SET values=$2,revision=revision+1,updated_at=now() WHERE id=$1")
        .bind(character.id)
        .bind(Value::Object(values))
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    let mut result_json = serde_json::to_value(&result).map_err(internal)?;
    if let Some((target, check)) = &temporary_check {
        result_json["temporary_insanity"] = json!({
            "target": target,
            "check": check,
            "triggered": check.level >= dice_domain::SuccessLevel::Regular,
        });
    }
    let expression = format!(
        "{}-san:{}/{}",
        context.rule_pack.id(),
        success_loss.trim(),
        failure_loss.trim()
    );
    let algorithm = format!("chacha20-{}-san-v1", context.rule_pack.id());
    insert_roll_record(
        tx,
        context,
        &expression,
        &result_json,
        Visibility::Public,
        &algorithm,
    )
    .await?;
    if let Some((target, check)) = &temporary_check {
        insert_roll_record(
            tx,
            context,
            &format!(
                "{}-check:int:{target}:temporary-insanity",
                context.rule_pack.id()
            ),
            &serde_json::to_value(check).map_err(internal)?,
            Visibility::Public,
            &format!("chacha20-{}-temporary-insanity-v1", context.rule_pack.id()),
        )
        .await?;
    }
    let mut san_before = Map::new();
    san_before.insert(san_key.clone(), json!(current_san));
    let mut san_after = Map::new();
    san_after.insert(san_key, json!(result.remaining));
    append_command_audit(
        tx,
        context,
        "character.san.apply",
        "character",
        character.id,
        Value::Object(san_before),
        Value::Object(san_after),
    )
    .await?;

    let sanity_succeeded = result.check.level >= dice_domain::SuccessLevel::Regular;
    let sanity_slot = sanity_reply_slot(result.check.level);
    let sanity_level = sanity_reply_level(result.check.level);
    let loss_expression = if sanity_succeeded {
        success_loss.trim()
    } else {
        failure_loss.trim()
    };
    let sanity_templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
        .bind(context.reply_profile_id)
        .bind("san_check")
        .bind(sanity_slot)
        .fetch_all(&mut **tx)
        .await
        .map_err(internal)?;
    let selected_sanity = choose_reply_template(&sanity_templates, &mut rng);
    let mut image_asset_id = selected_sanity
        .as_ref()
        .and_then(|template| template.image_asset_id);
    let mut content = if let Some(template) = selected_sanity {
        render_san_check_reply_template(
            &template.template_text,
            &SanCheckReplyValues {
                name: &character.name,
                expression: "1d100",
                roll: result.check.roll,
                target: current_san,
                level: sanity_level,
                success_loss: success_loss.trim(),
                failure_loss: failure_loss.trim(),
                loss_expression,
                loss,
                san_before: current_san,
                san_after: result.remaining,
                rule_pack: context.rule_pack.display_name(),
            },
        )?
    } else {
        format!(
            "{}的SanCheck: {}/{} 【{}】",
            character.name, result.check.roll, current_san, sanity_level
        )
    };
    content.push_str(&format!("\nsan={current_san}-{loss}={}", result.remaining));

    if let Some((target, check)) = temporary_check {
        let triggered = check.level >= dice_domain::SuccessLevel::Regular;
        let insanity_slot = if triggered { "triggered" } else { "avoided" };
        let insanity_templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
            .bind(context.reply_profile_id)
            .bind("temporary_insanity")
            .bind(insanity_slot)
            .fetch_all(&mut **tx)
            .await
            .map_err(internal)?;
        let selected_insanity = choose_reply_template(&insanity_templates, &mut rng);
        if let Some(template) = selected_insanity {
            image_asset_id = template.image_asset_id.or(image_asset_id);
            content.push('\n');
            content.push_str(&render_temporary_insanity_reply_template(
                &template.template_text,
                &TemporaryInsanityReplyValues {
                    name: &character.name,
                    expression: "1d100",
                    roll: check.roll,
                    target,
                    level: success_level_text(check.level),
                    san_before: current_san,
                    loss,
                    san_after: result.remaining,
                    rule_pack: context.rule_pack.display_name(),
                },
            )?);
        } else {
            content.push_str(&format!(
                "\n智力鉴定 1d100={}/{target} 【{}】{}",
                check.roll,
                success_level_text(check.level),
                if triggered {
                    "单次理智损失达到 5 点，陷入临时疯狂。"
                } else {
                    "未陷入临时疯狂。"
                }
            ));
        }
        if triggered {
            content.push_str("\n可使用 .ti 抽取即时疯狂症状。");
        }
    } else if loss >= 5 {
        content
            .push_str("\n单次理智损失达到 5 点，但角色卡缺少 INT/智力，未自动进行临时疯狂判定。");
    }

    Ok(CampaignCommandOutput {
        content,
        image_asset_id,
    })
}

async fn generate_character_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    count: u8,
) -> Result<String, AppError> {
    validate_generation_count(count)?;
    if matches!(context.rule_pack, BuiltinRulePack::Generic) {
        return Err(AppError::Validation(
            "通用骰规则包不提供 COC 人物属性生成；请先把跑团规则切换为 COC 5/6/7 版".into(),
        ));
    }

    let mut rng = ChaCha20Rng::from_entropy();
    let mut generated = Vec::with_capacity(count as usize);
    for index in 1..=count {
        let character = generate_character(context.rule_pack, &mut rng);
        let values = character
            .values
            .as_object()
            .ok_or_else(|| AppError::Conflict("人物属性生成结果格式无效".into()))?;
        let derived = context.rule_pack.derived(&character.values);
        let direct = |key: &str| {
            values
                .get(key)
                .and_then(Value::as_i64)
                .map_or_else(|| "-".into(), |value| value.to_string())
        };
        let derived_text = |key: &str| {
            derived.get(key).map_or_else(
                || "-".into(),
                |value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string())
                },
            )
        };
        let classic = !matches!(context.rule_pack, BuiltinRulePack::Coc7);
        let damage_bonus = derived
            .get("damage_bonus")
            .map(scalar_text)
            .unwrap_or_else(|| {
                classic_damage_bonus(
                    values.get("str").and_then(Value::as_i64).unwrap_or(0)
                        + values.get("siz").and_then(Value::as_i64).unwrap_or(0),
                )
            });
        let build = if classic {
            "不适用".into()
        } else {
            derived_text("build")
        };
        let movement = if classic {
            "8".into()
        } else {
            derived_text("move")
        };
        let dodge = derived
            .get("dodge")
            .and_then(Value::as_i64)
            .or_else(|| {
                (!matches!(context.rule_pack, BuiltinRulePack::Coc7))
                    .then(|| values.get("dex").and_then(Value::as_i64).unwrap_or(0) * 2)
            })
            .map_or_else(|| "-".into(), |value| value.to_string());
        generated.push(format!(
            "{}. STR={} CON={} SIZ={} DEX={} APP={} INT={} POW={} EDU={} Luck={}\n   HP={} MP={} SAN={} DB={} Build={} MOV={} Dodge={}",
            index,
            direct("str"),
            direct("con"),
            direct("siz"),
            direct("dex"),
            direct("app"),
            direct("int"),
            direct("pow"),
            direct("edu"),
            direct("luck"),
            direct("hp"),
            direct("mp"),
            direct("san"),
            damage_bonus,
            build,
            movement,
            dodge,
        ));
        insert_roll_record(
            tx,
            context,
            &format!("{}-character-generation", context.rule_pack.id()),
            &character.values,
            Visibility::Public,
            &format!("chacha20-{}-character-v1", context.rule_pack.id()),
        )
        .await?;
    }
    Ok(format!(
        "{} 人物属性生成\n{}",
        context.rule_pack.display_name(),
        generated.join("\n")
    ))
}

async fn library_deck_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    deck_name: &str,
    count: u8,
    unofficial: bool,
) -> Result<CampaignCommandOutput, AppError> {
    validate_generation_count(count)?;
    let deck_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM decks WHERE name=$2 AND (campaign_id IS NULL OR campaign_id=$1) \
         ORDER BY (campaign_id IS NOT NULL) DESC,created_at,id LIMIT 1",
    )
    .bind(context.campaign_id)
    .bind(deck_name)
    .fetch_optional(&mut **tx)
    .await
    .map_err(internal)?
    .ok_or_else(|| {
        AppError::Validation(format!(
            "找不到内置资料库牌堆「{deck_name}」；请由管理员检查数据库迁移或资料库设置"
        ))
    })?;

    let mut entries = Vec::with_capacity(count as usize);
    let mut image_asset_id = None;
    for index in 1..=count {
        let draw = draw_deck_entry(tx, deck_id, Some(context.campaign_id)).await?;
        image_asset_id = image_asset_id.or(draw.image_asset_id);
        append_command_audit(
            tx,
            context,
            "deck.drawn",
            "deck",
            draw.deck_id,
            Value::Null,
            json!({
                "command": if unofficial { "tz" } else { "bg" },
                "entry_id": draw.entry_id,
                "entry_index": draw.entry_index,
                "draw_mode": draw.draw_mode,
                "remaining_count": draw.remaining_count,
                "reshuffled": draw.reshuffled,
            }),
        )
        .await?;
        entries.push(if count == 1 {
            draw.entry
        } else {
            format!("{index}. {}", draw.entry)
        });
    }
    let heading = if unofficial {
        "【COC7 非官方特质】"
    } else {
        "【COC7 人物背景】"
    };
    Ok(CampaignCommandOutput {
        content: format!("{heading}\n{}", entries.join("\n")),
        image_asset_id,
    })
}

async fn growth_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    skills: &str,
) -> Result<CampaignCommandOutput, AppError> {
    if matches!(context.rule_pack, BuiltinRulePack::Generic) {
        return Err(AppError::Validation("通用骰规则包不提供成长检定".into()));
    }
    let requested = split_growth_skills(skills);
    if requested.is_empty() {
        return Err(AppError::Validation(
            "请指定要成长的技能，例如 .en 侦查；多个技能请用空格或逗号分隔".into(),
        ));
    }
    if requested.len() > 20 {
        return Err(AppError::Validation("单次最多进行 20 项成长检定".into()));
    }
    let character = owned_character(tx, context, None).await?.ok_or_else(|| {
        AppError::Validation("尚未找到你的角色卡，请先使用 .st 录入人物属性与技能".into())
    })?;
    if character.locked {
        return Err(AppError::Conflict("角色卡已锁定，不能进行成长检定".into()));
    }
    let mut values = character
        .values
        .as_object()
        .cloned()
        .ok_or_else(|| AppError::Conflict("角色卡属性不是对象格式".into()))?;
    let mut selected = Vec::<(String, String, u8)>::new();
    for requested_skill in requested {
        if !is_growth_skill_field(requested_skill) {
            return Err(AppError::Validation(format!(
                "{requested_skill} 不是可成长技能；.en 不能修改核心属性、HP/MP/SAN、幸运、年龄、DB/Build/MOV 或技能点等派生/资源值"
            )));
        }
        let (stored_key, value) = character_field_value(&character.values, requested_skill)
            .ok_or_else(|| {
                AppError::Validation(format!(
                    "角色卡 {} 中没有技能 {requested_skill}",
                    character.name
                ))
            })?;
        if !is_growth_skill_field(stored_key) {
            return Err(AppError::Validation(format!(
                "{stored_key} 不是可成长技能；.en 不能修改核心属性、HP/MP/SAN、幸运、年龄、DB/Build/MOV 或技能点等派生/资源值"
            )));
        }
        let numeric = value
            .as_u64()
            .or_else(|| value.as_i64().and_then(|value| u64::try_from(value).ok()))
            .filter(|value| *value <= 100)
            .ok_or_else(|| {
                AppError::Validation(format!(
                    "角色卡 {} 的 {stored_key} 必须是 0 到 100 的整数",
                    character.name
                ))
            })? as u8;
        if selected.iter().any(|(key, _, _)| key == stored_key) {
            continue;
        }
        selected.push((stored_key.to_owned(), requested_skill.to_owned(), numeric));
    }

    let mut rng = ChaCha20Rng::from_entropy();
    let mut before_values = Map::new();
    let mut after_values = Map::new();
    let mut replies = Vec::with_capacity(selected.len());
    let mut image_asset_id = None;
    let mut reply_rng = ChaCha20Rng::from_entropy();
    for (stored_key, requested_skill, old_value) in selected {
        let result = growth_check(old_value, &mut rng);
        let new_value = result.new_value.min(100);
        let result_json = json!({
            "skill": stored_key,
            "requested_skill": requested_skill,
            "old_value": old_value,
            "check_roll": result.check_roll,
            "improved": result.improved,
            "increase_roll": result.increase,
            "new_value": new_value,
        });
        insert_roll_record(
            tx,
            context,
            &format!(
                "{}-growth:{}:{}",
                context.rule_pack.id(),
                stored_key,
                old_value
            ),
            &result_json,
            Visibility::Public,
            &format!("chacha20-{}-growth-v1", context.rule_pack.id()),
        )
        .await?;
        if result.improved && new_value > old_value {
            values.insert(stored_key.clone(), json!(new_value));
            before_values.insert(stored_key.clone(), json!(old_value));
            after_values.insert(stored_key.clone(), json!(new_value));
        }

        let slot = if result.improved {
            "success"
        } else {
            "failure"
        };
        let level = if result.improved {
            "成长成功"
        } else {
            "成长失败"
        };
        let templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
            .bind(context.reply_profile_id)
            .bind("growth_check")
            .bind(slot)
            .fetch_all(&mut **tx)
            .await
            .map_err(internal)?;
        if let Some(template) = choose_reply_template(&templates, &mut reply_rng) {
            image_asset_id = image_asset_id.or(template.image_asset_id);
            replies.push(render_growth_check_reply_template(
                &template.template_text,
                &GrowthCheckReplyValues {
                    name: &character.name,
                    skill: &stored_key,
                    expression: "1d100",
                    roll: result.check_roll,
                    target: old_value,
                    level,
                    increase: result.increase,
                    old_value,
                    new_value,
                    rule_pack: context.rule_pack.display_name(),
                },
            )?);
        } else if result.improved && new_value > old_value {
            replies.push(format!(
                "{stored_key}：1d100={}/{}，成长成功；1d10={}，{}→{}",
                result.check_roll, old_value, result.increase, old_value, new_value
            ));
        } else if result.improved {
            replies.push(format!(
                "{stored_key}：1d100={}/{}，成长成功，但技能已达上限 100",
                result.check_roll, old_value
            ));
        } else {
            replies.push(format!(
                "{stored_key}：1d100={}/{}，未通过成长检定，数值不变",
                result.check_roll, old_value
            ));
        }
    }
    if !after_values.is_empty() {
        sqlx::query(
            "UPDATE characters SET values=$2,revision=revision+1,updated_at=now() WHERE id=$1",
        )
        .bind(character.id)
        .bind(Value::Object(values))
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
        append_command_audit(
            tx,
            context,
            "character.growth.apply",
            "character",
            character.id,
            Value::Object(before_values),
            Value::Object(after_values),
        )
        .await?;
    }
    Ok(CampaignCommandOutput {
        content: format!("{} 的成长检定\n{}", character.name, replies.join("\n")),
        image_asset_id,
    })
}

fn validate_generation_count(count: u8) -> Result<(), AppError> {
    if (1..=10).contains(&count) {
        Ok(())
    } else {
        Err(AppError::Validation("数量必须在 1 到 10 之间".into()))
    }
}

fn classic_damage_bonus(strength_and_size: i64) -> String {
    match strength_and_size {
        ..=12 => "-1d6".into(),
        13..=16 => "-1d4".into(),
        17..=24 => "0".into(),
        25..=32 => "1d4".into(),
        33..=40 => "1d6".into(),
        total => format!("{}d6", 2 + total.saturating_sub(41) / 16),
    }
}

fn split_growth_skills(skills: &str) -> Vec<&str> {
    skills
        .split(|character: char| {
            character.is_whitespace() || matches!(character, ',' | '，' | ';' | '；' | '、' | '。')
        })
        .map(str::trim)
        .filter(|skill| !skill.is_empty())
        .collect()
}

fn is_growth_skill_field(field: &str) -> bool {
    match canonical_character_field(field) {
        // These fields have derived starting values, but COC treats the stored
        // values as skills once they are present on a character sheet.
        Some(
            "native_language" | "dodge" | "fast_talk" | "brawl" | "firearms" | "stealth"
            | "library_use" | "listen" | "occult" | "psychology" | "spot_hidden",
        ) => true,
        // Every other known COC field is an attribute, resource, derived value,
        // or a skill that uses a rule-specific advancement path.
        Some(_) => false,
        // Unknown names are intentional custom skills unless they are a common
        // spelling of a protected field that the shared alias table does not
        // currently expose.
        None => !is_reserved_growth_field_alias(field),
    }
}

fn is_reserved_growth_field_alias(field: &str) -> bool {
    let compact = field
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|character| {
            !character.is_whitespace() && !matches!(character, '_' | '-' | '.' | '/' | '\\')
        })
        .collect::<String>();
    matches!(
        compact.as_str(),
        // Core characteristics and their common long English names.
        "strength"
            | "constitution"
            | "size"
            | "dexterity"
            | "appearance"
            | "intelligence"
            | "idea"
            | "power"
            | "education"
            // Current/max resources and sanity aliases.
            | "hitpoint"
            | "hitpoints"
            | "health"
            | "healthpoint"
            | "healthpoints"
            | "currenthp"
            | "hpmax"
            | "maxhp"
            | "当前hp"
            | "当前生命"
            | "当前生命值"
            | "生命上限"
            | "最大生命"
            | "最大生命值"
            | "magicpoint"
            | "magicpoints"
            | "currentmp"
            | "mpmax"
            | "maxmp"
            | "当前mp"
            | "当前魔法值"
            | "当前魔法点"
            | "魔法值上限"
            | "魔法点上限"
            | "sanity"
            | "sanitypoint"
            | "sanitypoints"
            | "currentsan"
            | "saninitial"
            | "sanmax"
            | "maxsan"
            | "当前san"
            | "当前理智"
            | "当前理智值"
            | "初始理智"
            | "理智上限"
            | "最大理智"
            // Derived values and point budgets.
            | "bonusdamage"
            | "movement"
            | "movementrate"
            | "movrate"
            | "skillpoint"
            | "skillpoints"
            | "occupationpoint"
            | "occupationpoints"
            | "occupationalskillpoint"
            | "occupationalskillpoints"
            | "技能点"
            | "技能点数"
            | "剩余技能点"
            | "职业技能点"
            | "职业点"
    )
}

async fn insert_roll_record(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    expression: &str,
    result: &Value,
    visibility: Visibility,
    algorithm: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO roll_records(id,campaign_id,actor_identity_id,expression,result,visibility,algorithm) \
         VALUES($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(Uuid::now_v7())
    .bind(context.campaign_id)
    .bind(context.identity_id)
    .bind(expression)
    .bind(result)
    .bind(visibility_text(visibility))
    .bind(algorithm)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    Ok(())
}

fn character_numeric_field(values: &Value, field: &str) -> Option<u8> {
    character_numeric_field_with_key(values, field).map(|(_, value)| value)
}

fn character_numeric_field_with_key(values: &Value, field: &str) -> Option<(String, u8)> {
    let (key, value) = character_field_value(values, field)?;
    let numeric = value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|value| u64::try_from(value).ok()))?;
    Some((key.to_owned(), numeric.min(100) as u8))
}

fn character_numeric_or_derived_field(
    values: &Value,
    field: &str,
    rule_pack: BuiltinRulePack,
) -> Option<u8> {
    if let Some(value) = character_numeric_field(values, field) {
        return Some(value);
    }
    let derived_key = match canonical_character_field(field)? {
        "hp" => {
            character_field_value(values, "con")?;
            character_field_value(values, "siz")?;
            "hp_max"
        }
        "mp" => {
            character_field_value(values, "pow")?;
            "mp_max"
        }
        "san" => {
            character_field_value(values, "pow")?;
            "san_initial"
        }
        _ => return None,
    };
    rule_pack
        .derived(values)
        .get(derived_key)
        .and_then(Value::as_i64)
        .map(|value| value.clamp(0, 100) as u8)
}

fn success_level_text(level: dice_domain::SuccessLevel) -> &'static str {
    match level {
        dice_domain::SuccessLevel::Fumble => "大失败",
        dice_domain::SuccessLevel::Failure => "失败",
        dice_domain::SuccessLevel::Regular => "成功",
        dice_domain::SuccessLevel::Hard => "困难成功",
        dice_domain::SuccessLevel::Extreme => "极难成功",
        dice_domain::SuccessLevel::Critical => "大成功",
    }
}

fn sanity_reply_slot(level: dice_domain::SuccessLevel) -> &'static str {
    match level {
        dice_domain::SuccessLevel::Critical => "critical",
        dice_domain::SuccessLevel::Fumble => "fumble",
        level if level >= dice_domain::SuccessLevel::Regular => "success",
        _ => "failure",
    }
}

fn sanity_reply_level(level: dice_domain::SuccessLevel) -> &'static str {
    match level {
        dice_domain::SuccessLevel::Critical => "大成功",
        dice_domain::SuccessLevel::Fumble => "大失败",
        level if level >= dice_domain::SuccessLevel::Regular => "成功",
        _ => "失败",
    }
}

async fn character_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    action: &str,
    arguments: &str,
) -> Result<String, AppError> {
    match action {
        "" | "show" | "查看" => {
            let name = (!arguments.trim().is_empty()).then_some(arguments.trim());
            let character = owned_character(tx, context, name).await?.ok_or_else(|| {
                AppError::Validation("尚未找到你的角色卡；可直接使用 .st 属性... 自动建卡".into())
            })?;
            Ok(format_character(&character, context.rule_pack))
        }
        "get" | "显式" | "已录入" => explicit_character_fields(tx, context, arguments).await,
        "list" | "列表" => {
            let rows = sqlx::query(
                "WITH RECURSIVE edges(a,b) AS ( \
                   SELECT source_identity_id,consumed_by FROM identity_link_codes WHERE consumed_by IS NOT NULL \
                   UNION ALL SELECT consumed_by,source_identity_id FROM identity_link_codes WHERE consumed_by IS NOT NULL \
                 ), linked(id) AS (SELECT $2::uuid UNION SELECT edges.b FROM edges JOIN linked ON edges.a=linked.id) \
                 SELECT name,locked FROM characters WHERE campaign_id=$1 AND owner_identity_id IN (SELECT id FROM linked) \
                 ORDER BY updated_at DESC,name LIMIT 30",
            )
            .bind(context.campaign_id)
            .bind(context.identity_id)
            .fetch_all(&mut **tx)
            .await
            .map_err(internal)?;
            if rows.is_empty() {
                return Ok("你在当前跑团中还没有角色卡".into());
            }
            let names = rows
                .into_iter()
                .enumerate()
                .map(|(index, row)| {
                    let current = if index == 0 { "（当前）" } else { "" };
                    let locked = if row.get::<bool, _>("locked") {
                        "（已锁定）"
                    } else {
                        ""
                    };
                    format!("{}{current}{locked}", row.get::<String, _>("name"))
                })
                .collect::<Vec<_>>()
                .join("、");
            Ok(format!("你的角色卡：{names}"))
        }
        "new" | "create" | "创建" => create_character(tx, context, arguments).await,
        "set" | "update" | "设置" => update_character_fields(tx, context, arguments).await,
        "del" | "unset" | "删除属性" => delete_character_fields(tx, context, arguments).await,
        "rename" | "改名" => Ok(rename_character(tx, context, arguments).await?.content),
        "use" | "select" | "切换" => select_character(tx, context, arguments).await,
        "lock" | "锁定" => set_character_lock(tx, context, arguments, true).await,
        "unlock" | "解锁" => set_character_lock(tx, context, arguments, false).await,
        "clear" | "clr" | "清空" => clear_character(tx, context, arguments).await,
        "rm" | "remove" | "删除人物卡" => remove_character(tx, context, arguments).await,
        "cp" | "transfer" | "传递" => transfer_character(tx, context, arguments).await,
        "export" | "导出" => export_character(tx, context, arguments).await,
        _ => {
            let direct = if arguments.trim().is_empty() {
                action.to_owned()
            } else {
                format!("{action} {arguments}")
            };
            update_character_fields(tx, context, &direct).await
        }
    }
}

async fn create_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let arguments = arguments.trim();
    let use_default_name = arguments.is_empty() || starts_with_character_assignment(arguments);
    let (requested_name, fields) = if use_default_name {
        (context.display_name.clone(), arguments)
    } else {
        let (name, fields) = arguments
            .split_once(char::is_whitespace)
            .unwrap_or((arguments, ""));
        (name.to_owned(), fields)
    };
    validate_name(&requested_name, "角色名", 64)?;
    let name = if use_default_name {
        available_character_name(tx, context.campaign_id, &requested_name).await?
    } else {
        requested_name
    };
    let values = if fields.is_empty() {
        Map::new()
    } else {
        assignments_to_map(parse_assignments(fields)?)?
    };
    let character_id = insert_character(tx, context, &name, &values).await?;
    append_command_audit(
        tx,
        context,
        "character.created",
        "character",
        character_id,
        Value::Null,
        json!({"name":name,"values":values}),
    )
    .await?;
    Ok(character_created_reply(&name, values.len()))
}

async fn insert_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    name: &str,
    values: &Map<String, Value>,
) -> Result<Uuid, AppError> {
    let values = normalize_character_values(&Value::Object(values.clone()));
    let result = sqlx::query(
        "INSERT INTO characters(campaign_id,owner_identity_id,name,values) VALUES($1,$2,$3,$4) RETURNING id",
    )
    .bind(context.campaign_id)
    .bind(context.identity_id)
    .bind(name)
    .bind(values)
    .fetch_one(&mut **tx)
    .await;
    let row = match result {
        Ok(row) => row,
        Err(error) => {
            if is_unique_violation(&error) {
                return Err(AppError::Conflict("当前跑团中已存在同名角色卡".into()));
            }
            return Err(internal(error));
        }
    };
    let character_id: Uuid = row.get("id");
    sqlx::query(
        "INSERT INTO campaign_members(campaign_id,identity_id,role) VALUES($1,$2,'player') ON CONFLICT DO NOTHING",
    )
    .bind(context.campaign_id)
    .bind(context.identity_id)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    Ok(character_id)
}

async fn update_character_fields(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let assignments = parse_assignments(arguments)?;
    if assignments.is_empty() {
        return Err(AppError::Validation(
            "请提供属性，例如 .st set hp=10 san=50".into(),
        ));
    }
    let Some(character) = owned_character(tx, context, None).await? else {
        let name = available_character_name(tx, context.campaign_id, &context.display_name).await?;
        let values = assignments_to_map(assignments)?;
        let character_id = insert_character(tx, context, &name, &values).await?;
        append_command_audit(
            tx,
            context,
            "character.created",
            "character",
            character_id,
            Value::Null,
            json!({"name":name,"values":values}),
        )
        .await?;
        return Ok(character_created_reply(&name, values.len()));
    };
    if character.locked {
        return Err(AppError::Conflict(
            "角色卡已锁定，不能通过群命令修改".into(),
        ));
    }
    let mut values = character
        .values
        .as_object()
        .cloned()
        .ok_or_else(|| AppError::Conflict("角色卡属性不是对象格式".into()))?;
    let changed_values = assignments
        .iter()
        .map(|(key, value)| (normalize_character_field_key(key), value.clone()))
        .collect::<Map<_, _>>();
    let before_values = changed_values
        .keys()
        .map(|key| (key.clone(), values.get(key).cloned().unwrap_or(Value::Null)))
        .collect::<Map<_, _>>();
    for (key, value) in &changed_values {
        values.insert(key.clone(), value.clone());
    }
    if values.len() > MAX_CHARACTER_FIELDS {
        return Err(AppError::Validation(format!(
            "单张角色卡最多保存 {MAX_CHARACTER_FIELDS} 项属性"
        )));
    }
    sqlx::query("UPDATE characters SET values=$2,revision=revision+1,updated_at=now() WHERE id=$1")
        .bind(character.id)
        .bind(Value::Object(values))
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    append_command_audit(
        tx,
        context,
        "character.attributes.updated",
        "character",
        character.id,
        Value::Object(before_values),
        Value::Object(changed_values),
    )
    .await?;
    let changed = assignments
        .into_iter()
        .map(|(key, value)| format!("{key}={}", scalar_text(&value)))
        .collect::<Vec<_>>()
        .join("，");
    Ok(format!("{} 已更新：{changed}", character.name))
}

async fn delete_character_fields(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let fields = arguments
        .split_whitespace()
        .map(|value| value.trim_matches(','))
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    if fields.is_empty() {
        return Err(AppError::Validation(
            "请指定要删除的属性，例如 .st del hp".into(),
        ));
    }
    for field in &fields {
        validate_field(field)?;
    }
    let character = owned_character(tx, context, None).await?.ok_or_else(|| {
        AppError::Validation("尚未找到你的角色卡，请先使用 .st new 角色名".into())
    })?;
    if character.locked {
        return Err(AppError::Conflict(
            "角色卡已锁定，不能通过群命令修改".into(),
        ));
    }
    let mut values = character
        .values
        .as_object()
        .cloned()
        .ok_or_else(|| AppError::Conflict("角色卡属性不是对象格式".into()))?;
    let mut removed = Vec::new();
    let mut before_values = Map::new();
    let mut after_values = Map::new();
    for field in fields {
        if let Some(value) = values.remove(field) {
            removed.push(field.to_owned());
            before_values.insert(field.to_owned(), value);
            after_values.insert(field.to_owned(), Value::Null);
        }
    }
    if removed.is_empty() {
        return Ok(format!("{} 中没有这些属性", character.name));
    }
    sqlx::query("UPDATE characters SET values=$2,revision=revision+1,updated_at=now() WHERE id=$1")
        .bind(character.id)
        .bind(Value::Object(values))
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    append_command_audit(
        tx,
        context,
        "character.attributes.deleted",
        "character",
        character.id,
        Value::Object(before_values),
        Value::Object(after_values),
    )
    .await?;
    Ok(format!(
        "{} 已删除属性：{}",
        character.name,
        removed.join("、")
    ))
}

async fn rename_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<CampaignCommandOutput, AppError> {
    let new_name = arguments.trim();
    validate_name(new_name, "新角色名", 64)?;
    let character = owned_character(tx, context, None).await?.ok_or_else(|| {
        AppError::Validation("尚未找到你的角色卡，请先使用 .st new 角色名".into())
    })?;
    if character.locked {
        return Err(AppError::Conflict(
            "角色卡已锁定，不能通过群命令修改".into(),
        ));
    }
    let result = sqlx::query(
        "UPDATE characters SET name=$2,revision=revision+1,updated_at=now() WHERE id=$1",
    )
    .bind(character.id)
    .bind(new_name)
    .execute(&mut **tx)
    .await;
    if let Err(error) = result {
        if is_unique_violation(&error) {
            return Err(AppError::Conflict("当前跑团中已存在同名角色卡".into()));
        }
        return Err(internal(error));
    }
    append_command_audit(
        tx,
        context,
        "character.renamed",
        "character",
        character.id,
        json!({"name": character.name}),
        json!({"name": new_name}),
    )
    .await?;

    let mut rng = ChaCha20Rng::from_entropy();
    let templates = sqlx::query(REPLY_TEMPLATE_SELECTION_SQL)
        .bind(context.reply_profile_id)
        .bind("character_rename")
        .bind("renamed")
        .fetch_all(&mut **tx)
        .await
        .map_err(internal)?;
    if let Some(template) = choose_reply_template(&templates, &mut rng) {
        return Ok(CampaignCommandOutput {
            content: render_character_rename_reply_template(
                &template.template_text,
                &CharacterRenameReplyValues {
                    name: new_name,
                    old_name: &character.name,
                    new_name,
                    display_name: &context.display_name,
                },
            )?,
            image_asset_id: template.image_asset_id,
        });
    }
    Ok(CampaignCommandOutput::text(format!(
        "角色卡 {} 已改名为 {new_name}",
        character.name
    )))
}

async fn select_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let name = arguments.trim();
    validate_name(name, "角色名", 64)?;
    let character = owned_character(tx, context, Some(name))
        .await?
        .ok_or_else(|| AppError::Validation(format!("没有找到名为 {name} 的角色卡")))?;
    sqlx::query("UPDATE characters SET updated_at=clock_timestamp() WHERE id=$1")
        .bind(character.id)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    append_command_audit(
        tx,
        context,
        "character.selected",
        "character",
        character.id,
        Value::Null,
        json!({"name": character.name}),
    )
    .await?;
    Ok(format!("已切换当前角色卡为 {}", character.name))
}

async fn set_character_lock(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
    locked: bool,
) -> Result<String, AppError> {
    if !arguments.trim().is_empty() {
        return Err(AppError::Validation(if locked {
            "锁定当前角色卡请使用 .st lock".into()
        } else {
            "解锁当前角色卡请使用 .st unlock".into()
        }));
    }
    let character = owned_character(tx, context, None).await?.ok_or_else(|| {
        AppError::Validation("尚未找到你的角色卡，请先使用 .st new 角色名".into())
    })?;
    if character.locked == locked {
        return Ok(format!(
            "角色卡 {} 已经{}",
            character.name,
            if locked { "锁定" } else { "解锁" }
        ));
    }
    sqlx::query(
        "UPDATE characters SET locked=$2,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1",
    )
    .bind(character.id)
    .bind(locked)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    append_command_audit(
        tx,
        context,
        if locked {
            "character.locked"
        } else {
            "character.unlocked"
        },
        "character",
        character.id,
        json!({"locked": character.locked}),
        json!({"locked": locked}),
    )
    .await?;
    Ok(format!(
        "角色卡 {} 已{}",
        character.name,
        if locked { "锁定" } else { "解锁" }
    ))
}

async fn clear_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    if !matches!(
        arguments.trim().to_ascii_lowercase().as_str(),
        "confirm" | "确认"
    ) {
        return Err(AppError::Validation(
            "该操作会清空当前角色卡的全部属性；确认请使用 .st clear confirm 或 .st 清空 确认"
                .into(),
        ));
    }
    let character = owned_character(tx, context, None).await?.ok_or_else(|| {
        AppError::Validation("尚未找到你的角色卡，请先使用 .st new 角色名".into())
    })?;
    if character.locked {
        return Err(AppError::Conflict(
            "角色卡已锁定，不能通过群命令清空".into(),
        ));
    }
    let values = character
        .values
        .as_object()
        .ok_or_else(|| AppError::Conflict("角色卡属性不是对象格式".into()))?;
    if values.is_empty() {
        return Ok(format!("角色卡 {} 已经没有属性", character.name));
    }
    sqlx::query(
        "UPDATE characters SET values='{}'::jsonb,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1",
    )
    .bind(character.id)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    append_command_audit(
        tx,
        context,
        "character.cleared",
        "character",
        character.id,
        character.values,
        json!({}),
    )
    .await?;
    Ok(format!("已清空角色卡 {} 的全部属性", character.name))
}

async fn explicit_character_fields(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let name = (!arguments.trim().is_empty()).then_some(arguments.trim());
    if let Some(name) = name {
        validate_name(name, "角色名", 64)?;
    }
    let character = owned_character(tx, context, name)
        .await?
        .ok_or_else(|| AppError::Validation("没有找到可查看的角色卡".into()))?;
    let values = character
        .values
        .as_object()
        .ok_or_else(|| AppError::Conflict("角色卡属性不是对象格式".into()))?;
    if values.is_empty() {
        return Ok(format!("角色卡 {} 暂无已录入属性", character.name));
    }
    let mut fields = values
        .iter()
        .map(|(key, value)| format!("{key}={}", scalar_text(value)))
        .collect::<Vec<_>>();
    fields.sort();
    Ok(format!(
        "角色卡 {} 的已录入属性（不含派生值）\n{}",
        character.name,
        fields.join("，")
    ))
}

async fn remove_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let Some(name) = confirmed_character_name(arguments) else {
        return Err(AppError::Validation(
            "该操作会永久删除整张人物卡；确认请使用 .st rm [角色名] confirm".into(),
        ));
    };
    if let Some(name) = name {
        validate_name(name, "角色名", 64)?;
    }
    let character = owned_character(tx, context, name)
        .await?
        .ok_or_else(|| AppError::Validation("没有找到要删除的角色卡".into()))?;
    if character.locked {
        return Err(AppError::Conflict(
            "角色卡已锁定，请先使用 .st unlock 解锁后再删除".into(),
        ));
    }
    append_command_audit(
        tx,
        context,
        "character.deleted",
        "character",
        character.id,
        json!({
            "campaign_id": context.campaign_id,
            "name": character.name,
            "locked": character.locked,
            "values": character.values,
        }),
        Value::Null,
    )
    .await?;
    sqlx::query("DELETE FROM characters WHERE id=$1")
        .bind(character.id)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    Ok(format!("已删除角色卡 {}", character.name))
}

async fn transfer_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let code = arguments.trim();
    if code.is_empty() {
        let character = owned_character(tx, context, None)
            .await?
            .ok_or_else(|| AppError::Validation("尚未找到你的当前角色卡，无法创建传递码".into()))?;
        sqlx::query(
            "DELETE FROM character_transfer_codes \
             WHERE character_id=$1 AND consumed_at IS NULL",
        )
        .bind(character.id)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
        let token = Uuid::new_v4().simple().to_string();
        let raw_code = format!("DKC-{}", token[..20].to_ascii_uppercase());
        sqlx::query(
            "INSERT INTO character_transfer_codes \
             (code_hash,character_id,source_identity_id,expires_at) \
             VALUES($1,$2,$3,now()+interval '10 minutes')",
        )
        .bind(character_transfer_hash(&raw_code))
        .bind(character.id)
        .bind(character.owner_identity_id)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
        append_command_audit(
            tx,
            context,
            "character.transfer_code.created",
            "character",
            character.id,
            Value::Null,
            json!({"expires_in_seconds":600}),
        )
        .await?;
        return Ok(format!(
            "角色卡 {} 的一次性传递码：\n{raw_code}\n请在 10 分钟内由接收者执行 .st cp {raw_code}；传递后原持有者将失去该卡",
            character.name
        ));
    }
    if code.chars().count() > 64 {
        return Err(AppError::Validation("人物卡传递码格式无效".into()));
    }
    let row = sqlx::query(
        "SELECT tc.character_id,tc.source_identity_id,c.campaign_id,c.owner_identity_id, \
                c.name,c.locked,c.values \
         FROM character_transfer_codes tc JOIN characters c ON c.id=tc.character_id \
         WHERE tc.code_hash=$1 AND tc.consumed_at IS NULL AND tc.expires_at>now() \
           AND c.owner_identity_id=tc.source_identity_id \
         FOR UPDATE OF tc,c",
    )
    .bind(character_transfer_hash(code))
    .fetch_optional(&mut **tx)
    .await
    .map_err(internal)?
    .ok_or_else(|| AppError::Validation("传递码不存在、已使用或已过期".into()))?;
    let character_id: Uuid = row.get("character_id");
    let source_identity_id: Uuid = row.get("source_identity_id");
    if source_identity_id == context.identity_id {
        return Err(AppError::Validation(
            "不能把角色卡传递给当前持有者自己".into(),
        ));
    }
    let source_campaign_id: Uuid = row.get("campaign_id");
    let old_name: String = row.get("name");
    let new_name = if source_campaign_id == context.campaign_id {
        old_name.clone()
    } else {
        available_character_name(tx, context.campaign_id, &old_name).await?
    };
    let (pending_suggestions_rejected, applied_suggestions_frozen) =
        if source_campaign_id != context.campaign_id {
            let applied: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM state_suggestions \
                 WHERE character_id=$1 AND campaign_id=$2 AND status='applied'",
            )
            .bind(character_id)
            .bind(source_campaign_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(internal)?;
            let rejected = sqlx::query(
                "UPDATE state_suggestions SET status='rejected',transitioned_at=clock_timestamp() \
                 WHERE character_id=$1 AND campaign_id=$2 AND status='pending'",
            )
            .bind(character_id)
            .bind(source_campaign_id)
            .execute(&mut **tx)
            .await
            .map_err(internal)?
            .rows_affected();
            (rejected, applied)
        } else {
            (0, 0)
        };
    sqlx::query(
        "UPDATE characters SET campaign_id=$2,owner_identity_id=$3,name=$4, \
         revision=revision+1,updated_at=clock_timestamp() WHERE id=$1",
    )
    .bind(character_id)
    .bind(context.campaign_id)
    .bind(context.identity_id)
    .bind(&new_name)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    sqlx::query(
        "INSERT INTO campaign_members(campaign_id,identity_id,role) VALUES($1,$2,'player') \
         ON CONFLICT DO NOTHING",
    )
    .bind(context.campaign_id)
    .bind(context.identity_id)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    sqlx::query(
        "UPDATE character_transfer_codes SET consumed_by=$2,consumed_at=now() \
         WHERE code_hash=$1",
    )
    .bind(character_transfer_hash(code))
    .bind(context.identity_id)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    sqlx::query(
        "DELETE FROM character_transfer_codes \
         WHERE character_id=$1 AND consumed_at IS NULL",
    )
    .bind(character_id)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    append_command_audit(
        tx,
        context,
        "character.transferred",
        "character",
        character_id,
        json!({
            "campaign_id": source_campaign_id,
            "owner_identity_id": source_identity_id,
            "name": old_name,
            "locked": row.get::<bool, _>("locked"),
            "values": row.get::<Value, _>("values"),
        }),
        json!({
            "campaign_id": context.campaign_id,
            "owner_identity_id": context.identity_id,
            "name": new_name,
            "ai_suggestions": {
                "pending_rejected": pending_suggestions_rejected,
                "applied_history_frozen": applied_suggestions_frozen,
            },
        }),
    )
    .await?;
    Ok(format!("人物卡已传递给你，当前名称为 {new_name}"))
}

fn confirmed_character_name(arguments: &str) -> Option<Option<&str>> {
    let arguments = arguments.trim();
    if arguments.eq_ignore_ascii_case("confirm") || arguments == "确认" {
        return Some(None);
    }
    let (name, confirmation) = arguments.rsplit_once(char::is_whitespace)?;
    if confirmation.eq_ignore_ascii_case("confirm") || confirmation == "确认" {
        let name = name.trim();
        return Some((!name.is_empty()).then_some(name));
    }
    None
}

async fn export_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let name = (!arguments.trim().is_empty()).then_some(arguments.trim());
    if let Some(name) = name {
        validate_name(name, "角色名", 64)?;
    }
    let character = owned_character(tx, context, name)
        .await?
        .ok_or_else(|| AppError::Validation("没有找到可导出的角色卡".into()))?;
    let field_count = character.values.as_object().map_or(0, Map::len);
    let encoded = serde_json::to_string_pretty(&json!({
        "schema_version": 1,
        "kind": "dice_keeper_character",
        "rule_pack": context.rule_pack.id(),
        "character": {
            "name": character.name,
            "locked": character.locked,
            "values": character.values,
        }
    }))
    .map_err(internal)?;
    let reply = format!("角色卡导出（JSON）：\n{encoded}");
    if reply.chars().count() > MAX_REPLY_CHARS {
        return Err(AppError::Validation(
            "角色卡内容超过群消息导出上限，请在网页工作台导出团务数据".into(),
        ));
    }
    append_command_audit(
        tx,
        context,
        "character.exported",
        "character",
        character.id,
        Value::Null,
        json!({"format": "json", "field_count": field_count}),
    )
    .await?;
    Ok(reply)
}

async fn owned_character(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    name: Option<&str>,
) -> Result<Option<CharacterRecord>, AppError> {
    let row = sqlx::query(
        "WITH RECURSIVE edges(a,b) AS ( \
           SELECT source_identity_id,consumed_by FROM identity_link_codes WHERE consumed_by IS NOT NULL \
           UNION ALL SELECT consumed_by,source_identity_id FROM identity_link_codes WHERE consumed_by IS NOT NULL \
         ), linked(id) AS (SELECT $2::uuid UNION SELECT edges.b FROM edges JOIN linked ON edges.a=linked.id) \
         SELECT id,owner_identity_id,name,locked,values FROM characters \
         WHERE campaign_id=$1 AND owner_identity_id IN (SELECT id FROM linked) AND ($3::text IS NULL OR name=$3) \
         ORDER BY updated_at DESC,name LIMIT 1 FOR UPDATE",
    )
    .bind(context.campaign_id)
    .bind(context.identity_id)
    .bind(name)
    .fetch_optional(&mut **tx)
    .await
    .map_err(internal)?;
    Ok(row.map(|row| CharacterRecord {
        id: row.get("id"),
        owner_identity_id: row.get("owner_identity_id"),
        name: row.get("name"),
        locked: row.get("locked"),
        values: normalize_character_values(&row.get("values")),
    }))
}

async fn team_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    action: &str,
    arguments: &str,
) -> Result<String, AppError> {
    match action {
        "join" | "加入" => {
            sqlx::query(
                "INSERT INTO campaign_members(campaign_id,identity_id,role,is_observer) VALUES($1,$2,'player',false) \
                 ON CONFLICT(campaign_id,identity_id) DO UPDATE SET is_observer=false",
            )
            .bind(context.campaign_id)
            .bind(context.identity_id)
            .execute(&mut **tx)
            .await
            .map_err(internal)?;
            Ok(format!("已加入跑团「{}」", context.campaign_name))
        }
        "leave" | "退出" => {
            let affected =
                sqlx::query("DELETE FROM campaign_members WHERE campaign_id=$1 AND identity_id=$2")
                    .bind(context.campaign_id)
                    .bind(context.identity_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(internal)?
                    .rows_affected();
            Ok(if affected == 0 {
                "你尚未加入当前跑团".into()
            } else {
                format!("已退出跑团「{}」；角色卡仍会保留", context.campaign_name)
            })
        }
        "observe" | "旁观" => {
            sqlx::query(
                "INSERT INTO campaign_members(campaign_id,identity_id,role,is_observer) VALUES($1,$2,'player',true) \
                 ON CONFLICT(campaign_id,identity_id) DO UPDATE SET is_observer=true",
            )
            .bind(context.campaign_id)
            .bind(context.identity_id)
            .execute(&mut **tx)
            .await
            .map_err(internal)?;
            Ok(format!("已作为旁观者加入「{}」", context.campaign_name))
        }
        "play" | "参团" => {
            sqlx::query(
                "INSERT INTO campaign_members(campaign_id,identity_id,role,is_observer) VALUES($1,$2,'player',false) \
                 ON CONFLICT(campaign_id,identity_id) DO UPDATE SET is_observer=false",
            )
            .bind(context.campaign_id)
            .bind(context.identity_id)
            .execute(&mut **tx)
            .await
            .map_err(internal)?;
            Ok(format!("已切换为「{}」的参团成员", context.campaign_name))
        }
        "" | "list" | "列表" => list_team(tx, context).await,
        "status" | "状态" => Ok(if context.is_keeper {
            format!("当前跑团：{}；你的身份：KP", context.campaign_name)
        } else if context.is_member {
            format!("当前跑团：{}；你的身份：团员", context.campaign_name)
        } else {
            format!(
                "当前跑团：{}；你尚未加入，可使用 .team join",
                context.campaign_name
            )
        }),
        "link" | "绑定" => link_identity(tx, context, arguments).await,
        _ => Err(AppError::Validation(
            ".team 支持 list、join、leave、observe、play、status、link [绑定码]".into(),
        )),
    }
}

async fn link_identity(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    arguments: &str,
) -> Result<String, AppError> {
    let code = arguments.trim();
    if code.is_empty() {
        sqlx::query(
            "DELETE FROM identity_link_codes WHERE source_identity_id=$1 AND consumed_by IS NULL",
        )
        .bind(context.identity_id)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
        let raw_code = format!(
            "DK-{}",
            Uuid::new_v4().simple().to_string()[..20].to_ascii_uppercase()
        );
        sqlx::query(
            "INSERT INTO identity_link_codes(id,source_identity_id,code_hash,expires_at) \
             VALUES($1,$2,$3,now()+interval '10 minutes')",
        )
        .bind(Uuid::now_v7())
        .bind(context.identity_id)
        .bind(link_code_hash(&raw_code))
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
        return Ok(format!(
            "一次性身份绑定码：\n{raw_code}\n请在 10 分钟内由另一个机器人身份私下执行 .team link {raw_code}；不要把绑定码发到群里"
        ));
    }
    if code.chars().count() > 64 {
        return Err(AppError::Validation("身份绑定码格式无效".into()));
    }
    let row = sqlx::query(
        "SELECT lc.id,lc.source_identity_id,source.linked_user_id,target.linked_user_id AS target_user_id \
         FROM identity_link_codes lc \
         JOIN external_identities source ON source.id=lc.source_identity_id \
         JOIN external_identities target ON target.id=$2 \
         WHERE lc.code_hash=$1 AND lc.consumed_by IS NULL AND lc.expires_at>now() FOR UPDATE OF lc",
    )
    .bind(link_code_hash(code))
    .bind(context.identity_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(internal)?
    .ok_or_else(|| AppError::Validation("绑定码不存在、已使用或已过期".into()))?;
    let source_identity_id: Uuid = row.get("source_identity_id");
    if source_identity_id == context.identity_id {
        return Err(AppError::Validation("不能把身份绑定到自身".into()));
    }
    let source_user_id: Option<Uuid> = row.try_get("linked_user_id").ok();
    let target_user_id: Option<Uuid> = row.try_get("target_user_id").ok();
    if source_user_id.is_some() && target_user_id.is_some() && source_user_id != target_user_id {
        return Err(AppError::Conflict(
            "两个身份已分别关联不同网页账号，不能自动合并".into(),
        ));
    }
    sqlx::query("UPDATE identity_link_codes SET consumed_by=$2 WHERE id=$1")
        .bind(row.get::<Uuid, _>("id"))
        .bind(context.identity_id)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    if let Some(user_id) = source_user_id.or(target_user_id) {
        sqlx::query(
            "UPDATE external_identities SET linked_user_id=$2 WHERE id IN ($1,$3) AND linked_user_id IS NULL",
        )
        .bind(source_identity_id)
        .bind(user_id)
        .bind(context.identity_id)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    }
    append_command_audit(
        tx,
        context,
        "identity.link.consume",
        "external_identity",
        context.identity_id,
        Value::Null,
        json!({"linked_identity_id":source_identity_id}),
    )
    .await?;
    Ok("身份绑定完成；这两个机器人身份现在共享当前团内角色卡和权限".into())
}

async fn list_team(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
) -> Result<String, AppError> {
    let rows = sqlx::query(
        "SELECT COALESCE(NULLIF(ei.display_name,''),ei.external_id) AS display_name,cm.role,cm.is_observer, \
         COALESCE(string_agg(ch.name,'、' ORDER BY ch.name),'') AS character_names \
         FROM campaign_members cm JOIN external_identities ei ON ei.id=cm.identity_id \
         LEFT JOIN characters ch ON ch.campaign_id=cm.campaign_id AND ch.owner_identity_id=cm.identity_id \
         WHERE cm.campaign_id=$1 GROUP BY ei.id,cm.role,cm.is_observer,ei.display_name,ei.external_id,cm.joined_at \
         ORDER BY (cm.role='keeper') DESC,cm.joined_at LIMIT 50",
    )
    .bind(context.campaign_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(internal)?;
    if rows.is_empty() {
        return Ok(format!(
            "跑团「{}」尚无成员，可使用 .team join 加入",
            context.campaign_name
        ));
    }
    let members = rows
        .into_iter()
        .map(|row| {
            let name: String = row.get("display_name");
            let role: String = row.get("role");
            let observer: bool = row.get("is_observer");
            let characters: String = row.get("character_names");
            let mut tags = Vec::new();
            if role == "keeper" {
                tags.push("KP");
            }
            if observer {
                tags.push("旁观");
            }
            let tags = if tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", tags.join("/"))
            };
            let characters = if characters.is_empty() {
                String::new()
            } else {
                format!("：{characters}")
            };
            format!("{name}{tags}{characters}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!("「{}」成员\n{members}", context.campaign_name))
}

async fn bot_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &GroupBotContext,
    action: &str,
    arguments: &str,
) -> Result<String, AppError> {
    if !arguments.trim().is_empty() {
        return Err(AppError::Validation(
            ".bot 支持 status、on 和 off，不接受额外参数".into(),
        ));
    }
    match action {
        "" | "status" | "状态" => Ok(if context.enabled {
            "本群机器人响应已开启".into()
        } else {
            "本群机器人响应已关闭；KP 可使用 .bot on 恢复".into()
        }),
        "on" | "enable" | "开启" => {
            ensure_group_keeper(context.is_keeper)?;
            if context.enabled {
                return Ok("本群机器人响应已经开启".into());
            }
            sqlx::query("UPDATE groups SET bot_enabled=true WHERE id=$1")
                .bind(context.group_id)
                .execute(&mut **tx)
                .await
                .map_err(internal)?;
            append_group_command_audit(
                tx,
                context.actor_user_id,
                context.identity_id,
                "group.bot.enabled",
                context.group_id,
                json!({"bot_enabled":false}),
                json!({"bot_enabled":true}),
            )
            .await?;
            Ok("已开启本群机器人响应".into())
        }
        "off" | "disable" | "关闭" => {
            ensure_group_keeper(context.is_keeper)?;
            if !context.enabled {
                return Ok("本群机器人响应已经关闭".into());
            }
            sqlx::query("UPDATE groups SET bot_enabled=false WHERE id=$1")
                .bind(context.group_id)
                .execute(&mut **tx)
                .await
                .map_err(internal)?;
            append_group_command_audit(
                tx,
                context.actor_user_id,
                context.identity_id,
                "group.bot.disabled",
                context.group_id,
                json!({"bot_enabled":true}),
                json!({"bot_enabled":false}),
            )
            .await?;
            Ok("已关闭本群机器人响应；KP 仍可使用 .bot on 恢复".into())
        }
        _ => Err(AppError::Validation(".bot 支持 status、on 和 off".into())),
    }
}

async fn reply_profile_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &GroupBotContext,
    action: &str,
    arguments: &str,
) -> Result<String, AppError> {
    let action = action.trim().to_ascii_lowercase();
    match action.as_str() {
        "" | "status" | "current" | "当前" | "状态" => Ok(format!(
            "本群当前身份模板：{}{}",
            context.current_reply_profile_name,
            if context.active_campaign_id.is_some() {
                "（当前跑团覆盖）"
            } else {
                ""
            }
        )),
        "list" | "ls" | "列表" => {
            let rows = sqlx::query(
                "SELECT name,is_default FROM reply_profiles WHERE enabled ORDER BY is_default DESC,name,id",
            )
            .fetch_all(&mut **tx)
            .await
            .map_err(internal)?;
            if rows.is_empty() {
                return Ok("当前没有可用的身份模板".into());
            }
            let names = rows
                .into_iter()
                .map(|row| {
                    let name: String = row.get("name");
                    if name == context.current_reply_profile_name {
                        format!("【当前】{name}")
                    } else if row.get::<bool, _>("is_default") {
                        format!("{name}（默认）")
                    } else {
                        name
                    }
                })
                .collect::<Vec<_>>();
            Ok(format!("可用身份模板\n{}", names.join("\n")))
        }
        "use" | "set" | "switch" | "切换" | "使用" => {
            ensure_group_keeper(context.is_keeper)?;
            let selector = arguments.trim();
            if selector.is_empty() {
                return Err(AppError::Validation(
                    "请指定模板名称；先使用 .persona list 查看可用模板".into(),
                ));
            }
            let profile_id = resolve_reply_profile_id(tx, selector).await?;
            let profile_name: String =
                sqlx::query_scalar("SELECT name FROM reply_profiles WHERE id=$1 AND enabled")
                    .bind(profile_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| AppError::Validation("身份模板不存在或已停用".into()))?;
            if let Some(campaign_id) = context.active_campaign_id {
                sqlx::query("UPDATE campaigns SET reply_profile_id=$2 WHERE id=$1")
                    .bind(campaign_id)
                    .bind(profile_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(internal)?;
                append_group_command_audit(
                    tx,
                    context.actor_user_id,
                    context.identity_id,
                    "campaign.reply_profile.changed",
                    campaign_id,
                    json!({"reply_profile_id":context.current_reply_profile_id,"reply_profile_name":context.current_reply_profile_name}),
                    json!({"reply_profile_id":profile_id,"reply_profile_name":profile_name}),
                )
                .await?;
                Ok(format!("当前跑团已切换身份模板：{profile_name}"))
            } else {
                sqlx::query("UPDATE groups SET reply_profile_id=$2 WHERE id=$1")
                    .bind(context.group_id)
                    .bind(profile_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(internal)?;
                append_group_command_audit(
                    tx,
                    context.actor_user_id,
                    context.identity_id,
                    "group.reply_profile.changed",
                    context.group_id,
                    json!({"reply_profile_id":context.current_reply_profile_id,"reply_profile_name":context.current_reply_profile_name}),
                    json!({"reply_profile_id":profile_id,"reply_profile_name":profile_name}),
                )
                .await?;
                Ok(format!("本群已切换身份模板：{profile_name}"))
            }
        }
        "reset" | "default" | "restore" | "重置" | "默认" => {
            ensure_group_keeper(context.is_keeper)?;
            if let Some(campaign_id) = context.active_campaign_id {
                sqlx::query("UPDATE campaigns SET reply_profile_id=NULL WHERE id=$1")
                    .bind(campaign_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(internal)?;
                append_group_command_audit(
                    tx,
                    context.actor_user_id,
                    context.identity_id,
                    "campaign.reply_profile.reset",
                    campaign_id,
                    json!({"reply_profile_id":context.current_reply_profile_id,"reply_profile_name":context.current_reply_profile_name}),
                    Value::Null,
                )
                .await?;
                Ok("当前跑团已恢复使用本群默认身份模板".into())
            } else {
                let default_id: Uuid =
                    sqlx::query_scalar("SELECT id FROM reply_profiles WHERE is_default LIMIT 1")
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(internal)?;
                sqlx::query("UPDATE groups SET reply_profile_id=$2 WHERE id=$1")
                    .bind(context.group_id)
                    .bind(default_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(internal)?;
                append_group_command_audit(
                    tx,
                    context.actor_user_id,
                    context.identity_id,
                    "group.reply_profile.reset",
                    context.group_id,
                    json!({"reply_profile_id":context.current_reply_profile_id,"reply_profile_name":context.current_reply_profile_name}),
                    json!({"reply_profile_id":default_id}),
                )
                .await?;
                Ok("本群已恢复默认身份模板".into())
            }
        }
        "group" | "群" => {
            ensure_group_keeper(context.is_keeper)?;
            let selector = arguments.trim();
            if selector.is_empty() {
                return Err(AppError::Validation(
                    "请指定模板名称；例如 .persona group 雾灯小姐".into(),
                ));
            }
            let profile_id = resolve_reply_profile_id(tx, selector).await?;
            let profile_name: String =
                sqlx::query_scalar("SELECT name FROM reply_profiles WHERE id=$1 AND enabled")
                    .bind(profile_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(internal)?;
            sqlx::query("UPDATE groups SET reply_profile_id=$2 WHERE id=$1")
                .bind(context.group_id)
                .bind(profile_id)
                .execute(&mut **tx)
                .await
                .map_err(internal)?;
            append_group_command_audit(
                tx,
                context.actor_user_id,
                context.identity_id,
                "group.reply_profile.changed",
                context.group_id,
                json!({"reply_profile_id":context.current_reply_profile_id,"reply_profile_name":context.current_reply_profile_name}),
                json!({"reply_profile_id":profile_id,"reply_profile_name":profile_name}),
            )
            .await?;
            Ok(format!("本群默认身份模板已设为：{profile_name}"))
        }
        _ => Err(AppError::Validation(
            ".persona 支持 list、current、use <模板名>、group <模板名> 和 reset".into(),
        )),
    }
}

async fn resolve_reply_profile_id(
    tx: &mut Transaction<'_, Postgres>,
    selector: &str,
) -> Result<Uuid, AppError> {
    if let Ok(id) = Uuid::parse_str(selector) {
        return sqlx::query_scalar("SELECT id FROM reply_profiles WHERE id=$1 AND enabled")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(internal)?
            .ok_or_else(|| AppError::Validation("身份模板不存在或已停用".into()));
    }
    sqlx::query_scalar("SELECT id FROM reply_profiles WHERE lower(name)=lower($1) AND enabled")
        .bind(selector)
        .fetch_optional(&mut **tx)
        .await
        .map_err(internal)?
        .ok_or_else(|| AppError::Validation(format!("找不到身份模板：{selector}")))
}

async fn append_group_command_audit(
    tx: &mut Transaction<'_, Postgres>,
    actor_user_id: Option<Uuid>,
    identity_id: Uuid,
    action: &str,
    group_id: Uuid,
    before: Value,
    after: Value,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit_events(id,actor_id,action,resource_type,resource_id,before_value,after_value,request_id) \
         VALUES($1,$2,$3,'group',$4,$5,$6,$7)",
    )
    .bind(Uuid::now_v7())
    .bind(actor_user_id)
    .bind(action)
    .bind(group_id)
    .bind(before)
    .bind(after)
    .bind(format!("qq-command:{identity_id}"))
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    Ok(())
}

fn ensure_group_keeper(is_keeper: bool) -> Result<(), AppError> {
    if is_keeper {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

async fn log_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    action: &str,
    arguments: &str,
) -> Result<String, AppError> {
    match action {
        "on" | "start" | "开启" => {
            ensure_keeper(context)?;
            sqlx::query("UPDATE groups SET recording_enabled=true WHERE id=$1")
                .bind(context.group_id)
                .execute(&mut **tx)
                .await
                .map_err(internal)?;
            append_command_audit(
                tx,
                context,
                "chat.recording.enable",
                "group",
                context.group_id,
                json!(context.recording_enabled),
                json!(true),
            )
            .await?;
            Ok(format!("跑团「{}」的群聊记录已开启", context.campaign_name))
        }
        "off" | "stop" | "关闭" => {
            ensure_keeper(context)?;
            sqlx::query("UPDATE groups SET recording_enabled=false WHERE id=$1")
                .bind(context.group_id)
                .execute(&mut **tx)
                .await
                .map_err(internal)?;
            append_command_audit(
                tx,
                context,
                "chat.recording.disable",
                "group",
                context.group_id,
                json!(context.recording_enabled),
                json!(false),
            )
            .await?;
            Ok(format!("跑团「{}」的群聊记录已关闭", context.campaign_name))
        }
        "" | "status" | "状态" => Ok(format!(
            "跑团「{}」群聊记录：{}",
            context.campaign_name,
            if context.recording_enabled {
                "已开启"
            } else {
                "未开启"
            }
        )),
        "tail" | "recent" | "最近" => {
            if !context.is_member && !context.is_keeper {
                return Err(AppError::Forbidden);
            }
            let limit = arguments.trim().parse::<i64>().unwrap_or(5).clamp(1, 10);
            let mut rows = sqlx::query(
                "SELECT sender_name,content FROM chat_messages WHERE campaign_id=$1 ORDER BY occurred_at DESC LIMIT $2",
            )
            .bind(context.campaign_id)
            .bind(limit)
            .fetch_all(&mut **tx)
            .await
            .map_err(internal)?;
            rows.reverse();
            if rows.is_empty() {
                return Ok("当前跑团还没有已保存的群聊记录".into());
            }
            let messages = rows
                .into_iter()
                .map(|row| {
                    let sender: String = row.get("sender_name");
                    let content: String = row.get("content");
                    format!("{sender}：{}", truncate_chars(&one_line(&content), 160))
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(format!("最近群聊记录\n{messages}"))
        }
        _ => Err(AppError::Validation(
            ".log 支持 status、on、off、tail [1-10]；开启和关闭仅限 KP".into(),
        )),
    }
}

async fn clue_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    action: &str,
    arguments: &str,
) -> Result<String, AppError> {
    match action {
        "" | "list" | "列表" => list_clues(tx, context).await,
        "show" | "查看" => show_clue(tx, context, arguments).await,
        "add" | "create" | "添加" => {
            ensure_keeper(context)?;
            let (title, body) = arguments
                .split_once('|')
                .map(|(title, body)| (title.trim(), body.trim()))
                .unwrap_or((arguments.trim(), ""));
            validate_name(title, "线索标题", 120)?;
            if body.chars().count() > 2_000 {
                return Err(AppError::Validation("线索正文不能超过 2000 字".into()));
            }
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO clues(campaign_id,title,body,visibility) VALUES($1,$2,$3,'keeper_only') RETURNING id",
            )
            .bind(context.campaign_id)
            .bind(title)
            .bind(body)
            .fetch_one(&mut **tx)
            .await
            .map_err(internal)?;
            append_command_audit(
                tx,
                context,
                "clue.create",
                "clue",
                id,
                Value::Null,
                json!({"title":title,"body":body,"visibility":"keeper_only"}),
            )
            .await?;
            Ok(format!(
                "已保存 KP 私有线索「{title}」；使用 .clue publish 标题 公开"
            ))
        }
        "publish" | "discover" | "公开" => {
            ensure_keeper(context)?;
            let clue = find_clue(tx, context, arguments, true).await?;
            sqlx::query(
                "UPDATE clues SET visibility='public',discovered_at=COALESCE(discovered_at,now()) WHERE id=$1",
            )
            .bind(clue.0)
            .execute(&mut **tx)
            .await
            .map_err(internal)?;
            append_command_audit(
                tx,
                context,
                "clue.publish",
                "clue",
                clue.0,
                json!({"visibility":"keeper_only"}),
                json!({"visibility":"public"}),
            )
            .await?;
            Ok(format!("线索「{}」已向团员公开", clue.1))
        }
        "hide" | "隐藏" => {
            ensure_keeper(context)?;
            let clue = find_clue(tx, context, arguments, true).await?;
            sqlx::query("UPDATE clues SET visibility='keeper_only',discovered_at=NULL WHERE id=$1")
                .bind(clue.0)
                .execute(&mut **tx)
                .await
                .map_err(internal)?;
            append_command_audit(
                tx,
                context,
                "clue.hide",
                "clue",
                clue.0,
                json!({"visibility":"public"}),
                json!({"visibility":"keeper_only"}),
            )
            .await?;
            Ok(format!("线索「{}」已改为 KP 私有", clue.1))
        }
        "delete" | "remove" | "删除" => {
            ensure_keeper(context)?;
            let clue = find_clue(tx, context, arguments, true).await?;
            sqlx::query("DELETE FROM clues WHERE id=$1")
                .bind(clue.0)
                .execute(&mut **tx)
                .await
                .map_err(internal)?;
            append_command_audit(
                tx,
                context,
                "clue.delete",
                "clue",
                clue.0,
                json!({"title":clue.1}),
                Value::Null,
            )
            .await?;
            Ok(format!("已删除线索「{}」", clue.1))
        }
        _ => Err(AppError::Validation(
            ".clue 支持 list、show、add、publish、hide、delete；写操作仅限 KP".into(),
        )),
    }
}

async fn list_clues(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
) -> Result<String, AppError> {
    let rows = visible_clues(tx, context).await?;
    if rows.is_empty() {
        return Ok(if context.is_keeper {
            "当前跑团还没有线索".into()
        } else {
            "当前没有已公开的线索".into()
        });
    }
    let list = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let title: String = row.get("title");
            let visibility: String = row.get("visibility");
            let suffix = if context.is_keeper && visibility != "public" {
                " [KP 私有]"
            } else {
                ""
            };
            format!("{}. {title}{suffix}", index + 1)
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!("「{}」线索\n{list}", context.campaign_name))
}

async fn show_clue(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    selector: &str,
) -> Result<String, AppError> {
    let rows = visible_clues(tx, context).await?;
    let row = select_clue_row(&rows, selector)?;
    let title: String = row.get("title");
    let body: String = row.get("body");
    Ok(if body.is_empty() {
        format!("线索「{title}」")
    } else {
        format!("线索「{title}」\n{body}")
    })
}

async fn find_clue(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    selector: &str,
    include_private: bool,
) -> Result<(Uuid, String), AppError> {
    let rows = sqlx::query(
        "SELECT id,title,body,visibility FROM clues WHERE campaign_id=$1 \
         AND ($2 OR visibility='public' OR discovered_at IS NOT NULL) ORDER BY created_at,id LIMIT 100",
    )
    .bind(context.campaign_id)
    .bind(include_private)
    .fetch_all(&mut **tx)
    .await
    .map_err(internal)?;
    let row = select_clue_row(&rows, selector)?;
    Ok((row.get("id"), row.get("title")))
}

async fn visible_clues(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
) -> Result<Vec<sqlx::postgres::PgRow>, AppError> {
    sqlx::query(
        "SELECT id,title,body,visibility FROM clues WHERE campaign_id=$1 \
         AND ($2 OR visibility='public' OR discovered_at IS NOT NULL) ORDER BY created_at,id LIMIT 100",
    )
    .bind(context.campaign_id)
    .bind(context.is_keeper)
    .fetch_all(&mut **tx)
    .await
    .map_err(internal)
}

fn select_clue_row<'a>(
    rows: &'a [sqlx::postgres::PgRow],
    selector: &str,
) -> Result<&'a sqlx::postgres::PgRow, AppError> {
    let selector = selector.trim();
    if selector.is_empty() {
        return Err(AppError::Validation("请指定线索序号或完整标题".into()));
    }
    if let Ok(index) = selector.parse::<usize>() {
        return rows
            .get(index.saturating_sub(1))
            .ok_or_else(|| AppError::Validation("找不到该线索序号".into()));
    }
    rows.iter()
        .find(|row| row.get::<String, _>("title") == selector)
        .ok_or_else(|| AppError::Validation("找不到该线索标题".into()))
}

async fn draw_command(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    deck_name: &str,
) -> Result<CampaignCommandOutput, AppError> {
    let deck_name = deck_name.trim();
    if deck_name.is_empty() {
        let names = sqlx::query_scalar::<_, String>(
            "SELECT name FROM decks WHERE campaign_id IS NULL OR campaign_id=$1 \
             ORDER BY (campaign_id IS NOT NULL) DESC,name LIMIT 20",
        )
        .bind(context.campaign_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(internal)?;
        if names.is_empty() {
            return Ok(CampaignCommandOutput::text(
                "当前跑团没有可用牌堆；KP 可在网页资料库中创建",
            ));
        }
        return Ok(CampaignCommandOutput::text(format!(
            "可用牌堆：{}\n使用 .draw 牌堆名 抽取",
            names.join("、")
        )));
    }
    validate_name(deck_name, "牌堆名称", 200)?;
    let candidates = sqlx::query(
        "SELECT id,name,lower(name)=lower($2) AS exact FROM decks \
         WHERE (campaign_id IS NULL OR campaign_id=$1) \
         AND position(lower($2) in lower(name))>0 \
         ORDER BY (lower(name)=lower($2)) DESC,(campaign_id IS NOT NULL) DESC,name LIMIT 6",
    )
    .bind(context.campaign_id)
    .bind(deck_name)
    .fetch_all(&mut **tx)
    .await
    .map_err(internal)?;
    if candidates.is_empty() {
        return Err(AppError::Validation(format!(
            "找不到牌堆「{deck_name}」；使用 .draw 查看可用牌堆"
        )));
    }
    if !candidates[0].get::<bool, _>("exact") && candidates.len() > 1 {
        let names = candidates
            .iter()
            .map(|row| row.get::<String, _>("name"))
            .collect::<Vec<_>>()
            .join("、");
        return Err(AppError::Validation(format!(
            "牌堆名称不明确，请输入完整名称：{names}"
        )));
    }
    let deck_id: Uuid = candidates[0].get("id");
    let draw = draw_deck_entry(tx, deck_id, Some(context.campaign_id)).await?;
    append_command_audit(
        tx,
        context,
        "deck.drawn",
        "deck",
        draw.deck_id,
        Value::Null,
        json!({
            "entry_index":draw.entry_index,
            "draw_mode":draw.draw_mode,
            "remaining_count":draw.remaining_count,
            "reshuffled":draw.reshuffled,
        }),
    )
    .await?;
    let state = match draw.remaining_count {
        Some(0) => "（本轮已抽完，下次自动洗牌）".to_owned(),
        Some(remaining) if draw.reshuffled => format!("（已重新洗牌，还剩 {remaining} 项）"),
        Some(remaining) => format!("（本轮还剩 {remaining} 项）"),
        None => String::new(),
    };
    Ok(CampaignCommandOutput {
        content: format!("牌堆「{}」{state}\n{}", draw.deck_name, draw.entry),
        image_asset_id: draw.image_asset_id,
    })
}

async fn append_command_audit(
    tx: &mut Transaction<'_, Postgres>,
    context: &CampaignContext,
    action: &str,
    resource_type: &str,
    resource_id: Uuid,
    before: Value,
    after: Value,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit_events(id,actor_id,action,resource_type,resource_id,before_value,after_value,request_id) \
         VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(Uuid::now_v7())
    .bind(context.actor_user_id)
    .bind(action)
    .bind(resource_type)
    .bind(resource_id)
    .bind(before)
    .bind(after)
    .bind(format!("qq-command:{}", context.identity_id))
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    Ok(())
}

fn ensure_keeper(context: &CampaignContext) -> Result<(), AppError> {
    if context.is_keeper {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

fn parse_assignments(input: &str) -> Result<Vec<(String, Value)>, AppError> {
    let normalized = normalize_assignment_input(input);
    let tokens = normalized.split_whitespace().collect::<Vec<_>>();
    let mut assignments = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index].trim_matches(',');
        if token.is_empty() {
            index += 1;
            continue;
        }
        if let Some((key, value)) = token.split_once('=') {
            index += 1;
            push_assignment(&mut assignments, key, value)?;
        } else if let Some(compact) = split_compact_assignments(token) {
            index += 1;
            for (key, value) in compact {
                push_assignment(&mut assignments, key, value)?;
            }
        } else if index + 2 < tokens.len() && tokens[index + 1] == "=" {
            let value = tokens[index + 2].trim_matches(',');
            index += 3;
            push_assignment(&mut assignments, token, value)?;
        } else if index + 1 < tokens.len() {
            let value = tokens[index + 1].trim_matches(',');
            index += 2;
            push_assignment(&mut assignments, token, value)?;
        } else {
            return Err(AppError::Validation(format!("属性 {token} 缺少数值")));
        }
        if assignments.len() > 64 {
            return Err(AppError::Validation("单次最多修改 64 项属性".into()));
        }
    }
    Ok(assignments)
}

fn assignments_to_map(assignments: Vec<(String, Value)>) -> Result<Map<String, Value>, AppError> {
    if assignments.len() > MAX_CHARACTER_FIELDS {
        return Err(AppError::Validation(format!(
            "单张角色卡最多保存 {MAX_CHARACTER_FIELDS} 项属性"
        )));
    }
    Ok(assignments.into_iter().collect())
}

fn push_assignment(
    assignments: &mut Vec<(String, Value)>,
    key: &str,
    value: &str,
) -> Result<(), AppError> {
    validate_field(key)?;
    if value.is_empty() {
        return Err(AppError::Validation(format!("属性 {key} 缺少数值")));
    }
    assignments.push((normalize_character_field_key(key), parse_scalar(value)?));
    Ok(())
}

fn normalize_assignment_input(input: &str) -> String {
    input
        .chars()
        .map(|character| match character {
            '０'..='９' => {
                char::from_u32(u32::from('0') + (u32::from(character) - u32::from('０')))
                    .unwrap_or(character)
            }
            '＝' | ':' | '：' => '=',
            '＋' => '+',
            '－' => '-',
            '．' => '.',
            ',' | '，' | ';' | '；' | '、' | '。' => ' ',
            other => other,
        })
        .collect()
}

fn split_compact_assignments(token: &str) -> Option<Vec<(&str, &str)>> {
    let mut assignments = Vec::new();
    let mut cursor = 0;
    while cursor < token.len() {
        let number_start = token[cursor..]
            .char_indices()
            .find_map(|(offset, character)| {
                let absolute = cursor + offset;
                if character.is_ascii_digit() {
                    return Some(absolute);
                }
                if matches!(character, '+' | '-') {
                    let next = token[absolute + character.len_utf8()..].chars().next();
                    if next.is_some_and(|value| value.is_ascii_digit() || value == '.') {
                        return Some(absolute);
                    }
                }
                None
            })?;
        if number_start == cursor {
            return None;
        }
        let key = &token[cursor..number_start];
        let mut number_end = number_start;
        let mut seen_digit = false;
        let mut seen_dot = false;
        for (offset, character) in token[number_start..].char_indices() {
            let absolute = number_start + offset;
            let accepted = if character.is_ascii_digit() {
                seen_digit = true;
                true
            } else if matches!(character, '+' | '-') && absolute == number_start {
                true
            } else if character == '.' && !seen_dot {
                seen_dot = true;
                true
            } else {
                false
            };
            if !accepted {
                break;
            }
            number_end = absolute + character.len_utf8();
        }
        if !seen_digit || number_end == number_start {
            return None;
        }
        assignments.push((key, &token[number_start..number_end]));
        cursor = number_end;
    }
    (!assignments.is_empty()).then_some(assignments)
}

fn parse_scalar(input: &str) -> Result<Value, AppError> {
    if input.chars().count() > 256 {
        return Err(AppError::Validation("单项属性值不能超过 256 字".into()));
    }
    match serde_json::from_str::<Value>(input) {
        Ok(value) if value.is_number() || value.is_boolean() || value.is_string() => Ok(value),
        Ok(Value::Null) => Err(AppError::Validation(
            "属性值不能是 null；删除属性请使用 .st del".into(),
        )),
        Ok(_) => Err(AppError::Validation(
            "属性值仅支持数字、布尔值或文本".into(),
        )),
        Err(_) => Ok(Value::String(input.to_owned())),
    }
}

fn validate_field(field: &str) -> Result<(), AppError> {
    validate_name(field, "属性名", 64)?;
    if field.contains(['.', '[', ']', '{', '}']) {
        return Err(AppError::Validation("属性名不能包含 . [ ] { } 字符".into()));
    }
    Ok(())
}

fn validate_name(value: &str, label: &str, max_chars: usize) -> Result<(), AppError> {
    let length = value.chars().count();
    if length == 0 {
        return Err(AppError::Validation(format!("{label}不能为空")));
    }
    if length > max_chars || value.chars().any(char::is_control) {
        return Err(AppError::Validation(format!(
            "{label}不能超过 {max_chars} 字且不能包含控制字符"
        )));
    }
    Ok(())
}

fn starts_with_character_assignment(arguments: &str) -> bool {
    let normalized = normalize_assignment_input(arguments);
    let mut tokens = normalized.split_whitespace();
    let Some(first) = tokens.next() else {
        return false;
    };
    if first.contains('=') || split_compact_assignments(first).is_some() {
        return true;
    }
    tokens.next().is_some_and(|second| {
        second == "="
            || second.parse::<f64>().is_ok()
            || matches!(second.to_ascii_lowercase().as_str(), "true" | "false")
    })
}

fn default_character_name(display_name: &str) -> String {
    let sanitized = display_name
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    let sanitized = one_line(&sanitized);
    let name = if sanitized.is_empty() {
        "调查员"
    } else {
        sanitized.as_str()
    };
    name.chars().take(64).collect()
}

async fn available_character_name(
    tx: &mut Transaction<'_, Postgres>,
    campaign_id: Uuid,
    preferred: &str,
) -> Result<String, AppError> {
    validate_name(preferred, "角色名", 64)?;
    for number in 1..=99 {
        let candidate = if number == 1 {
            preferred.to_owned()
        } else {
            let suffix = format!("-{number}");
            let prefix = preferred
                .chars()
                .take(64usize.saturating_sub(suffix.chars().count()))
                .collect::<String>();
            format!("{prefix}{suffix}")
        };
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM characters WHERE campaign_id=$1 AND name=$2)",
        )
        .bind(campaign_id)
        .bind(&candidate)
        .fetch_one(&mut **tx)
        .await
        .map_err(internal)?;
        if !exists {
            return Ok(candidate);
        }
    }
    Err(AppError::Conflict(
        "当前跑团中存在太多同名角色卡，请使用 .st new 角色名 创建".into(),
    ))
}

fn character_created_reply(name: &str, field_count: usize) -> String {
    let suffix = if field_count == 0 {
        String::new()
    } else {
        format!("，已写入 {field_count} 项属性")
    };
    format!("已创建角色卡 {name}{suffix}")
}

fn format_character(character: &CharacterRecord, rule_pack: BuiltinRulePack) -> String {
    let values = character.values.as_object().map_or_else(
        || "属性格式异常".into(),
        |values| {
            if values.is_empty() {
                return "暂无属性".into();
            }
            let mut entries = values
                .iter()
                .map(|(key, value)| format!("{key}={}", scalar_text(value)))
                .collect::<Vec<_>>();
            entries.sort();
            entries.join("，")
        },
    );
    let locked = if character.locked { " [已锁定]" } else { "" };
    let summary = character_stat_summary(&character.values, rule_pack);
    format!("角色卡 {}{locked}\n{summary}{values}", character.name)
}

fn character_stat_summary(values: &Value, rule_pack: BuiltinRulePack) -> String {
    if matches!(rule_pack, BuiltinRulePack::Generic) {
        return String::new();
    }
    let derived = rule_pack.derived(values);
    let direct_or_derived = |field: &str, derived_field: &str, prerequisites: &[&str]| {
        if let Some((_, value)) = character_field_value(values, field) {
            return value.as_i64();
        }
        if prerequisites
            .iter()
            .all(|field| character_field_value(values, field).is_some())
        {
            return derived.get(derived_field).and_then(Value::as_i64);
        }
        None
    };
    let entries = [
        direct_or_derived("hp", "hp_max", &["con", "siz"]).map(|value| format!("HP={value}")),
        direct_or_derived("san", "san_initial", &["pow"]).map(|value| format!("SAN={value}")),
        character_field_value(values, "dex")
            .and_then(|(_, value)| value.as_i64())
            .map(|value| format!("DEX={value}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if entries.is_empty() {
        String::new()
    } else {
        format!("摘要：{}\n", entries.join("，"))
    }
}

fn scalar_text(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}

fn normalized_display_name(value: &str) -> &str {
    let value = value.trim();
    if value.chars().count() <= 80 {
        value
    } else {
        ""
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

fn transport_text(kind: &TransportKind) -> &'static str {
    match kind {
        TransportKind::QqOfficial => "qq_official",
        TransportKind::OneBot11 => "one_bot11",
        TransportKind::Simulator => "simulator",
    }
}

fn visibility_text(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public",
        Visibility::KeeperOnly => "keeper_only",
        Visibility::Private => "private",
    }
}

fn link_code_hash(code: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(code.trim().to_ascii_uppercase().as_bytes()))
}

fn character_transfer_hash(code: &str) -> Vec<u8> {
    Sha256::digest(code.trim().to_ascii_uppercase().as_bytes()).to_vec()
}

fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let mut truncated = value
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>();
    truncated.push('…');
    truncated
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .as_deref()
        == Some("23505")
}

fn internal(error: impl std::fmt::Display) -> AppError {
    AppError::Internal(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use dice_application::{Repository, SuggestionAction, User, UserRole};
    use dice_domain::{parse_command, NormalizedChatEvent};

    fn command(input: &str) -> BotCommand {
        parse_command(input, '.').expect("valid command")
    }

    #[test]
    fn temporary_insanity_reply_includes_escape_behavior_and_duration() {
        let result = TemporaryInsanityRoll {
            symptom_roll: 7,
            duration_rounds: 8,
            symptom: dice_domain::temporary_insanity_symptom(7).unwrap(),
            secondary_table: None,
            secondary_roll: None,
            secondary_symptom: None,
        };
        let reply = format_temporary_insanity_reply("示例玩家", &result);
        assert!(reply.starts_with("示例玩家的临时疯狂：症状 1d10=7"));
        assert!(reply.contains("【逃避行为】"));
        assert!(reply.contains("抛下同伴或开走唯一交通工具"));
        assert!(reply.ends_with("这一发作会持续 1d10=8 轮。"));
    }

    #[test]
    fn temporary_insanity_reply_includes_secondary_phobia_roll() {
        let table = dice_domain::TemporaryInsanitySubtableKind::Phobia;
        let detail = dice_domain::secondary_insanity_symptom(table, 96).unwrap();
        let result = TemporaryInsanityRoll {
            symptom_roll: 9,
            duration_rounds: 5,
            symptom: dice_domain::temporary_insanity_symptom(9).unwrap(),
            secondary_table: Some(table),
            secondary_roll: Some(96),
            secondary_symptom: Some(detail),
        };
        let reply = format_temporary_insanity_reply("示例玩家", &result);
        assert!(reply.contains("【恐惧】"));
        assert!(reply.contains("恐惧症状：1d100=96"));
        assert!(reply.contains("【女巫恐惧症（Wiccaphobia）】对女巫与巫术的恐惧。"));
        assert!(reply.ends_with("这一发作会持续 1d10=5 轮。"));
    }

    #[test]
    fn parses_direct_and_compact_character_assignments() {
        let values = parse_assignments("hp=11 SAN 55 力量50 name=Alice").unwrap();
        assert_eq!(values[0], ("hp".into(), json!(11)));
        assert_eq!(values[1], ("san".into(), json!(55)));
        assert_eq!(values[2], ("力量".into(), json!(50)));
        assert_eq!(values[3], ("name".into(), json!("Alice")));
        assert!(parse_assignments("hp").is_err());
    }

    #[test]
    fn character_assignments_merge_san_case_and_keep_ph_custom() {
        let values = assignments_to_map(
            parse_assignments("San=70 san=68 ph=11 体质=55").expect("assignments should parse"),
        )
        .expect("assignments should normalize");
        assert_eq!(values.get("san"), Some(&json!(68)));
        assert_eq!(values.get("ph"), Some(&json!(11)));
        assert_eq!(values.get("体质"), Some(&json!(55)));
        assert_eq!(values.len(), 3);
    }

    #[test]
    fn parses_dense_multiline_chinese_character_sheet() {
        let values = parse_assignments(
            "力量65体质55体型64敏捷70\n\
             灵感65意志71教育90外貌60幸运70信誉50闪避70话术70斗殴90\
             射击90潜行87图书馆75聆听85神秘学6心理学60侦查80魔法90。",
        )
        .unwrap();
        let values = values.into_iter().collect::<Map<_, _>>();
        assert_eq!(values.len(), 21);
        assert_eq!(values.get("力量"), Some(&json!(65)));
        assert_eq!(values.get("灵感"), Some(&json!(65)));
        assert_eq!(values.get("神秘学"), Some(&json!(6)));
        assert_eq!(values.get("魔法"), Some(&json!(90)));

        let punctuation = parse_assignments("力量：６５，体质 = 55；敏捷70").unwrap();
        assert_eq!(punctuation[0], ("力量".into(), json!(65)));
        assert_eq!(punctuation[1], ("体质".into(), json!(55)));
        assert_eq!(punctuation[2], ("敏捷".into(), json!(70)));

        let aliases = Value::Object(values);
        assert_eq!(character_numeric_field(&aliases, "dex"), Some(70));
        assert_eq!(character_numeric_field(&aliases, "spot_hidden"), Some(80));
    }

    #[test]
    fn growth_accepts_skills_and_rejects_attributes_resources_and_derived_values() {
        for skill in [
            "侦查",
            "spot_hidden",
            "话术",
            "闪避",
            "母语",
            "会计",
            "魔法",
            "力量训练",
            "生存(沙漠)",
        ] {
            assert!(is_growth_skill_field(skill), "{skill} should be a skill");
        }
        for field in [
            "STR",
            "力量",
            "strength",
            "CON",
            "DEX",
            "HP",
            "生命值",
            "hp_max",
            "当前HP",
            "MP",
            "magic-points",
            "SAN",
            "理智",
            "san_initial",
            "SAN MAX",
            "Luck",
            "DB",
            "damage_bonus",
            "Build",
            "MOV",
            "movement_rate",
            "年龄",
            "interest_points",
            "职业技能点",
            "信用评级",
            "克苏鲁神话",
        ] {
            assert!(
                !is_growth_skill_field(field),
                "{field} must not be advanced as a skill"
            );
        }
    }

    #[test]
    fn sanity_reply_slots_keep_critical_and_fumble_separate() {
        use dice_domain::SuccessLevel;

        assert_eq!(sanity_reply_slot(SuccessLevel::Critical), "critical");
        assert_eq!(sanity_reply_slot(SuccessLevel::Extreme), "success");
        assert_eq!(sanity_reply_slot(SuccessLevel::Hard), "success");
        assert_eq!(sanity_reply_slot(SuccessLevel::Regular), "success");
        assert_eq!(sanity_reply_slot(SuccessLevel::Failure), "failure");
        assert_eq!(sanity_reply_slot(SuccessLevel::Fumble), "fumble");
        assert_eq!(sanity_reply_level(SuccessLevel::Critical), "大成功");
        assert_eq!(sanity_reply_level(SuccessLevel::Extreme), "成功");
        assert_eq!(sanity_reply_level(SuccessLevel::Failure), "失败");
        assert_eq!(sanity_reply_level(SuccessLevel::Fumble), "大失败");
    }

    #[tokio::test]
    async fn unnamed_character_sheet_uses_qq_display_name() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("default-character-name-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind("默认角色名测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'active') RETURNING id",
        )
        .bind(group_id)
        .bind("默认角色名测试团")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let first = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("first-{suffix}"),
        };
        let second = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("second-{suffix}"),
        };

        let created = repository
            .execute_campaign_command(
                &first,
                &external_group,
                "啦啦啦",
                &command("。st力量65体质55体型64敏捷70"),
            )
            .await
            .unwrap();
        assert!(created.contains("已创建角色卡 啦啦啦"));
        assert!(created.contains("4 项属性"));
        let shown = repository
            .execute_campaign_command(&first, &external_group, "啦啦啦", &command(".st show"))
            .await
            .unwrap();
        assert!(shown.contains("角色卡 啦啦啦"));
        assert!(shown.contains("力量=65"));
        assert!(shown.contains("HP=11"));
        assert!(shown.contains("DEX=70"));
        let dex_check = repository
            .execute_campaign_command(&first, &external_group, "啦啦啦", &command(".ra dex"))
            .await
            .unwrap();
        assert!(dex_check.contains("/70"));

        let duplicate_display_name = repository
            .execute_campaign_command(
                &second,
                &external_group,
                "啦啦啦",
                &command(".st new san=70"),
            )
            .await
            .unwrap();
        assert!(duplicate_display_name.contains("已创建角色卡 啦啦啦-2"));
        let names: Vec<String> =
            sqlx::query_scalar("SELECT name FROM characters WHERE campaign_id=$1 ORDER BY name")
                .bind(campaign_id)
                .fetch_all(repository.pool())
                .await
                .unwrap();
        assert_eq!(names, vec!["啦啦啦".to_owned(), "啦啦啦-2".to_owned()]);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM external_identities WHERE scope_id=$1")
            .bind(external_group)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn sanity_check_uses_wording_pool_updates_san_and_records_int_check() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("sanity-wording-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack) \
             VALUES($1,$2,'one_bot11','coc7') RETURNING id",
        )
        .bind("理智文案测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status,rule_pack) \
             VALUES($1,$2,'active','coc7') RETURNING id",
        )
        .bind(group_id)
        .bind("理智文案测试团")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let identity = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("investigator-{suffix}"),
        };
        repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "示例玩家",
                &command(".st san=65 int=65"),
            )
            .await
            .unwrap();

        let reply = repository
            .execute_campaign_command_output(
                &identity,
                &external_group,
                "示例玩家",
                &command(".sc 5/5"),
            )
            .await
            .unwrap();
        assert!(reply.content.contains("示例玩家的SanCheck:"));
        assert!(reply.content.contains("san=65-5=60"));
        assert!(reply.content.contains("智力鉴定 1d100="));

        let san: i64 = sqlx::query_scalar(
            "SELECT (values->>'san')::bigint FROM characters WHERE campaign_id=$1 LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(san, 60);
        let recorded_rolls: i64 =
            sqlx::query_scalar("SELECT count(*) FROM roll_records WHERE campaign_id=$1")
                .bind(campaign_id)
                .fetch_one(repository.pool())
                .await
                .unwrap();
        assert_eq!(recorded_rolls, 2);
        let (before, after): (Value, Value) = sqlx::query_as(
            "SELECT before_value,after_value FROM audit_events \
             WHERE resource_id=(SELECT id FROM characters WHERE campaign_id=$1 LIMIT 1) \
               AND action='character.san.apply' ORDER BY occurred_at DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(before, json!({"san":65}));
        assert_eq!(after, json!({"san":60}));

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn temporary_insanity_uses_current_character_and_records_both_d10s() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("temporary-insanity-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack) \
             VALUES($1,$2,'one_bot11','coc7') RETURNING id",
        )
        .bind("临时疯狂测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status,rule_pack) \
             VALUES($1,$2,'active','coc7') RETURNING id",
        )
        .bind(group_id)
        .bind("临时疯狂测试团")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let identity = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("investigator-{suffix}"),
        };
        repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "QQ 昵称",
                &command(".st new 林恩 san=60"),
            )
            .await
            .unwrap();

        let reply = repository
            .execute_campaign_command(&identity, &external_group, "QQ 昵称", &command("。ti"))
            .await
            .unwrap();
        assert!(reply.starts_with("林恩的临时疯狂（即时症状）：1d10="));
        assert!(reply.contains("这一发作会持续 1d10="));

        let (expression, result, algorithm): (String, Value, String) = sqlx::query_as(
            "SELECT expression,result,algorithm FROM roll_records \
             WHERE campaign_id=$1 AND expression LIKE '%temporary-insanity%' \
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert!(matches!(
            expression.as_str(),
            "coc7-temporary-insanity:1d10+1d10" | "coc7-temporary-insanity:1d10+1d100+1d10"
        ));
        assert_eq!(algorithm, "chacha20-temporary-insanity-v2");
        assert!((1..=10).contains(&result["symptom_roll"].as_u64().unwrap()));
        assert!((1..=10).contains(&result["duration_rounds"].as_u64().unwrap()));
        assert!(result["symptom_title"]
            .as_str()
            .is_some_and(|value| !value.is_empty()));
        if result["secondary_table"].is_string() {
            assert!((1..=100).contains(&result["secondary_roll"].as_u64().unwrap()));
            assert!(result["secondary"].is_object());
        } else {
            assert!(result["secondary_roll"].is_null());
            assert!(result["secondary"].is_null());
        }

        let summary_reply = repository
            .execute_campaign_command(&identity, &external_group, "QQ 昵称", &command("。li"))
            .await
            .unwrap();
        assert!(summary_reply.starts_with("林恩的疯狂发作（总结症状）：1d10="));
        assert!(summary_reply.contains("小时后恢复清醒"));
        let summary: Value = sqlx::query_scalar(
            "SELECT result FROM roll_records WHERE campaign_id=$1 \
             AND expression LIKE '%summary-insanity%' ORDER BY created_at DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert!((1..=10).contains(&summary["symptom_roll"].as_u64().unwrap()));
        assert!((1..=10).contains(&summary["duration_hours"].as_u64().unwrap()));

        let permanent_reply = repository
            .execute_campaign_command(&identity, &external_group, "QQ 昵称", &command("。pi"))
            .await
            .unwrap();
        assert!(permanent_reply.starts_with("林恩的 SAN 已降至 0，进入永久性疯狂"));
        let permanent_status: String = sqlx::query_scalar(
            "SELECT result->>'status' FROM roll_records WHERE campaign_id=$1 \
             AND expression LIKE '%permanent-insanity' ORDER BY created_at DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(permanent_status, "permanent_insanity");

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn campaign_commands_are_scoped_to_identity_and_active_campaign() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("command-test-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind("命令测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'active') RETURNING id",
        )
        .bind(group_id)
        .bind("测试团")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let alice = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("alice-{suffix}"),
        };
        let bob = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("bob-{suffix}"),
        };

        let command_event = NormalizedChatEvent {
            id: Uuid::now_v7(),
            external_event_id: format!("command-{suffix}"),
            identity: alice.clone(),
            group_id: Some(external_group.clone()),
            occurred_at: Utc::now(),
            content: ".team join".into(),
            mentions_bot: true,
            is_command: true,
            raw: json!({"sender":{"nickname":"Alice"}}),
        };
        assert!(matches!(
            repository.record_chat_event(&command_event).await.unwrap(),
            dice_application::ChatRecordOutcome::Stored(_)
        ));
        let mut ordinary_event = command_event.clone();
        ordinary_event.id = Uuid::now_v7();
        ordinary_event.external_event_id = format!("ordinary-{suffix}");
        ordinary_event.content = "ordinary chat".into();
        ordinary_event.is_command = false;
        assert!(matches!(
            repository.record_chat_event(&ordinary_event).await.unwrap(),
            dice_application::ChatRecordOutcome::Skipped(
                dice_application::ChatRecordSkipReason::RecordingDisabled
            )
        ));

        repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".team join"))
            .await
            .unwrap();
        repository
            .execute_campaign_command(
                &alice,
                &external_group,
                "Alice",
                &command(".st new Investigator hp=11 san=55"),
            )
            .await
            .unwrap();
        let shown = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".st show"))
            .await
            .unwrap();
        assert!(shown.contains("hp=11"));
        let check = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".ra hp"))
            .await
            .unwrap();
        assert!(check.contains("11"));
        let sanity = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".sc 1/1"))
            .await
            .unwrap();
        assert!(sanity.contains("san=55-1=54"));
        let stored_san: i64 = sqlx::query_scalar(
            "SELECT (values->>'san')::bigint FROM characters WHERE campaign_id=$1 AND owner_identity_id=(SELECT id FROM external_identities WHERE transport_kind='one_bot11' AND bot_id='10000' AND scope_id=$2 AND external_id=$3)",
        )
        .bind(campaign_id)
        .bind(&external_group)
        .bind(&alice.external_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(stored_san, 54);
        let roll_count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM roll_records WHERE campaign_id=$1")
                .bind(campaign_id)
                .fetch_one(repository.pool())
                .await
                .unwrap();
        assert_eq!(roll_count, 2);
        assert!(repository
            .record_roll_result(
                &alice,
                &external_group,
                "Alice",
                RecordedRoll {
                    expression: "1d1",
                    result: &json!({"expression":"1d1","value":1,"terms":[],"algorithm":"chacha20-v1"}),
                    visibility: Visibility::Public,
                    algorithm: "chacha20-v1",
                },
            )
            .await
            .unwrap());

        sqlx::query("UPDATE campaigns SET rule_pack='coc5' WHERE id=$1")
            .bind(campaign_id)
            .execute(repository.pool())
            .await
            .unwrap();
        let classic_bonus = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".rb hp"))
            .await;
        assert!(matches!(classic_bonus, Err(AppError::Validation(_))));
        sqlx::query("UPDATE campaigns SET rule_pack='coc7' WHERE id=$1")
            .bind(campaign_id)
            .execute(repository.pool())
            .await
            .unwrap();
        let bob_show = repository
            .execute_campaign_command(&bob, &external_group, "Bob", &command(".st show"))
            .await;
        assert!(matches!(bob_show, Err(AppError::Validation(_))));

        let link_reply = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".team link"))
            .await
            .unwrap();
        let link_code = link_reply
            .split_whitespace()
            .find(|value| value.starts_with("DK-"))
            .unwrap();
        repository
            .execute_campaign_command(
                &bob,
                &external_group,
                "Bob",
                &command(&format!(".team link {link_code}")),
            )
            .await
            .unwrap();
        let linked_show = repository
            .execute_campaign_command(&bob, &external_group, "Bob", &command(".st show"))
            .await
            .unwrap();
        assert!(linked_show.contains("Investigator"));
        let third = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("third-{suffix}"),
        };
        let reused = repository
            .execute_campaign_command(
                &third,
                &external_group,
                "Third",
                &command(&format!(".team link {link_code}")),
            )
            .await;
        assert!(matches!(reused, Err(AppError::Validation(_))));

        let alice_identity: Uuid = sqlx::query_scalar(
            "SELECT id FROM external_identities WHERE transport_kind='one_bot11' AND bot_id='10000' AND scope_id=$1 AND external_id=$2",
        )
        .bind(&external_group)
        .bind(&alice.external_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        sqlx::query(
            "UPDATE campaign_members SET role='keeper' WHERE campaign_id=$1 AND identity_id=$2",
        )
        .bind(campaign_id)
        .bind(alice_identity)
        .execute(repository.pool())
        .await
        .unwrap();
        let bot_off = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".bot off"))
            .await
            .unwrap();
        assert!(bot_off.contains("关闭"));
        let bot_status = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".bot status"))
            .await
            .unwrap();
        assert!(bot_status.contains("已关闭"));
        repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".bot on"))
            .await
            .unwrap();
        let bot_enabled: bool = sqlx::query_scalar("SELECT bot_enabled FROM groups WHERE id=$1")
            .bind(group_id)
            .fetch_one(repository.pool())
            .await
            .unwrap();
        assert!(bot_enabled);
        sqlx::query(
            "INSERT INTO decks(campaign_id,name,entries,draw_mode) VALUES($1,'神秘遭遇表',$2,'with_replacement')",
        )
        .bind(campaign_id)
        .bind(json!(["浓雾", "脚步声"]))
        .execute(repository.pool())
        .await
        .unwrap();
        let deck_list = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".draw"))
            .await
            .unwrap();
        assert!(deck_list.contains("神秘遭遇表"));
        let drawn = repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".draw 遭遇"))
            .await
            .unwrap();
        assert!(drawn.contains("牌堆「神秘遭遇表」"));
        assert!(drawn.contains("浓雾") || drawn.contains("脚步声"));
        sqlx::query(
            "INSERT INTO decks(campaign_id,name,entries,draw_mode) VALUES($1,'城市遭遇表',$2,'with_replacement')",
        )
        .bind(campaign_id)
        .bind(json!(["巡警"]))
        .execute(repository.pool())
        .await
        .unwrap();
        assert!(matches!(
            repository
                .execute_campaign_command(&alice, &external_group, "Alice", &command(".draw 遭遇"),)
                .await,
            Err(AppError::Validation(_))
        ));
        repository
            .execute_campaign_command(
                &alice,
                &external_group,
                "Alice",
                &command(".clue add 门钥匙 | 在书房抽屉中"),
            )
            .await
            .unwrap();
        let hidden = repository
            .execute_campaign_command(&third, &external_group, "Third", &command(".clue list"))
            .await
            .unwrap();
        assert!(!hidden.contains("门钥匙"));
        repository
            .execute_campaign_command(
                &alice,
                &external_group,
                "Alice",
                &command(".clue publish 门钥匙"),
            )
            .await
            .unwrap();
        let visible = repository
            .execute_campaign_command(&third, &external_group, "Third", &command(".clue list"))
            .await
            .unwrap();
        assert!(visible.contains("门钥匙"));
        repository
            .execute_campaign_command(&alice, &external_group, "Alice", &command(".log on"))
            .await
            .unwrap();
        let recording: bool =
            sqlx::query_scalar("SELECT recording_enabled FROM groups WHERE id=$1")
                .bind(group_id)
                .fetch_one(repository.pool())
                .await
                .unwrap();
        assert!(recording);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn linked_identity_transfers_the_actual_owners_character_to_a_third_identity() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("linked-transfer-test-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind("关联身份传递测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'active') RETURNING id",
        )
        .bind(group_id)
        .bind("关联身份传递测试团")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let owner = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("owner-{suffix}"),
        };
        let linked = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "20000".into(),
            scope_id: external_group.clone(),
            external_id: format!("linked-{suffix}"),
        };
        let recipient = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "30000".into(),
            scope_id: external_group.clone(),
            external_id: format!("recipient-{suffix}"),
        };

        repository
            .execute_campaign_command(
                &owner,
                &external_group,
                "Owner",
                &command(".st new Investigator hp=11 san=65"),
            )
            .await
            .unwrap();
        let link_reply = repository
            .execute_campaign_command(&owner, &external_group, "Owner", &command(".team link"))
            .await
            .unwrap();
        let link_code = link_reply
            .split_whitespace()
            .find(|value| value.starts_with("DK-"))
            .unwrap();
        repository
            .execute_campaign_command(
                &linked,
                &external_group,
                "Linked",
                &command(&format!(".team link {link_code}")),
            )
            .await
            .unwrap();

        let owner_identity_id: Uuid = sqlx::query_scalar(
            "SELECT id FROM external_identities WHERE transport_kind='one_bot11' \
             AND bot_id=$1 AND scope_id=$2 AND external_id=$3",
        )
        .bind(&owner.bot_id)
        .bind(&external_group)
        .bind(&owner.external_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let character_id: Uuid = sqlx::query_scalar(
            "SELECT id FROM characters WHERE campaign_id=$1 AND owner_identity_id=$2",
        )
        .bind(campaign_id)
        .bind(owner_identity_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();

        let transfer_reply = repository
            .execute_campaign_command(&linked, &external_group, "Linked", &command(".st cp"))
            .await
            .unwrap();
        let transfer_code = transfer_reply
            .split_whitespace()
            .find(|value| value.starts_with("DKC-"))
            .unwrap();
        let transfer_source_identity_id: Uuid = sqlx::query_scalar(
            "SELECT source_identity_id FROM character_transfer_codes \
             WHERE character_id=$1 AND consumed_at IS NULL",
        )
        .bind(character_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(transfer_source_identity_id, owner_identity_id);

        let received = repository
            .execute_campaign_command(
                &recipient,
                &external_group,
                "Recipient",
                &command(&format!(".st cp {transfer_code}")),
            )
            .await
            .unwrap();
        assert!(received.contains("已传递给你"));
        let recipient_identity_id: Uuid = sqlx::query_scalar(
            "SELECT id FROM external_identities WHERE transport_kind='one_bot11' \
             AND bot_id=$1 AND scope_id=$2 AND external_id=$3",
        )
        .bind(&recipient.bot_id)
        .bind(&external_group)
        .bind(&recipient.external_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let (new_owner_identity_id, consumed_by, consumed): (Uuid, Option<Uuid>, bool) =
            sqlx::query_as(
                "SELECT c.owner_identity_id,tc.consumed_by,tc.consumed_at IS NOT NULL \
                 FROM characters c JOIN character_transfer_codes tc ON tc.character_id=c.id \
                 WHERE c.id=$1",
            )
            .bind(character_id)
            .fetch_one(repository.pool())
            .await
            .unwrap();
        assert_eq!(new_owner_identity_id, recipient_identity_id);
        assert_eq!(consumed_by, Some(recipient_identity_id));
        assert!(consumed);

        assert!(matches!(
            repository
                .execute_campaign_command(&linked, &external_group, "Linked", &command(".st show"))
                .await,
            Err(AppError::Validation(_))
        ));
        let recipient_show = repository
            .execute_campaign_command(
                &recipient,
                &external_group,
                "Recipient",
                &command(".st show"),
            )
            .await
            .unwrap();
        assert!(recipient_show.contains("Investigator"));

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn group_bot_commands_work_without_campaign_and_require_authorization() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("bot-command-test-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind("群响应命令测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let identity = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("keeper-{suffix}"),
        };

        let status = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Keeper",
                &command(".bot status"),
            )
            .await
            .unwrap();
        assert!(status.contains("已开启"));
        assert!(matches!(
            repository
                .execute_campaign_command(
                    &identity,
                    &external_group,
                    "Keeper",
                    &command(".bot off"),
                )
                .await,
            Err(AppError::Forbidden)
        ));
        let key_authorized = repository
            .execute_campaign_command_output_with_bot_admin(
                &identity,
                &external_group,
                "Keeper",
                &command(".bot off"),
                true,
            )
            .await
            .unwrap();
        assert!(key_authorized.content.contains("已关闭"));
        repository
            .execute_campaign_command_output_with_bot_admin(
                &identity,
                &external_group,
                "Keeper",
                &command(".bot on"),
                true,
            )
            .await
            .unwrap();

        let user_id: Uuid = sqlx::query_scalar(
            "INSERT INTO users(username,display_name,password_hash,role) VALUES($1,$2,'test','keeper') RETURNING id",
        )
        .bind(format!("bot-keeper-{suffix}"))
        .bind("群响应测试 KP")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        sqlx::query(
            "UPDATE external_identities SET linked_user_id=$1 \
             WHERE transport_kind='one_bot11' AND bot_id=$2 AND scope_id=$3 AND external_id=$4",
        )
        .bind(user_id)
        .bind(&identity.bot_id)
        .bind(&identity.scope_id)
        .bind(&identity.external_id)
        .execute(repository.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO group_access(group_id,user_id,access_role) VALUES($1,$2,'keeper')",
        )
        .bind(group_id)
        .bind(user_id)
        .execute(repository.pool())
        .await
        .unwrap();

        let disabled = repository
            .execute_campaign_command(&identity, &external_group, "Keeper", &command(".bot off"))
            .await
            .unwrap();
        assert!(disabled.contains("已关闭"));
        let disabled_status = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Keeper",
                &command(".bot status"),
            )
            .await
            .unwrap();
        assert!(disabled_status.contains("已关闭"));
        repository
            .execute_campaign_command(&identity, &external_group, "Keeper", &command("。bot开启"))
            .await
            .unwrap();
        let enabled: bool = sqlx::query_scalar("SELECT bot_enabled FROM groups WHERE id=$1")
            .bind(group_id)
            .fetch_one(repository.pool())
            .await
            .unwrap();
        assert!(enabled);

        let audit_rows: Vec<(String, Option<Uuid>, String)> = sqlx::query_as(
            "SELECT action,actor_id,request_id FROM audit_events \
             WHERE resource_type='group' AND resource_id=$1 ORDER BY occurred_at",
        )
        .bind(group_id)
        .fetch_all(repository.pool())
        .await
        .unwrap();
        assert_eq!(audit_rows.len(), 4);
        assert_eq!(audit_rows[0].0, "group.bot.disabled");
        assert_eq!(audit_rows[1].0, "group.bot.enabled");
        assert_eq!(audit_rows[2].0, "group.bot.disabled");
        assert_eq!(audit_rows[3].0, "group.bot.enabled");
        assert!(audit_rows[..2].iter().all(|row| row.1.is_none()));
        assert!(audit_rows[2..].iter().all(|row| row.1 == Some(user_id)));
        assert!(audit_rows
            .iter()
            .all(|row| row.2.starts_with("qq-command:")));

        sqlx::query("DELETE FROM audit_events WHERE resource_type='group' AND resource_id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
        sqlx::query(
            "DELETE FROM external_identities WHERE transport_kind='one_bot11' AND scope_id=$1",
        )
        .bind(&external_group)
        .execute(repository.pool())
        .await
        .unwrap();
        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM users WHERE id=$1")
            .bind(user_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn reply_profile_command_switches_active_campaign_and_changes_wording_pool() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("reply-profile-command-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind("身份模板命令测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,'身份模板命令测试团','active') RETURNING id",
        )
        .bind(group_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let profile_id: Uuid = sqlx::query_scalar(
            "INSERT INTO reply_profiles(name,description) VALUES($1,'测试身份') RETURNING id",
        )
        .bind(format!("命令身份-{suffix}"))
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let default_profile_id: Uuid =
            sqlx::query_scalar("SELECT id FROM reply_profiles WHERE is_default LIMIT 1")
                .fetch_one(repository.pool())
                .await
                .unwrap();
        for level in [
            "critical", "extreme", "hard", "regular", "failure", "fumble",
        ] {
            sqlx::query(
                "INSERT INTO reply_templates(profile_id,event_kind,success_level,template_text,updated_by,is_default) \
                 VALUES($1,'coc_check',$2,'模板命中：{name}/{skill}/{roll}',NULL,false)",
            )
            .bind(profile_id)
            .bind(level)
            .execute(repository.pool())
            .await
            .unwrap();
        }
        let identity = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("profile-keeper-{suffix}"),
        };

        let before = repository
            .execute_campaign_command_output_with_bot_admin(
                &identity,
                &external_group,
                "模板管理员",
                &command(".persona current"),
                true,
            )
            .await
            .unwrap();
        assert!(before.content.contains("默认身份"));

        let switched = repository
            .execute_campaign_command_output_with_bot_admin(
                &identity,
                &external_group,
                "模板管理员",
                &command(&format!(".persona use 命令身份-{suffix}")),
                true,
            )
            .await
            .unwrap();
        assert!(switched.content.contains("命令身份"));
        let stored_profile: Uuid =
            sqlx::query_scalar("SELECT reply_profile_id FROM campaigns WHERE id=$1")
                .bind(campaign_id)
                .fetch_one(repository.pool())
                .await
                .unwrap();
        assert_eq!(stored_profile, profile_id);

        let check = repository
            .execute_campaign_command_output_with_bot_admin(
                &identity,
                &external_group,
                "模板管理员",
                &command(".ra hp80"),
                true,
            )
            .await
            .unwrap();
        assert!(check.content.starts_with("模板命中："));

        let listed = repository
            .execute_campaign_command_output_with_bot_admin(
                &identity,
                &external_group,
                "模板管理员",
                &command(".persona list"),
                true,
            )
            .await
            .unwrap();
        assert!(listed.content.contains("【当前】命令身份-"));

        repository
            .execute_campaign_command_output_with_bot_admin(
                &identity,
                &external_group,
                "模板管理员",
                &command(".persona reset"),
                true,
            )
            .await
            .unwrap();
        let reset_profile: Option<Uuid> =
            sqlx::query_scalar("SELECT reply_profile_id FROM campaigns WHERE id=$1")
                .bind(campaign_id)
                .fetch_one(repository.pool())
                .await
                .unwrap();
        assert_eq!(reset_profile, None);
        assert_ne!(default_profile_id, profile_id);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM reply_profiles WHERE id=$1")
            .bind(profile_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn character_management_commands_are_transactional_and_audited() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("character-command-test-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind) VALUES($1,$2,'one_bot11') RETURNING id",
        )
        .bind("角色卡命令测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status) VALUES($1,$2,'active') RETURNING id",
        )
        .bind(group_id)
        .bind("角色卡测试团")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let identity = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("investigator-{suffix}"),
        };

        for input in [".st new 调查员 hp=11 san=55", ".st new 备用卡 hp=8 san=40"] {
            repository
                .execute_campaign_command(
                    &identity,
                    &external_group,
                    "Investigator",
                    &command(input),
                )
                .await
                .unwrap();
        }
        let selected = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st use 调查员"),
            )
            .await
            .unwrap();
        assert!(selected.contains("调查员"));
        repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st set 幸运=60"),
            )
            .await
            .unwrap();
        repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st del 幸运"),
            )
            .await
            .unwrap();
        let listed = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st list"),
            )
            .await
            .unwrap();
        assert!(listed.contains("调查员（当前）"));
        let st_renamed = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st rename 临时角色名"),
            )
            .await
            .unwrap();
        assert!(st_renamed.contains("调查员"));
        assert!(st_renamed.contains("临时角色名"));
        let renamed = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".nn 主角卡"),
            )
            .await
            .unwrap();
        assert!(renamed.contains("临时角色名"));
        assert!(renamed.contains("主角卡"));

        repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st lock"),
            )
            .await
            .unwrap();
        let locked_update = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st set hp=1"),
            )
            .await;
        assert!(matches!(locked_update, Err(AppError::Conflict(_))));
        let locked_clear = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st clear confirm"),
            )
            .await;
        assert!(matches!(locked_clear, Err(AppError::Conflict(_))));

        let exported = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st export 主角卡"),
            )
            .await
            .unwrap();
        let export_json: Value =
            serde_json::from_str(exported.split_once('\n').unwrap().1).unwrap();
        assert_eq!(export_json["schema_version"], json!(1));
        assert_eq!(export_json["rule_pack"], json!("coc7"));
        assert_eq!(export_json["character"]["name"], json!("主角卡"));
        assert_eq!(export_json["character"]["locked"], json!(true));
        assert_eq!(export_json["character"]["values"]["hp"], json!(11));

        let unconfirmed_clear = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st clear"),
            )
            .await;
        assert!(matches!(unconfirmed_clear, Err(AppError::Validation(_))));

        for input in [".st unlock", ".st 清空 确认"] {
            repository
                .execute_campaign_command(
                    &identity,
                    &external_group,
                    "Investigator",
                    &command(input),
                )
                .await
                .unwrap();
        }
        let cleared = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st show"),
            )
            .await
            .unwrap();
        assert!(cleared.contains("主角卡"));
        assert!(cleared.contains("暂无属性"));
        repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st use 备用卡"),
            )
            .await
            .unwrap();
        let backup = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command(".st show"),
            )
            .await
            .unwrap();
        assert!(backup.contains("备用卡"));
        assert!(backup.contains("hp=8"));

        let audit_actions: Vec<String> = sqlx::query_scalar(
            "SELECT action FROM audit_events WHERE resource_type='character' AND resource_id IN \
             (SELECT id FROM characters WHERE campaign_id=$1) ORDER BY occurred_at",
        )
        .bind(campaign_id)
        .fetch_all(repository.pool())
        .await
        .unwrap();
        for expected in [
            "character.created",
            "character.selected",
            "character.attributes.updated",
            "character.attributes.deleted",
            "character.renamed",
            "character.locked",
            "character.exported",
            "character.unlocked",
            "character.cleared",
        ] {
            assert!(audit_actions.iter().any(|action| action == expected));
        }

        let (before, after): (Value, Value) = sqlx::query_as(
            "SELECT before_value,after_value FROM audit_events \
             WHERE action='character.attributes.updated' AND resource_id IN \
             (SELECT id FROM characters WHERE campaign_id=$1) ORDER BY occurred_at DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(before["幸运"], Value::Null);
        assert_eq!(after["幸运"], json!(60));

        let (before, after): (Value, Value) = sqlx::query_as(
            "SELECT before_value,after_value FROM audit_events \
             WHERE action='character.attributes.deleted' AND resource_id IN \
             (SELECT id FROM characters WHERE campaign_id=$1) ORDER BY occurred_at DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(before["幸运"], json!(60));
        assert_eq!(after["幸运"], Value::Null);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn explicit_check_works_without_an_active_campaign() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("context-free-check-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack) \
             VALUES($1,$2,'one_bot11','coc7') RETURNING id",
        )
        .bind("无活动团检定测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let identity = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("investigator-{suffix}"),
        };

        let reply = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Investigator",
                &command("。ra侦查80"),
            )
            .await
            .unwrap();
        assert!(reply.contains("Investigator进行的侦查鉴定结果:1d100="));
        assert!(reply.contains("/80"));
        assert!(reply.contains("未开启跑团"));
        assert!(!reply.contains("本群尚未配置进行中的跑团"));

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn character_commands_auto_create_an_active_campaign() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("auto-campaign-st-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack) \
             VALUES($1,$2,'one_bot11','coc7') RETURNING id",
        )
        .bind("自动补团测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let identity = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("investigator-{suffix}"),
        };

        let reply = repository
            .execute_campaign_command(
                &identity,
                &external_group,
                "Alice",
                &command(".st力量65体质55"),
            )
            .await
            .unwrap();
        assert!(reply.contains("Alice"));
        let active_campaigns: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM campaigns WHERE group_id=$1 AND status='active'",
        )
        .bind(group_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(active_campaigns, 1);
        let character_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM characters c JOIN campaigns p ON p.id=c.campaign_id WHERE p.group_id=$1",
        )
        .bind(group_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(character_count, 1);

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn coc_generation_library_growth_and_transfer_commands_are_audited() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let external_group = format!("coc-command-test-{suffix}");
        let group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack) \
             VALUES($1,$2,'one_bot11','coc7') RETURNING id",
        )
        .bind("COC 命令测试群")
        .bind(&external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status,rule_pack) \
             VALUES($1,$2,'active','coc7') RETURNING id",
        )
        .bind(group_id)
        .bind("COC 命令测试团")
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let source = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("source-{suffix}"),
        };
        let recipient = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: external_group.clone(),
            external_id: format!("recipient-{suffix}"),
        };

        assert!(matches!(
            repository
                .execute_campaign_command(&source, &external_group, "Alice", &command(".coc 11"),)
                .await,
            Err(AppError::Validation(_))
        ));
        let generated = repository
            .execute_campaign_command(&source, &external_group, "Alice", &command(".coc 2"))
            .await
            .unwrap();
        for label in ["STR=", "HP=", "DB=", "Build=", "MOV=", "Dodge="] {
            assert!(generated.contains(label));
        }
        let background = repository
            .execute_campaign_command(&source, &external_group, "Alice", &command(".bg"))
            .await
            .unwrap();
        assert!(background.contains("【COC7 人物背景】"));
        let trait_reply = repository
            .execute_campaign_command(&source, &external_group, "Alice", &command(".tz"))
            .await
            .unwrap();
        assert!(trait_reply.contains("【COC7 非官方特质】"));

        repository
            .execute_campaign_command(
                &source,
                &external_group,
                "Alice",
                &command(
                    ".st 侦查=0 魔法=0 力量=65 HP=11 SAN=65 幸运=70 DB=0 Build=1 MOV=9 \
                     年龄=30 信用评级=50 克苏鲁神话=0",
                ),
            )
            .await
            .unwrap();
        let explicit = repository
            .execute_campaign_command(&source, &external_group, "Alice", &command(".st get"))
            .await
            .unwrap();
        assert!(explicit.contains("不含派生值"));
        assert!(explicit.contains("侦查=0"));
        let growth = repository
            .execute_campaign_command(&source, &external_group, "Alice", &command(".en 侦查 魔法"))
            .await
            .unwrap();
        assert!(growth.contains("成长成功"));
        assert!(growth.contains("1d10="));
        assert!(growth.contains("侦查："));
        assert!(growth.contains("魔法："));
        for field in [
            "力量",
            "HP",
            "SAN",
            "幸运",
            "DB",
            "Build",
            "MOV",
            "年龄",
            "信用评级",
            "克苏鲁神话",
        ] {
            let error = repository
                .execute_campaign_command(
                    &source,
                    &external_group,
                    "Alice",
                    &command(&format!(".en {field}")),
                )
                .await
                .unwrap_err();
            assert!(matches!(error, AppError::Validation(_)), "{field}: {error}");
            assert!(error.to_string().contains("不是可成长技能"));
        }

        let transfer = repository
            .execute_campaign_command(&source, &external_group, "Alice", &command(".st cp"))
            .await
            .unwrap();
        let transfer_code = transfer
            .split_whitespace()
            .find(|value| value.starts_with("DKC-"))
            .unwrap();
        let received = repository
            .execute_campaign_command(
                &recipient,
                &external_group,
                "Bob",
                &command(&format!(".st cp {transfer_code}")),
            )
            .await
            .unwrap();
        assert!(received.contains("已传递给你"));
        let shown = repository
            .execute_campaign_command(&recipient, &external_group, "Bob", &command(".st show"))
            .await
            .unwrap();
        assert!(shown.contains("侦查="));
        let deleted = repository
            .execute_campaign_command(
                &recipient,
                &external_group,
                "Bob",
                &command(".st rm confirm"),
            )
            .await
            .unwrap();
        assert!(deleted.contains("已删除角色卡"));

        let roll_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM roll_records WHERE campaign_id=$1 AND \
             (expression LIKE '%-character-generation' OR expression LIKE '%-growth:%')",
        )
        .bind(campaign_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(roll_count, 4);
        let identity_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM external_identities WHERE transport_kind='one_bot11' \
             AND bot_id='10000' AND scope_id=$1 AND external_id IN ($2,$3)",
        )
        .bind(&external_group)
        .bind(&source.external_id)
        .bind(&recipient.external_id)
        .fetch_all(repository.pool())
        .await
        .unwrap();
        let request_ids = identity_ids
            .into_iter()
            .map(|id| format!("qq-command:{id}"))
            .collect::<Vec<_>>();
        let actions: Vec<String> = sqlx::query_scalar(
            "SELECT action FROM audit_events WHERE request_id=ANY($1) \
             AND (action='deck.drawn' OR action='character.growth.apply' \
                  OR action='character.transferred' OR action='character.deleted') \
             ORDER BY occurred_at",
        )
        .bind(&request_ids)
        .fetch_all(repository.pool())
        .await
        .unwrap();
        assert_eq!(
            actions
                .iter()
                .filter(|action| action.as_str() == "deck.drawn")
                .count(),
            2
        );
        for expected in [
            "character.growth.apply",
            "character.transferred",
            "character.deleted",
        ] {
            assert!(actions.iter().any(|action| action == expected));
        }
        let deleted_before: Value = sqlx::query_scalar(
            "SELECT before_value FROM audit_events WHERE action='character.deleted' \
             AND before_value->>'campaign_id'=$1 ORDER BY occurred_at DESC LIMIT 1",
        )
        .bind(campaign_id.to_string())
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(deleted_before["campaign_id"], json!(campaign_id));
        assert!(deleted_before["name"].is_string());
        assert!(deleted_before["values"].is_object());

        sqlx::query("DELETE FROM groups WHERE id=$1")
            .bind(group_id)
            .execute(repository.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn cross_campaign_transfer_finalizes_source_ai_suggestions() {
        let Ok(database_url) = std::env::var("DATABASE_URL") else {
            return;
        };
        let repository = PgRepository::connect(&database_url).await.unwrap();
        let suffix = Uuid::new_v4().simple().to_string();
        let source_external_group = format!("transfer-source-{suffix}");
        let target_external_group = format!("transfer-target-{suffix}");
        let source_group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack) \
             VALUES('传卡源群',$1,'one_bot11','coc7') RETURNING id",
        )
        .bind(&source_external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let target_group_id: Uuid = sqlx::query_scalar(
            "INSERT INTO groups(name,external_id,transport_kind,default_rule_pack) \
             VALUES('传卡目标群',$1,'one_bot11','coc7') RETURNING id",
        )
        .bind(&target_external_group)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let source_campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status,rule_pack) \
             VALUES($1,'源团','active','coc7') RETURNING id",
        )
        .bind(source_group_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let target_campaign_id: Uuid = sqlx::query_scalar(
            "INSERT INTO campaigns(group_id,name,status,rule_pack) \
             VALUES($1,'目标团','active','coc7') RETURNING id",
        )
        .bind(target_group_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let source = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: source_external_group.clone(),
            external_id: format!("transfer-source-user-{suffix}"),
        };
        let recipient = ExternalIdentity {
            transport: TransportKind::OneBot11,
            bot_id: "10000".into(),
            scope_id: target_external_group.clone(),
            external_id: format!("transfer-target-user-{suffix}"),
        };
        repository
            .execute_campaign_command(
                &source,
                &source_external_group,
                "Alice",
                &command(".st hp=10 san=50"),
            )
            .await
            .unwrap();
        let character_id: Uuid =
            sqlx::query_scalar("SELECT id FROM characters WHERE campaign_id=$1 AND name='Alice'")
                .bind(source_campaign_id)
                .fetch_one(repository.pool())
                .await
                .unwrap();
        let user_row = sqlx::query(
            "INSERT INTO users(username,display_name,password_hash,role) \
             VALUES($1,'AI 建议测试管理员','unused','admin') RETURNING id,created_at",
        )
        .bind(format!("transfer-ai-{suffix}"))
        .fetch_one(repository.pool())
        .await
        .unwrap();
        let admin = User {
            id: user_row.get("id"),
            username: format!("transfer-ai-{suffix}"),
            display_name: "AI 建议测试管理员".into(),
            role: UserRole::Admin,
            created_at: user_row.get("created_at"),
        };
        let pending_id = Uuid::now_v7();
        let applied_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO state_suggestions \
             (id,campaign_id,character_id,field,old_value,new_value,rationale,evidence,status,created_by,applied_by,transitioned_at) \
             VALUES($1,$2,$3,'hp','10','9','pending before transfer','[]','pending',$5,NULL,NULL), \
                   ($4,$2,$3,'san','60','50','applied before transfer','[]','applied',$5,$5,now())",
        )
        .bind(pending_id)
        .bind(source_campaign_id)
        .bind(character_id)
        .bind(applied_id)
        .bind(admin.id)
        .execute(repository.pool())
        .await
        .unwrap();

        let transfer = repository
            .execute_campaign_command(&source, &source_external_group, "Alice", &command(".st cp"))
            .await
            .unwrap();
        let transfer_code = transfer
            .split_whitespace()
            .find(|value| value.starts_with("DKC-"))
            .unwrap();
        repository
            .execute_campaign_command(
                &recipient,
                &target_external_group,
                "Bob",
                &command(&format!(".st cp {transfer_code}")),
            )
            .await
            .unwrap();

        let suggestion_rows: Vec<(Uuid, String, bool)> = sqlx::query_as(
            "SELECT id,status::text,transitioned_at IS NOT NULL FROM state_suggestions \
             WHERE id IN ($1,$2) ORDER BY id",
        )
        .bind(pending_id)
        .bind(applied_id)
        .fetch_all(repository.pool())
        .await
        .unwrap();
        assert!(suggestion_rows
            .iter()
            .any(|row| row == &(pending_id, "rejected".into(), true)));
        assert!(suggestion_rows
            .iter()
            .any(|row| row == &(applied_id, "applied".into(), true)));
        let transfer_audit: Value = sqlx::query_scalar(
            "SELECT after_value FROM audit_events \
             WHERE action='character.transferred' AND resource_id=$1 \
             ORDER BY occurred_at DESC LIMIT 1",
        )
        .bind(character_id)
        .fetch_one(repository.pool())
        .await
        .unwrap();
        assert_eq!(
            transfer_audit.pointer("/ai_suggestions/pending_rejected"),
            Some(&json!(1))
        );
        assert_eq!(
            transfer_audit.pointer("/ai_suggestions/applied_history_frozen"),
            Some(&json!(1))
        );

        let stale_pending_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO state_suggestions \
             (id,campaign_id,character_id,field,old_value,new_value,rationale,evidence,status,created_by) \
             VALUES($1,$2,$3,'hp','10','1','legacy stale suggestion','[]','pending',$4)",
        )
        .bind(stale_pending_id)
        .bind(source_campaign_id)
        .bind(character_id)
        .bind(admin.id)
        .execute(repository.pool())
        .await
        .unwrap();
        assert!(matches!(
            repository
                .transition_suggestion(&admin, stale_pending_id, SuggestionAction::Apply)
                .await,
            Err(AppError::Conflict(message))
                if message.contains("no longer belongs to the suggestion campaign")
        ));
        assert!(matches!(
            repository
                .transition_suggestion(&admin, applied_id, SuggestionAction::Revert)
                .await,
            Err(AppError::Conflict(message))
                if message.contains("no longer belongs to the suggestion campaign")
        ));
        let (campaign_id, values): (Uuid, Value) =
            sqlx::query_as("SELECT campaign_id,values FROM characters WHERE id=$1")
                .bind(character_id)
                .fetch_one(repository.pool())
                .await
                .unwrap();
        assert_eq!(campaign_id, target_campaign_id);
        assert_eq!(values["hp"], json!(10));
        assert_eq!(values["san"], json!(50));

        sqlx::query("DELETE FROM groups WHERE id IN ($1,$2)")
            .bind(source_group_id)
            .bind(target_group_id)
            .execute(repository.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM users WHERE id=$1")
            .bind(admin.id)
            .execute(repository.pool())
            .await
            .unwrap();
    }
}
