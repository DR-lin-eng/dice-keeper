use dice_application::AppError;
use dice_domain::SuccessLevel;
use rand::{CryptoRng, Rng};
use rand_chacha::{rand_core::SeedableRng, ChaCha20Rng};
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub const CHECK_TEMPLATE_VARIABLES: &[&str] = &[
    "name",
    "skill",
    "expression",
    "roll",
    "target",
    "level",
    "dice",
    "rule_pack",
];

pub const SAN_CHECK_TEMPLATE_VARIABLES: &[&str] = &[
    "name",
    "expression",
    "roll",
    "target",
    "level",
    "success_loss",
    "failure_loss",
    "loss_expression",
    "loss",
    "san_before",
    "san_after",
    "rule_pack",
];

pub const GROWTH_CHECK_TEMPLATE_VARIABLES: &[&str] = &[
    "name",
    "skill",
    "expression",
    "roll",
    "target",
    "level",
    "increase",
    "old_value",
    "new_value",
    "rule_pack",
];

pub const CHARACTER_RENAME_TEMPLATE_VARIABLES: &[&str] =
    &["name", "old_name", "new_name", "display_name"];

pub const TEMPORARY_INSANITY_TEMPLATE_VARIABLES: &[&str] = &[
    "name",
    "expression",
    "roll",
    "target",
    "level",
    "san_before",
    "loss",
    "san_after",
    "rule_pack",
];

pub const INSANITY_BOUT_TEMPLATE_VARIABLES: &[&str] = &[
    "name",
    "symptom_roll",
    "symptom_title",
    "symptom_english_title",
    "symptom_description",
    "duration",
    "duration_unit",
    "secondary_detail",
    "secondary_table",
    "secondary_roll",
    "secondary_title",
    "secondary_english_title",
    "secondary_description",
];

pub const PERMANENT_INSANITY_TEMPLATE_VARIABLES: &[&str] = &["name"];

pub const HIDDEN_ROLL_PRIVATE_RESULT_TEMPLATE_VARIABLES: &[&str] = &["name", "group_id", "result"];
pub const HIDDEN_ROLL_NOTICE_TEMPLATE_VARIABLES: &[&str] = &["name"];

pub const DEFAULT_HIDDEN_ROLL_PRIVATE_RESULT: &str = "暗骰结果（群 {group_id}）：{result}";
pub const DEFAULT_HIDDEN_ROLL_DELIVERED: &str = "{name}进行了一次暗骰，结果已通过私聊发送。";
pub const DEFAULT_HIDDEN_ROLL_DELIVERY_FAILED: &str =
    "{name}的暗骰结果无法私发，请先添加机器人好友后重试。";
pub const DEFAULT_HIDDEN_ROLL_OFFICIAL_NOTICE: &str =
    "{name}进行了一次暗骰。QQ 官方机器人暂不支持群临时会话，结果不会在群内公开；KP 可在网页工作台查看。需要机器人私发结果时，请改用 OneBot/NapCat 通道并先添加机器人好友。";

pub struct CheckReplyValues<'a> {
    pub name: &'a str,
    pub skill: &'a str,
    pub expression: &'a str,
    pub roll: u8,
    pub target: u8,
    pub level: &'a str,
    pub dice: &'a str,
    pub rule_pack: &'a str,
}

pub struct SanCheckReplyValues<'a> {
    pub name: &'a str,
    pub expression: &'a str,
    pub roll: u8,
    pub target: u8,
    pub level: &'a str,
    pub success_loss: &'a str,
    pub failure_loss: &'a str,
    pub loss_expression: &'a str,
    pub loss: i64,
    pub san_before: u8,
    pub san_after: u8,
    pub rule_pack: &'a str,
}

pub struct GrowthCheckReplyValues<'a> {
    pub name: &'a str,
    pub skill: &'a str,
    pub expression: &'a str,
    pub roll: u8,
    pub target: u8,
    pub level: &'a str,
    pub increase: u8,
    pub old_value: u8,
    pub new_value: u8,
    pub rule_pack: &'a str,
}

pub struct CharacterRenameReplyValues<'a> {
    pub name: &'a str,
    pub old_name: &'a str,
    pub new_name: &'a str,
    pub display_name: &'a str,
}

pub struct TemporaryInsanityReplyValues<'a> {
    pub name: &'a str,
    pub expression: &'a str,
    pub roll: u8,
    pub target: u8,
    pub level: &'a str,
    pub san_before: u8,
    pub loss: i64,
    pub san_after: u8,
    pub rule_pack: &'a str,
}

