use rand::{CryptoRng, Rng};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::dice::{roll, DiceError, DiceLimits, RollOutcome};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SuccessLevel {
    Fumble,
    Failure,
    Regular,
    Hard,
    Extreme,
    Critical,
}

const COC_CRITICAL_MAX: u8 = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckResult {
    pub roll: u8,
    pub target: u8,
    pub level: SuccessLevel,
    pub selected_tens: Option<u8>,
    pub candidates: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SanResult {
    pub check: CheckResult,
    pub loss: RollOutcome,
    pub remaining: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrowthResult {
    pub check_roll: u8,
    pub improved: bool,
    pub increase: u8,
    pub new_value: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GeneratedCharacter {
    pub rule_pack: String,
    pub values: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterField {
    pub key: &'static str,
    pub label: &'static str,
    pub minimum: i32,
    pub maximum: i32,
    pub required: bool,
}

pub trait RulePack: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn fields(&self) -> Vec<CharacterField>;
    fn check(&self, roll: u8, target: u8) -> CheckResult;
    fn supports_bonus_dice(&self) -> bool {
        false
    }
    fn derived(&self, values: &Value) -> Value;
}

#[derive(Debug, Clone, Copy)]
pub enum BuiltinRulePack {
    Generic,
    Coc5,
    Coc6,
    Coc7,
}

impl BuiltinRulePack {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "generic" => Some(Self::Generic),
            "coc5" => Some(Self::Coc5),
            "coc6" => Some(Self::Coc6),
            "coc7" => Some(Self::Coc7),
            _ => None,
        }
    }
}

pub fn canonical_character_field(field: &str) -> Option<&'static str> {
    match field.trim().to_ascii_lowercase().as_str() {
        "str" | "力量" => Some("str"),
        "con" | "体质" => Some("con"),
        "siz" | "体型" => Some("siz"),
        "dex" | "敏捷" => Some("dex"),
        "app" | "外貌" => Some("app"),
        "int" | "智力" | "灵感" => Some("int"),
        "pow" | "意志" => Some("pow"),
        "edu" | "教育" => Some("edu"),
        "luck" | "幸运" => Some("luck"),
        "age" | "年龄" => Some("age"),
        "san" | "理智" | "理智值" => Some("san"),
        "hp" | "生命" | "生命值" | "体力" => Some("hp"),
        "mp" | "魔法值" | "魔法点" => Some("mp"),
        "db" | "damage_bonus" | "伤害加值" | "伤害奖励" => Some("damage_bonus"),
        "build" | "体格" => Some("build"),
        "mov" | "move" | "移动" | "移动力" => Some("move"),
        "native_language" | "own_language" | "language_own" | "母语" => Some("native_language"),
        "interest_points" | "兴趣点" | "兴趣技能点" => Some("interest_points"),
        "credit_rating" | "信誉" | "信用" | "信用评级" => Some("credit_rating"),
        "dodge" | "闪避" => Some("dodge"),
        "fast_talk" | "话术" | "快速交谈" => Some("fast_talk"),
        "brawl" | "斗殴" | "格斗" => Some("brawl"),
        "firearms" | "射击" => Some("firearms"),
        "stealth" | "潜行" => Some("stealth"),
        "library_use" | "图书馆" | "图书馆使用" => Some("library_use"),
        "listen" | "聆听" => Some("listen"),
        "occult" | "神秘学" => Some("occult"),
        "psychology" | "心理学" => Some("psychology"),
        "spot_hidden" | "侦查" => Some("spot_hidden"),
        "cthulhu_mythos" | "克苏鲁神话" | "克苏鲁" => Some("cthulhu_mythos"),
        _ => None,
    }
}