pub struct InsanityBoutReplyValues<'a> {
    pub name: &'a str,
    pub symptom_roll: u8,
    pub symptom_title: &'a str,
    pub symptom_english_title: &'a str,
    pub symptom_description: &'a str,
    pub duration: u8,
    pub duration_unit: &'a str,
    pub secondary_detail: &'a str,
    pub secondary_table: &'a str,
    pub secondary_roll: Option<u8>,
    pub secondary_title: &'a str,
    pub secondary_english_title: &'a str,
    pub secondary_description: &'a str,
}

pub struct HiddenRollReplyValues<'a> {
    pub name: &'a str,
    pub group_id: &'a str,
    pub result: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedReplyTemplate {
    pub template_text: String,
    pub image_asset_id: Option<Uuid>,
}

pub fn success_level_key(level: SuccessLevel) -> &'static str {
    match level {
        SuccessLevel::Critical => "critical",
        SuccessLevel::Extreme => "extreme",
        SuccessLevel::Hard => "hard",
        SuccessLevel::Regular => "regular",
        SuccessLevel::Failure => "failure",
        SuccessLevel::Fumble => "fumble",
    }
}

pub fn template_variables(event_kind: &str) -> Option<&'static [&'static str]> {
    match event_kind {
        "coc_check" => Some(CHECK_TEMPLATE_VARIABLES),
        "san_check" => Some(SAN_CHECK_TEMPLATE_VARIABLES),
        "growth_check" => Some(GROWTH_CHECK_TEMPLATE_VARIABLES),
        "character_rename" => Some(CHARACTER_RENAME_TEMPLATE_VARIABLES),
        "temporary_insanity" => Some(TEMPORARY_INSANITY_TEMPLATE_VARIABLES),
        "insanity_realtime" | "insanity_summary" => Some(INSANITY_BOUT_TEMPLATE_VARIABLES),
        "permanent_insanity" => Some(PERMANENT_INSANITY_TEMPLATE_VARIABLES),
        _ => None,
    }
}

pub fn template_variables_for_slot(
    event_kind: &str,
    result_level: &str,
) -> Option<&'static [&'static str]> {
    match (event_kind, result_level) {
        ("hidden_roll", "private_result") => Some(HIDDEN_ROLL_PRIVATE_RESULT_TEMPLATE_VARIABLES),
        ("hidden_roll", "delivered" | "delivery_failed" | "official_notice") => {
            Some(HIDDEN_ROLL_NOTICE_TEMPLATE_VARIABLES)
        }
        _ if valid_reply_slot(event_kind, result_level) => template_variables(event_kind),
        _ => None,
    }
}

pub fn valid_reply_slot(event_kind: &str, result_level: &str) -> bool {
    match event_kind {
        "coc_check" => matches!(
            result_level,
            "critical" | "extreme" | "hard" | "regular" | "failure" | "fumble"
        ),
        "san_check" => matches!(result_level, "critical" | "success" | "failure" | "fumble"),
        "growth_check" => matches!(result_level, "success" | "failure"),
        "character_rename" => result_level == "renamed",
        "temporary_insanity" => matches!(result_level, "triggered" | "avoided"),
        "insanity_realtime" | "insanity_summary" => matches!(
            result_level,
            "symptom_1"
                | "symptom_2"
                | "symptom_3"
                | "symptom_4"
                | "symptom_5"
                | "symptom_6"
                | "symptom_7"
                | "symptom_8"
                | "symptom_9"
                | "symptom_10"
        ),
        "permanent_insanity" => result_level == "permanent",
        "hidden_roll" => matches!(
            result_level,
            "private_result" | "delivered" | "delivery_failed" | "official_notice"
        ),
        _ => false,
    }
}

pub fn random_template_index<R: Rng + CryptoRng>(length: usize, rng: &mut R) -> Option<usize> {
    (length > 0).then(|| rng.gen_range(0..length))
}

pub fn validate_reply_template(event_kind: &str, template: &str) -> Result<(), AppError> {
    let variables = template_variables(event_kind)
        .ok_or_else(|| AppError::Validation("不支持的回复文案事件".into()))?;
    validate_template(template, variables)
}

pub fn validate_reply_template_for_slot(
    event_kind: &str,
    result_level: &str,
    template: &str,
) -> Result<(), AppError> {
    let variables = template_variables_for_slot(event_kind, result_level)
        .ok_or_else(|| AppError::Validation("不支持的回复文案事件或结果档位".into()))?;
    validate_template(template, variables)
}

pub fn validate_check_reply_template(template: &str) -> Result<(), AppError> {
    validate_reply_template("coc_check", template)
}

fn validate_template(template: &str, variables: &[&str]) -> Result<(), AppError> {
    let count = template.chars().count();
    if !(1..=1_500).contains(&count) || template.chars().any(|value| value == '\0') {
        return Err(AppError::Validation(
            "回复文案必须为 1 到 1500 个字符且不能包含空字符".into(),
        ));
    }
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let before = &rest[..open];
        if before.contains('}') {
            return Err(AppError::Validation("回复文案包含不匹配的花括号".into()));
        }
        let after_open = &rest[open + 1..];
        let close = after_open
            .find('}')
            .ok_or_else(|| AppError::Validation("回复文案包含未闭合的变量".into()))?;
        let variable = &after_open[..close];
        if !variables.contains(&variable) {
            return Err(AppError::Validation(format!(
                "当前文案类型不支持变量：{{{variable}}}"
            )));
        }
        rest = &after_open[close + 1..];
    }
    if rest.contains('}') {
        return Err(AppError::Validation("回复文案包含不匹配的花括号".into()));
    }
    Ok(())
}

fn render_template(
    event_kind: &str,
    template: &str,
    mut value: impl FnMut(&str) -> String,
) -> Result<String, AppError> {
    validate_reply_template(event_kind, template)?;
    let mut output = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        output.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let close = after_open
            .find('}')
            .ok_or_else(|| AppError::Validation("回复文案包含未闭合的变量".into()))?;
        output.push_str(&value(&after_open[..close]));
        rest = &after_open[close + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

fn render_template_for_slot(
    event_kind: &str,
    result_level: &str,
    template: &str,
    mut value: impl FnMut(&str) -> String,
) -> Result<String, AppError> {
    validate_reply_template_for_slot(event_kind, result_level, template)?;
    let mut output = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        output.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let close = after_open
            .find('}')
            .ok_or_else(|| AppError::Validation("回复文案包含未闭合的变量".into()))?;
        output.push_str(&value(&after_open[..close]));
        rest = &after_open[close + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

pub fn default_hidden_roll_template(result_level: &str) -> Option<&'static str> {
    match result_level {
        "private_result" => Some(DEFAULT_HIDDEN_ROLL_PRIVATE_RESULT),
        "delivered" => Some(DEFAULT_HIDDEN_ROLL_DELIVERED),
        "delivery_failed" => Some(DEFAULT_HIDDEN_ROLL_DELIVERY_FAILED),
        "official_notice" => Some(DEFAULT_HIDDEN_ROLL_OFFICIAL_NOTICE),
        _ => None,
    }
}

pub fn render_hidden_roll_reply_template(
    template: &str,
    result_level: &str,
    values: &HiddenRollReplyValues<'_>,
) -> Result<String, AppError> {
    render_template_for_slot(
        "hidden_roll",
        result_level,
        template,
        |variable| match variable {
            "name" => values.name.to_owned(),
            "group_id" => values.group_id.to_owned(),
            "result" => values.result.to_owned(),
            _ => unreachable!("template was validated"),
        },
    )
}

pub async fn default_reply_profile_id(pool: &PgPool) -> Result<Uuid, AppError> {
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM reply_profiles WHERE is_default LIMIT 1")
        .fetch_one(pool)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))
}

pub async fn select_reply_template_for_profile(
    pool: &PgPool,
    profile_id: Uuid,
    event_kind: &str,
    result_level: &str,
) -> Result<Option<SelectedReplyTemplate>, AppError> {
    let rows = sqlx::query(
        "SELECT template_text,image_asset_id FROM reply_templates \
         WHERE profile_id=$1 AND event_kind=$2 AND success_level=$3 AND enabled \
           AND (NOT is_default OR NOT EXISTS (\
             SELECT 1 FROM reply_templates custom \
             WHERE custom.profile_id=reply_templates.profile_id \
               AND custom.event_kind=reply_templates.event_kind \
               AND custom.success_level=reply_templates.success_level \
               AND custom.enabled AND NOT custom.is_default\
           )) \
         ORDER BY position,created_at,id",
    )
    .bind(profile_id)
    .bind(event_kind)
    .bind(result_level)
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    let mut rng = ChaCha20Rng::from_entropy();
    let Some(index) = random_template_index(rows.len(), &mut rng) else {
        return Ok(None);
    };
    let Some(row) = rows.get(index) else {
        return Ok(None);
    };
    Ok(Some(SelectedReplyTemplate {
        template_text: row.get("template_text"),
        image_asset_id: row.try_get("image_asset_id").unwrap_or(None),
    }))
}

/// Select from the site default profile for legacy callers.
pub async fn select_reply_template(
    pool: &PgPool,
    event_kind: &str,
    result_level: &str,
) -> Result<Option<SelectedReplyTemplate>, AppError> {
    let profile_id = default_reply_profile_id(pool).await?;
    select_reply_template_for_profile(pool, profile_id, event_kind, result_level).await
}

pub fn render_check_reply_template(
    template: &str,
    values: &CheckReplyValues<'_>,
) -> Result<String, AppError> {
    render_template("coc_check", template, |variable| match variable {
        "name" => values.name.to_owned(),
        "skill" => values.skill.to_owned(),
        "expression" => values.expression.to_owned(),
        "roll" => values.roll.to_string(),
        "target" => values.target.to_string(),
        "level" => values.level.to_owned(),
        "dice" => values.dice.to_owned(),
        "rule_pack" => values.rule_pack.to_owned(),
        _ => unreachable!("template was validated"),
    })
}

pub fn render_san_check_reply_template(
    template: &str,
    values: &SanCheckReplyValues<'_>,
) -> Result<String, AppError> {
    render_template("san_check", template, |variable| match variable {
        "name" => values.name.to_owned(),
        "expression" => values.expression.to_owned(),
        "roll" => values.roll.to_string(),
        "target" => values.target.to_string(),
        "level" => values.level.to_owned(),
        "success_loss" => values.success_loss.to_owned(),
        "failure_loss" => values.failure_loss.to_owned(),
        "loss_expression" => values.loss_expression.to_owned(),
        "loss" => values.loss.to_string(),
        "san_before" => values.san_before.to_string(),
        "san_after" => values.san_after.to_string(),
        "rule_pack" => values.rule_pack.to_owned(),
        _ => unreachable!("template was validated"),
    })
}

pub fn render_growth_check_reply_template(
    template: &str,
    values: &GrowthCheckReplyValues<'_>,
) -> Result<String, AppError> {
    render_template("growth_check", template, |variable| match variable {
        "name" => values.name.to_owned(),
        "skill" => values.skill.to_owned(),
        "expression" => values.expression.to_owned(),
        "roll" => values.roll.to_string(),
        "target" => values.target.to_string(),
        "level" => values.level.to_owned(),
        "increase" => values.increase.to_string(),
        "old_value" => values.old_value.to_string(),
        "new_value" => values.new_value.to_string(),
        "rule_pack" => values.rule_pack.to_owned(),
        _ => unreachable!("template was validated"),
    })
}

pub fn render_character_rename_reply_template(
    template: &str,
    values: &CharacterRenameReplyValues<'_>,
) -> Result<String, AppError> {
    render_template("character_rename", template, |variable| match variable {
        "name" => values.name.to_owned(),
        "old_name" => values.old_name.to_owned(),
        "new_name" => values.new_name.to_owned(),
        "display_name" => values.display_name.to_owned(),
        _ => unreachable!("template was validated"),
    })
}

pub fn render_temporary_insanity_reply_template(
    template: &str,
    values: &TemporaryInsanityReplyValues<'_>,
) -> Result<String, AppError> {
    render_template("temporary_insanity", template, |variable| match variable {
        "name" => values.name.to_owned(),
        "expression" => values.expression.to_owned(),
        "roll" => values.roll.to_string(),
        "target" => values.target.to_string(),
        "level" => values.level.to_owned(),
        "san_before" => values.san_before.to_string(),
        "loss" => values.loss.to_string(),
        "san_after" => values.san_after.to_string(),
        "rule_pack" => values.rule_pack.to_owned(),
        _ => unreachable!("template was validated"),
    })
}

pub fn render_insanity_bout_reply_template(
    event_kind: &str,
    template: &str,
    values: &InsanityBoutReplyValues<'_>,
) -> Result<String, AppError> {
    render_template(event_kind, template, |variable| match variable {
        "name" => values.name.to_owned(),
        "symptom_roll" => values.symptom_roll.to_string(),
        "symptom_title" => values.symptom_title.to_owned(),
        "symptom_english_title" => values.symptom_english_title.to_owned(),
        "symptom_description" => values.symptom_description.to_owned(),
        "duration" => values.duration.to_string(),
        "duration_unit" => values.duration_unit.to_owned(),
        "secondary_detail" => values.secondary_detail.to_owned(),
        "secondary_table" => values.secondary_table.to_owned(),
        "secondary_roll" => values
            .secondary_roll
            .map(|roll| roll.to_string())
            .unwrap_or_default(),
        "secondary_title" => values.secondary_title.to_owned(),
        "secondary_english_title" => values.secondary_english_title.to_owned(),
        "secondary_description" => values.secondary_description.to_owned(),
        _ => unreachable!("template was validated"),
    })
}

pub fn render_permanent_insanity_reply_template(
    template: &str,
    name: &str,
) -> Result<String, AppError> {
    render_template("permanent_insanity", template, |variable| match variable {
        "name" => name.to_owned(),
        _ => unreachable!("template was validated"),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rand::SeedableRng;
    use rand_chacha::ChaCha20Rng;

    use super::*;

    #[test]
    fn renders_the_requested_hard_success_style() {
        let rendered = render_check_reply_template(
            "{name}进行的{skill}鉴定结果:{expression}={roll}/{target} 【{level}】这不是还挺能干的吗？我有改观。",
            &CheckReplyValues {
                name: "示例玩家",
                skill: "侦查",
                expression: "1d100",
                roll: 39,
                target: 80,
                level: "困难成功",
                dice: "",
                rule_pack: "COC 7版",
            },
        )
        .unwrap();
        assert_eq!(
            rendered,
            "示例玩家进行的侦查鉴定结果:1d100=39/80 【困难成功】这不是还挺能干的吗？我有改观。"
        );
    }

    #[test]
    fn renders_san_and_temporary_insanity_values() {
        let san = render_san_check_reply_template(
            "{name}的SanCheck: {roll}/{target} 【{level}】损失{loss}，SAN {san_before}->{san_after}",
            &SanCheckReplyValues {
                name: "示例玩家",
                expression: "1d100",
                roll: 66,
                target: 65,
                level: "失败",
                success_loss: "0",
                failure_loss: "1d6",
                loss_expression: "1d6",
                loss: 5,
                san_before: 65,
                san_after: 60,
                rule_pack: "COC 7版",
            },
        )
        .unwrap();
        assert_eq!(san, "示例玩家的SanCheck: 66/65 【失败】损失5，SAN 65->60");

        let insanity = render_temporary_insanity_reply_template(
            "智力鉴定 {expression}={roll}/{target} 【{level}】临时疯狂，SAN={san_after}",
            &TemporaryInsanityReplyValues {
                name: "示例玩家",
                expression: "1d100",
                roll: 40,
                target: 65,
                level: "成功",
                san_before: 65,
                loss: 5,
                san_after: 60,
                rule_pack: "COC 7版",
            },
        )
        .unwrap();
        assert_eq!(insanity, "智力鉴定 1d100=40/65 【成功】临时疯狂，SAN=60");
    }

    #[test]
    fn renders_growth_check_values() {
        let rendered = render_growth_check_reply_template(
            "{name}的{skill}成长鉴定：{expression}={roll}/{target} 【{level}】\
             1d10={increase}，{old_value}→{new_value}（{rule_pack}）",
            &GrowthCheckReplyValues {
                name: "雾灯小姐",
                skill: "侦查",
                expression: "1d100",
                roll: 96,
                target: 80,
                level: "成长成功",
                increase: 7,
                old_value: 80,
                new_value: 87,
                rule_pack: "COC 7版",
            },
        )
        .unwrap();
        assert_eq!(
            rendered,
            "雾灯小姐的侦查成长鉴定：1d100=96/80 【成长成功】1d10=7，80→87（COC 7版）"
        );
    }

    #[test]
    fn renders_character_rename_values() {
        let rendered = render_character_rename_reply_template(
            "{display_name}将{name}从{old_name}改名为{new_name}",
            &CharacterRenameReplyValues {
                name: "雾灯小姐",
                old_name: "调查员",
                new_name: "雾灯小姐",
                display_name: "Alice",
            },
        )
        .unwrap();
        assert_eq!(rendered, "Alice将雾灯小姐从调查员改名为雾灯小姐");
    }

    #[test]
    fn validates_variables_per_event_and_slots() {
        assert!(validate_check_reply_template("{script}").is_err());
        assert!(validate_check_reply_template("{name").is_err());
        assert!(validate_check_reply_template("name}").is_err());
        assert!(validate_reply_template("san_check", "{san_after}").is_ok());
        assert!(validate_reply_template("coc_check", "{san_after}").is_err());
        assert!(validate_reply_template("growth_check", "{old_value}->{new_value}").is_ok());
        assert!(validate_reply_template("growth_check", "{san_after}").is_err());
        assert!(valid_reply_slot("san_check", "critical"));
        assert!(valid_reply_slot("san_check", "fumble"));
        assert!(valid_reply_slot("growth_check", "success"));
        assert!(valid_reply_slot("growth_check", "failure"));
        assert!(valid_reply_slot("character_rename", "renamed"));
        assert!(!valid_reply_slot("character_rename", "success"));
        assert!(valid_reply_slot("temporary_insanity", "triggered"));
        assert!(!valid_reply_slot("temporary_insanity", "critical"));
        assert!(valid_reply_slot("hidden_roll", "private_result"));
        assert!(valid_reply_slot("hidden_roll", "official_notice"));
        assert!(validate_reply_template_for_slot(
            "hidden_roll",
            "private_result",
            "{name}在群{group_id}的结果：{result}"
        )
        .is_ok());
        assert!(
            validate_reply_template_for_slot("hidden_roll", "delivered", "{name}完成暗骰").is_ok()
        );
        assert!(validate_reply_template_for_slot(
            "hidden_roll",
            "delivered",
            "{name}的结果是{result}"
        )
        .is_err());
        assert!(validate_reply_template_for_slot(
            "hidden_roll",
            "official_notice",
            "群{group_id}已暗骰"
        )
        .is_err());
    }

    #[test]
    fn renders_hidden_roll_values_without_widening_group_notice_variables() {
        let values = HiddenRollReplyValues {
            name: "示例玩家",
            group_id: "10001",
            result: "侦查：1d100=39",
        };
        assert_eq!(
            render_hidden_roll_reply_template(
                "{name}在群 {group_id} 的暗骰结果：{result}",
                "private_result",
                &values,
            )
            .unwrap(),
            "示例玩家在群 10001 的暗骰结果：侦查：1d100=39"
        );
        assert_eq!(
            render_hidden_roll_reply_template("{name}完成了一次暗骰。", "delivered", &values,)
                .unwrap(),
            "示例玩家完成了一次暗骰。"
        );
    }

    #[test]
    fn validates_and_renders_insanity_bout_templates() {
        let template = "{name}：{symptom_roll}【{symptom_title}】{symptom_description}{secondary_detail}，持续 {duration}{duration_unit}";
        assert!(
            validate_reply_template_for_slot("insanity_summary", "symptom_9", template).is_ok()
        );
        assert!(
            validate_reply_template_for_slot("insanity_summary", "symptom_11", template).is_err()
        );
        let rendered = render_insanity_bout_reply_template(
            "insanity_summary",
            template,
            &InsanityBoutReplyValues {
                name: "林恩",
                symptom_roll: 9,
                symptom_title: "恐惧",
                symptom_english_title: "Phobia",
                symptom_description: "患上一种新的恐惧症。",
                duration: 5,
                duration_unit: "小时",
                secondary_detail: "\n恐惧症状：1d100=96【女巫恐惧症】",
                secondary_table: "恐惧症状",
                secondary_roll: Some(96),
                secondary_title: "女巫恐惧症",
                secondary_english_title: "Wiccaphobia",
                secondary_description: "对女巫与巫术的恐惧。",
            },
        )
        .unwrap();
        assert!(rendered.contains("女巫恐惧症"));
        assert!(rendered.contains("持续 5小时"));
        assert_eq!(
            render_permanent_insanity_reply_template(
                "{name}的 SAN 已归零，进入永久性疯狂。",
                "林恩"
            )
            .unwrap(),
            "林恩的 SAN 已归零，进入永久性疯狂。"
        );
    }

    #[test]
    fn template_pool_selection_is_bounded_and_varies() {
        let mut rng = ChaCha20Rng::seed_from_u64(27);
        assert_eq!(random_template_index(0, &mut rng), None);
        let choices = (0..64)
            .map(|_| random_template_index(4, &mut rng).unwrap())
            .collect::<BTreeSet<_>>();
        assert!(choices.len() > 1);
        assert!(choices.iter().all(|choice| *choice < 4));
    }
}