/// Normalize ASCII aliases while keeping Chinese labels readable in the sheet.
///
/// For example, San and SAN both become san. Chinese labels and unrelated
/// custom fields remain unchanged, so existing sheets do not unexpectedly
/// switch languages or reinterpret user-defined values.
pub fn normalize_character_field_key(field: &str) -> String {
    let trimmed = field.trim();
    canonical_character_field(trimmed)
        .filter(|canonical| trimmed.is_ascii() && trimmed.eq_ignore_ascii_case(canonical))
        .map(str::to_owned)
        .unwrap_or_else(|| trimmed.to_owned())
}

/// Merge case-insensitive ASCII aliases without overwriting an exact
/// canonical value. This is used at API boundaries and when loading legacy
/// sheets that may already contain both san and San.
pub fn normalize_character_values(values: &Value) -> Value {
    let Some(object) = values.as_object() else {
        return values.clone();
    };
    let mut normalized: BTreeMap<String, (u8, Value)> = BTreeMap::new();
    for (key, value) in object {
        let normalized_key = normalize_character_field_key(key);
        let priority = if key == &normalized_key {
            3
        } else if key.eq_ignore_ascii_case(&normalized_key) {
            2
        } else {
            1
        };
        let should_replace = normalized
            .get(&normalized_key)
            .is_none_or(|(existing_priority, _)| priority > *existing_priority);
        if should_replace {
            normalized.insert(normalized_key, (priority, value.clone()));
        }
    }
    Value::Object(
        normalized
            .into_iter()
            .map(|(key, (_, value))| (key, value))
            .collect(),
    )
}

pub fn character_field_matches(left: &str, right: &str) -> bool {
    if left.eq_ignore_ascii_case(right) {
        return true;
    }
    matches!(
        (canonical_character_field(left), canonical_character_field(right)),
        (Some(left), Some(right)) if left == right
    )
}

pub fn character_field_value<'a>(values: &'a Value, field: &str) -> Option<(&'a str, &'a Value)> {
    let object = values.as_object()?;
    let normalized_field = normalize_character_field_key(field);
    if let Some((key, value)) = object.get_key_value(&normalized_field) {
        return Some((key.as_str(), value));
    }
    object
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(&normalized_field))
        .or_else(|| {
            object.iter().find(|(key, _)| {
                normalize_character_field_key(key) == normalized_field
                    || character_field_matches(key, field)
            })
        })
        .map(|(key, value)| (key.as_str(), value))
}

fn character_i64(values: &Value, field: &str) -> i64 {
    character_field_value(values, field)
        .and_then(|(_, value)| value.as_i64())
        .unwrap_or(0)
}

fn coc_field(key: &'static str, label: &'static str, required: bool) -> CharacterField {
    CharacterField {
        key,
        label,
        minimum: 0,
        maximum: 999,
        required,
    }
}

fn coc_fields(pack: BuiltinRulePack) -> Vec<CharacterField> {
    let mut fields = [
        ("str", "力量"),
        ("con", "体质"),
        ("siz", "体型"),
        ("dex", "敏捷"),
        ("app", "外貌"),
        ("int", "智力"),
        ("pow", "意志"),
        ("edu", "教育"),
    ]
    .into_iter()
    .map(|(key, label)| coc_field(key, label, true))
    .collect::<Vec<_>>();
    fields.extend([
        coc_field("luck", "幸运", matches!(pack, BuiltinRulePack::Coc7)),
        coc_field("age", "年龄", false),
        coc_field("san", "理智", false),
        coc_field("hp", "生命值", false),
        coc_field("mp", "魔法点", false),
        coc_field("credit_rating", "信用评级", false),
        coc_field("dodge", "闪避", false),
        coc_field("cthulhu_mythos", "克苏鲁神话", false),
        coc_field("native_language", "母语", false),
    ]);
    fields
}

fn coc7_damage_bonus_and_build(strength_and_size: i64) -> (String, i64) {
    match strength_and_size {
        ..=64 => ("-2".into(), -2),
        65..=84 => ("-1".into(), -1),
        85..=124 => ("0".into(), 0),
        125..=164 => ("1d4".into(), 1),
        165..=204 => ("1d6".into(), 2),
        _ => {
            let build = 3 + strength_and_size.saturating_sub(205) / 80;
            (format!("{}d6", build - 1), build)
        }
    }
}

fn coc7_move(strength: i64, dexterity: i64, size: i64, age: i64) -> i64 {
    let base = if strength > size && dexterity > size {
        9
    } else if strength < size && dexterity < size {
        7
    } else {
        8
    };
    let age_penalty = match age {
        40..=49 => 1,
        50..=59 => 2,
        60..=69 => 3,
        70..=79 => 4,
        80.. => 5,
        _ => 0,
    };
    base - age_penalty
}

impl RulePack for BuiltinRulePack {
    fn id(&self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Coc5 => "coc5",
            Self::Coc6 => "coc6",
            Self::Coc7 => "coc7",
        }
    }

    fn display_name(&self) -> &'static str {
        match self {
            Self::Generic => "通用骰",
            Self::Coc5 => "COC 5版",
            Self::Coc6 => "COC 6版",
            Self::Coc7 => "COC 7版",
        }
    }

    fn fields(&self) -> Vec<CharacterField> {
        match self {
            Self::Generic => vec![CharacterField {
                key: "value",
                label: "数值",
                minimum: 0,
                maximum: 1_000_000,
                required: false,
            }],
            pack => coc_fields(*pack),
        }
    }

    fn check(&self, roll_value: u8, target: u8) -> CheckResult {
        let roll_value = roll_value.clamp(1, 100);
        let target = target.min(100);
        let level = match self {
            Self::Coc7 => coc7_level(roll_value, target),
            Self::Coc5 | Self::Coc6 => classic_level(roll_value, target),
            Self::Generic => {
                if roll_value <= target {
                    SuccessLevel::Regular
                } else {
                    SuccessLevel::Failure
                }
            }
        };
        CheckResult {
            roll: roll_value,
            target,
            level,
            selected_tens: None,
            candidates: vec![roll_value],
        }
    }

    fn supports_bonus_dice(&self) -> bool {
        matches!(self, Self::Coc7)
    }

    fn derived(&self, values: &Value) -> Value {
        if matches!(self, Self::Generic) {
            return json!({});
        }
        let get = |key: &str| character_i64(values, key);
        let is_coc7 = matches!(self, Self::Coc7);
        let hp = if is_coc7 {
            (get("con") + get("siz")) / 10
        } else {
            (get("con") + get("siz") + 1) / 2
        };
        let mp = if is_coc7 { get("pow") / 5 } else { get("pow") };
        let san_initial = if is_coc7 { get("pow") } else { get("pow") * 5 };
        let san_max = (99_i64.saturating_sub(get("cthulhu_mythos"))).clamp(0, 99);
        if is_coc7 {
            let strength = get("str");
            let size = get("siz");
            let (damage_bonus, build) = coc7_damage_bonus_and_build(strength.saturating_add(size));
            let movement = coc7_move(strength, get("dex"), size, get("age"));
            json!({
                "hp_max": hp,
                "mp_max": mp,
                "san_initial": san_initial,
                "san_max": san_max,
                "db": damage_bonus,
                "damage_bonus": damage_bonus,
                "build": build,
                "mov": movement,
                "move": movement,
                "dodge": get("dex") / 2,
                "native_language": get("edu"),
                "interest_points": get("int").saturating_mul(2)
            })
        } else {
            json!({
                "hp_max": hp,
                "mp_max": mp,
                "san_initial": san_initial,
                "san_max": san_max,
                "luck": get("pow").saturating_mul(5)
            })
        }
    }
}

fn is_fumble(roll_value: u8, target: u8) -> bool {
    roll_value == 100 || (target < 50 && roll_value >= 96)
}

fn classic_level(roll_value: u8, target: u8) -> SuccessLevel {
    if roll_value <= COC_CRITICAL_MAX {
        SuccessLevel::Critical
    } else if is_fumble(roll_value, target) {
        SuccessLevel::Fumble
    } else if roll_value <= (target / 5).max(1) {
        SuccessLevel::Extreme
    } else if roll_value <= target {
        SuccessLevel::Regular
    } else {
        SuccessLevel::Failure
    }
}

fn coc7_level(roll_value: u8, target: u8) -> SuccessLevel {
    if roll_value <= COC_CRITICAL_MAX {
        SuccessLevel::Critical
    } else if is_fumble(roll_value, target) {
        SuccessLevel::Fumble
    } else if roll_value <= (target / 5).max(1) {
        SuccessLevel::Extreme
    } else if roll_value <= (target / 2).max(1) {
        SuccessLevel::Hard
    } else if roll_value <= target {
        SuccessLevel::Regular
    } else {
        SuccessLevel::Failure
    }
}

pub fn roll_check<R: Rng + CryptoRng>(
    pack: BuiltinRulePack,
    target: u8,
    rng: &mut R,
) -> CheckResult {
    let roll_value = rng.gen_range(1..=100);
    pack.check(roll_value, target)
}

pub fn roll_coc7_bonus<R: Rng + CryptoRng>(target: u8, bonus: i8, rng: &mut R) -> CheckResult {
    let ones = rng.gen_range(0..=9);
    let count = bonus.unsigned_abs().clamp(1, 5);
    let mut candidates = Vec::with_capacity(count as usize + 1);
    for _ in 0..=count {
        let tens = rng.gen_range(0..=9);
        let value = if tens == 0 && ones == 0 {
            100
        } else {
            tens * 10 + ones
        };
        candidates.push(value);
    }
    let selected = if bonus >= 0 {
        *candidates.iter().min().unwrap()
    } else {
        *candidates.iter().max().unwrap()
    };
    let mut result = BuiltinRulePack::Coc7.check(selected, target);
    result.selected_tens = Some(if selected == 100 { 0 } else { selected / 10 });
    result.candidates = candidates;
    result
}

pub fn sanity_check<R: Rng + CryptoRng>(
    pack: BuiltinRulePack,
    current_san: u8,
    success_loss: &str,
    failure_loss: &str,
    rng: &mut R,
) -> Result<SanResult, DiceError> {
    let check = roll_check(pack, current_san, rng);
    let succeeded = check.level >= SuccessLevel::Regular;
    let loss = roll(
        if succeeded {
            success_loss
        } else {
            failure_loss
        },
        rng,
        DiceLimits::default(),
    )?;
    let loss_value = u8::try_from(loss.value.max(0)).unwrap_or(u8::MAX);
    Ok(SanResult {
        check,
        remaining: current_san.saturating_sub(loss_value),
        loss,
    })
}

fn dice_sum<R: Rng + CryptoRng>(count: usize, sides: i64, rng: &mut R) -> i64 {
    (0..count).map(|_| rng.gen_range(1..=sides)).sum()
}

pub fn generate_character<R: Rng + CryptoRng>(
    pack: BuiltinRulePack,
    rng: &mut R,
) -> GeneratedCharacter {
    if matches!(pack, BuiltinRulePack::Generic) {
        return GeneratedCharacter {
            rule_pack: pack.id().into(),
            values: json!({}),
        };
    }
    let classic = !matches!(pack, BuiltinRulePack::Coc7);
    let scale = if classic { 1 } else { 5 };
    let str_value = dice_sum(3, 6, rng) * scale;
    let con = dice_sum(3, 6, rng) * scale;
    let pow = dice_sum(3, 6, rng) * scale;
    let dex = dice_sum(3, 6, rng) * scale;
    let app = dice_sum(3, 6, rng) * scale;
    let siz = (dice_sum(2, 6, rng) + 6) * scale;
    let int = (dice_sum(2, 6, rng) + 6) * scale;
    let edu = if classic {
        dice_sum(3, 6, rng) + 3
    } else {
        (dice_sum(2, 6, rng) + 6) * 5
    };
    let luck = if classic {
        pow * 5
    } else {
        dice_sum(3, 6, rng) * 5
    };
    let (san, hp, mp) = if classic {
        (pow * 5, (con + siz + 1) / 2, pow)
    } else {
        (pow, (con + siz) / 10, pow / 5)
    };
    GeneratedCharacter {
        rule_pack: pack.id().into(),
        values: json!({
            "str": str_value,
            "con": con,
            "siz": siz,
            "dex": dex,
            "app": app,
            "int": int,
            "pow": pow,
            "edu": edu,
            "luck": luck,
            "san": san,
            "hp": hp,
            "mp": mp
        }),
    }
}

pub fn growth_check<R: Rng + CryptoRng>(skill: u8, rng: &mut R) -> GrowthResult {
    let check_roll = rng.gen_range(1..=100);
    let improved = check_roll > skill || check_roll >= 96;
    let increase = if improved { rng.gen_range(1..=10) } else { 0 };
    GrowthResult {
        check_roll,
        improved,
        increase,
        new_value: skill.saturating_add(increase),
    }
}

pub fn resistance_target(active: i16, passive: i16) -> u8 {
    (50 + 5 * (active - passive)).clamp(5, 95) as u8
}

pub fn opposed_winner(left: &CheckResult, right: &CheckResult) -> Option<std::cmp::Ordering> {
    left.level.partial_cmp(&right.level).and_then(|order| {
        if order == std::cmp::Ordering::Equal {
            right.roll.partial_cmp(&left.roll)
        } else {
            Some(order)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editions_have_distinct_success_levels() {
        assert_eq!(
            BuiltinRulePack::Coc5.check(16, 80).level,
            SuccessLevel::Extreme
        );
        assert_eq!(
            BuiltinRulePack::Coc6.check(17, 80).level,
            SuccessLevel::Regular
        );
        assert_eq!(
            BuiltinRulePack::Coc7.check(20, 80).level,
            SuccessLevel::Hard
        );
        assert_eq!(
            BuiltinRulePack::Coc7.check(16, 80).level,
            SuccessLevel::Extreme
        );
    }

    #[test]
    fn coc7_success_levels_match_rulebook_boundaries() {
        let cases = [
            (1, 80, SuccessLevel::Critical),
            (5, 80, SuccessLevel::Critical),
            (6, 80, SuccessLevel::Extreme),
            (16, 80, SuccessLevel::Extreme),
            (17, 80, SuccessLevel::Hard),
            (40, 80, SuccessLevel::Hard),
            (41, 80, SuccessLevel::Regular),
            (80, 80, SuccessLevel::Regular),
            (81, 80, SuccessLevel::Failure),
            (99, 80, SuccessLevel::Failure),
            (100, 80, SuccessLevel::Fumble),
            (9, 49, SuccessLevel::Extreme),
            (10, 49, SuccessLevel::Hard),
            (24, 49, SuccessLevel::Hard),
            (25, 49, SuccessLevel::Regular),
            (49, 49, SuccessLevel::Regular),
            (50, 49, SuccessLevel::Failure),
            (95, 49, SuccessLevel::Failure),
            (96, 49, SuccessLevel::Fumble),
        ];

        for (roll, target, expected) in cases {
            assert_eq!(
                BuiltinRulePack::Coc7.check(roll, target).level,
                expected,
                "unexpected level for roll {roll} against {target}"
            );
        }
    }

    #[test]
    fn coc_editions_apply_the_one_to_five_critical_house_rule() {
        for pack in [
            BuiltinRulePack::Coc5,
            BuiltinRulePack::Coc6,
            BuiltinRulePack::Coc7,
        ] {
            for roll in 1..=COC_CRITICAL_MAX {
                assert_eq!(
                    pack.check(roll, 80).level,
                    SuccessLevel::Critical,
                    "{pack:?} roll {roll} should be critical"
                );
            }
            assert_eq!(pack.check(6, 80).level, SuccessLevel::Extreme);
        }
    }

    #[test]
    fn fumble_boundary_depends_on_skill() {
        assert_eq!(
            BuiltinRulePack::Coc7.check(96, 49).level,
            SuccessLevel::Fumble
        );
        assert_eq!(
            BuiltinRulePack::Coc7.check(96, 50).level,
            SuccessLevel::Failure
        );
    }

    #[test]
    fn resistance_is_bounded() {
        assert_eq!(resistance_target(1, 99), 5);
        assert_eq!(resistance_target(99, 1), 95);
    }

    #[test]
    fn generated_editions_use_their_native_characteristic_scale() {
        use rand::SeedableRng;
        use rand_chacha::ChaCha20Rng;

        let mut classic_rng = ChaCha20Rng::seed_from_u64(9);
        let classic = generate_character(BuiltinRulePack::Coc6, &mut classic_rng);
        assert!(classic.values["str"]
            .as_i64()
            .is_some_and(|value| value <= 18));
        assert_eq!(
            classic.values["san"],
            classic.values["pow"].as_i64().unwrap() * 5
        );

        let mut seventh_rng = ChaCha20Rng::seed_from_u64(9);
        let seventh = generate_character(BuiltinRulePack::Coc7, &mut seventh_rng);
        assert_eq!(seventh.values["str"].as_i64().unwrap() % 5, 0);
        assert_eq!(seventh.values["san"], seventh.values["pow"]);
    }

    #[test]
    fn coc7_generated_education_stays_in_native_range() {
        use rand::SeedableRng;
        use rand_chacha::ChaCha20Rng;

        for seed in 0..512 {
            let mut rng = ChaCha20Rng::seed_from_u64(seed);
            let character = generate_character(BuiltinRulePack::Coc7, &mut rng);
            let education = character.values["edu"].as_i64().unwrap();
            assert!(
                (40..=90).contains(&education),
                "seed {seed} generated EDU {education}"
            );
            assert_eq!(education % 5, 0);
        }
    }

    #[test]
    fn classic_luck_is_derived_from_power() {
        use rand::SeedableRng;
        use rand_chacha::ChaCha20Rng;

        for pack in [BuiltinRulePack::Coc5, BuiltinRulePack::Coc6] {
            let mut rng = ChaCha20Rng::seed_from_u64(17);
            let character = generate_character(pack, &mut rng);
            assert_eq!(
                character.values["luck"],
                character.values["pow"].as_i64().unwrap() * 5
            );
            assert_eq!(
                pack.derived(&character.values)["luck"],
                character.values["luck"]
            );
        }
    }

    #[test]
    fn coc7_damage_bonus_and_build_follow_table_boundaries() {
        for (total, expected_bonus, expected_build) in [
            (64, "-2", -2),
            (65, "-1", -1),
            (84, "-1", -1),
            (85, "0", 0),
            (124, "0", 0),
            (125, "1d4", 1),
            (164, "1d4", 1),
            (165, "1d6", 2),
            (204, "1d6", 2),
            (205, "2d6", 3),
            (284, "2d6", 3),
            (285, "3d6", 4),
            (364, "3d6", 4),
            (365, "4d6", 5),
        ] {
            let derived = BuiltinRulePack::Coc7.derived(&json!({"str": total, "siz": 0}));
            assert_eq!(derived["db"], expected_bonus, "STR+SIZ={total}");
            assert_eq!(derived["build"], expected_build, "STR+SIZ={total}");
        }
    }

    #[test]
    fn coc7_move_handles_equal_characteristics_and_age() {
        for (strength, dexterity, size, age, expected) in [
            (49, 49, 50, 20, 7),
            (50, 49, 50, 20, 8),
            (51, 50, 50, 20, 8),
            (51, 51, 50, 20, 9),
            (50, 49, 50, 40, 7),
            (50, 49, 50, 50, 6),
            (50, 49, 50, 60, 5),
            (50, 49, 50, 70, 4),
            (51, 51, 50, 80, 4),
        ] {
            let derived = BuiltinRulePack::Coc7.derived(&json!({
                "str": strength,
                "dex": dexterity,
                "siz": size,
                "age": age
            }));
            assert_eq!(
                derived["mov"], expected,
                "STR={strength}, DEX={dexterity}, SIZ={size}, age={age}"
            );
        }
        assert_eq!(
            BuiltinRulePack::Coc7.derived(&json!({
                "力量": 51,
                "敏捷": 51,
                "体型": 50,
                "年龄": 40
            }))["mov"],
            8
        );
    }

    #[test]
    fn coc7_derives_dodge_language_interest_and_bounded_sanity() {
        let derived = BuiltinRulePack::Coc7.derived(&json!({
            "dex": 65,
            "edu": 75,
            "int": 65,
            "cthulhu_mythos": 6
        }));
        assert_eq!(derived["dodge"], 32);
        assert_eq!(derived["native_language"], 75);
        assert_eq!(derived["interest_points"], 130);
        assert_eq!(derived["san_max"], 93);

        assert_eq!(
            BuiltinRulePack::Coc7.derived(&json!({"cthulhu_mythos": 150}))["san_max"],
            0
        );
        assert_eq!(
            BuiltinRulePack::Coc7.derived(&json!({"cthulhu_mythos": -10}))["san_max"],
            99
        );
    }

    #[test]
    fn coc_character_schemas_include_seventh_edition_fields() {
        let seventh = BuiltinRulePack::Coc7.fields();
        for key in [
            "luck",
            "age",
            "credit_rating",
            "dodge",
            "cthulhu_mythos",
            "native_language",
        ] {
            assert!(
                seventh.iter().any(|field| field.key == key),
                "missing {key}"
            );
        }
        assert!(seventh
            .iter()
            .find(|field| field.key == "luck")
            .is_some_and(|field| field.required));
        for key in ["hp", "san", "mp"] {
            assert!(seventh
                .iter()
                .find(|field| field.key == key)
                .is_some_and(|field| !field.required));
        }

        for pack in [BuiltinRulePack::Coc5, BuiltinRulePack::Coc6] {
            let fields = pack.fields();
            assert!(fields
                .iter()
                .find(|field| field.key == "luck")
                .is_some_and(|field| !field.required));
        }
    }

    #[test]
    fn chinese_character_fields_drive_alias_lookup_and_derived_values() {
        let values = json!({
            "体质": 55,
            "体型": 64,
            "敏捷": 70,
            "意志": 71,
            "理智": 68
        });
        assert_eq!(
            character_field_value(&values, "dex").and_then(|(_, value)| value.as_i64()),
            Some(70)
        );
        assert_eq!(
            character_field_value(&values, "san").and_then(|(_, value)| value.as_i64()),
            Some(68)
        );
        assert_eq!(BuiltinRulePack::Coc7.derived(&values)["hp_max"], 11);
        assert_eq!(BuiltinRulePack::Coc7.derived(&values)["mp_max"], 14);
        assert_eq!(BuiltinRulePack::Coc7.derived(&values)["san_initial"], 71);
    }

    #[test]
    fn normalizes_case_variants_without_reinterpreting_custom_fields() {
        let values = json!({
            "San": 70,
            "san": 68,
            "ph": 11,
            "体质": 55,
        });
        let normalized = normalize_character_values(&values);
        assert_eq!(normalized["san"], 68);
        assert!(normalized.get("San").is_none());
        assert_eq!(normalized["ph"], 11);
        assert_eq!(
            character_field_value(&values, "san").and_then(|(_, value)| value.as_i64()),
            Some(68)
        );
        assert!(character_field_value(&values, "hp").is_none());
    }
}
