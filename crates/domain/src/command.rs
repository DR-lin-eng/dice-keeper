use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BotCommand {
    Roll {
        expression: String,
        reason: Option<String>,
        hidden: bool,
    },
    Check {
        skill: String,
        target: Option<u8>,
        bonus: i8,
    },
    Sanity {
        success_loss: String,
        failure_loss: String,
    },
    TemporaryInsanity,
    SummaryInsanity,
    PermanentInsanity,
    GenerateCharacter {
        count: u8,
    },
    Background {
        count: u8,
    },
    Trait {
        count: u8,
    },
    GetBook {
        topic: String,
    },
    Growth {
        skills: String,
    },
    Character {
        action: String,
        arguments: String,
    },
    Team {
        action: String,
        arguments: String,
    },
    Log {
        action: String,
        arguments: String,
    },
    Clue {
        action: String,
        arguments: String,
    },
    Bot {
        action: String,
        arguments: String,
    },
    ReplyProfile {
        action: String,
        arguments: String,
    },
    Draw {
        deck: String,
        hidden: bool,
    },
    Help {
        topic: String,
    },
}

pub fn parse_command(input: &str, prefix: char) -> Option<BotCommand> {
    let input = input.trim();
    let body = strip_command_prefix(input, prefix)?.trim();
    if body
        .get(..4)
        .is_some_and(|head| head.eq_ignore_ascii_case("help"))
    {
        return Some(BotCommand::Help {
            topic: body.get(4..).unwrap_or_default().trim().to_owned(),
        });
    }
    if let Some(topic) = body.strip_prefix("帮助") {
        return Some(BotCommand::Help {
            topic: topic.trim().to_owned(),
        });
    }
    let (name, rest) = split_command_name(body)?;
    if is_command_help_request(rest) {
        return Some(BotCommand::Help {
            topic: command_help_topic(name).into(),
        });
    }
    match name {
        "rd" => {
            let normalized = normalize_loose_arguments(rest);
            let (upper, reason) = split_expression_reason(&normalized);
            Some(BotCommand::Roll {
                expression: format!("1d{}", if upper.is_empty() { "100" } else { upper }),
                reason: (!reason.is_empty()).then(|| reason.into()),
                hidden: false,
            })
        }
        "r" | "rh" => {
            let normalized = normalize_roll_arguments(rest);
            let (expression, reason) = split_expression_reason(&normalized);
            Some(BotCommand::Roll {
                expression: if expression.is_empty() {
                    "1d100".into()
                } else {
                    expression.into()
                },
                reason: (!reason.is_empty()).then(|| reason.into()),
                hidden: name == "rh",
            })
        }
        "ra" | "rc" => {
            let (skill, target) = split_skill_target(rest);
            Some(BotCommand::Check {
                skill,
                target,
                bonus: 0,
            })
        }
        "rb" | "rp" => {
            let (skill, target, amount) = split_bonus_check_arguments(rest);
            Some(BotCommand::Check {
                skill,
                target,
                bonus: if name == "rb" { amount } else { -amount },
            })
        }
        "sc" => {
            let normalized = normalize_loose_arguments(rest);
            let normalized = normalized.trim();
            let (success_loss, failure_loss) = normalized
                .split_once('/')
                .unwrap_or((normalized, normalized));
            Some(BotCommand::Sanity {
                success_loss: success_loss.trim().into(),
                failure_loss: failure_loss.trim().into(),
            })
        }
        "ti" => {
            let mode = normalize_loose_arguments(rest).to_ascii_lowercase();
            if matches!(
                mode.trim(),
                "long" | "summary" | "indefinite" | "不定" | "不定性" | "不定时" | "总结" | "长期"
            ) {
                Some(BotCommand::SummaryInsanity)
            } else {
                Some(BotCommand::TemporaryInsanity)
            }
        }
        "li" => Some(BotCommand::SummaryInsanity),
        "pi" => Some(BotCommand::PermanentInsanity),
        "coc" => Some(BotCommand::GenerateCharacter {
            count: parse_optional_count(rest),
        }),
        "bg" => Some(BotCommand::Background {
            count: parse_optional_count(rest),
        }),
        "tz" => Some(BotCommand::Trait {
            count: parse_optional_count(rest),
        }),
        "getbook" => Some(BotCommand::GetBook {
            topic: rest.trim().to_ascii_lowercase(),
        }),
        "en" => Some(BotCommand::Growth {
            skills: normalize_loose_arguments(rest).trim().to_owned(),
        }),
        "st" => Some(with_action(rest, |action, arguments| {
            BotCommand::Character { action, arguments }
        })),
        "nn" => Some(BotCommand::Character {
            action: "rename".into(),
            arguments: rest.trim().to_owned(),
        }),
        "team" => Some(with_action(rest, |action, arguments| BotCommand::Team {
            action,
            arguments,
        })),
        "log" => Some(with_action(rest, |action, arguments| BotCommand::Log {
            action,
            arguments,
        })),
        "clue" => Some(with_action(rest, |action, arguments| BotCommand::Clue {
            action,
            arguments,
        })),
        "bot" => Some(with_action(rest, |action, arguments| BotCommand::Bot {
            action,
            arguments,
        })),
        "replyprofile" | "persona" | "profile" | "identity" | "身份" | "模板" | "模版" => {
            Some(with_action(rest, |action, arguments| {
                BotCommand::ReplyProfile { action, arguments }
            }))
        }
        "draw" | "deck" | "drawh" => Some(BotCommand::Draw {
            deck: rest.trim().to_owned(),
            hidden: name == "drawh",
        }),
        _ => None,
    }
}

fn strip_command_prefix(input: &str, prefix: char) -> Option<&str> {
    if let Some(body) = input.strip_prefix(prefix) {
        return Some(body);
    }
    if prefix == '.' {
        for compatible in ['。', '．', '｡'] {
            if let Some(body) = input.strip_prefix(compatible) {
                return Some(body);
            }
        }
    }
    None
}

fn split_command_name(body: &str) -> Option<(&'static str, &str)> {
    // Longest names must be checked first because whitespace after the command is optional.
    const COMMANDS: [&str; 32] = [
        "getbook",
        "replyprofile",
        "drawh",
        "clue",
        "draw",
        "deck",
        "team",
        "coc",
        "bot",
        "log",
        "st",
        "sc",
        "ra",
        "rc",
        "rb",
        "rp",
        "rh",
        "rd",
        "nn",
        "bg",
        "tz",
        "en",
        "ti",
        "li",
        "pi",
        "persona",
        "profile",
        "identity",
        "身份",
        "模板",
        "模版",
        "r",
    ];
    COMMANDS.iter().find_map(|command| {
        let head = body.get(..command.len())?;
        head.eq_ignore_ascii_case(command).then(|| {
            (
                *command,
                body.get(command.len()..).unwrap_or_default().trim_start(),
            )
        })
    })
}

fn split_skill_target(rest: &str) -> (String, Option<u8>) {
    let normalized = normalize_check_arguments(rest);
    let value = normalized.trim();
    let digit_start = value
        .char_indices()
        .rev()
        .take_while(|(_, character)| character.is_ascii_digit())
        .last()
        .map(|(index, _)| index);
    if let Some(digit_start) = digit_start {
        let skill = value[..digit_start].trim();
        if !skill.is_empty() {
            if let Ok(target) = value[digit_start..].parse::<u8>() {
                return (skill.to_owned(), Some(target));
            }
        }
    }
    (value.to_owned(), None)
}

fn split_bonus_check_arguments(rest: &str) -> (String, Option<u8>, i8) {
    let normalized = normalize_check_arguments(rest);
    let parts = normalized.split_whitespace().collect::<Vec<_>>();
    if parts.len() >= 2 {
        if let Ok(amount) = parts[parts.len() - 1].parse::<i16>() {
            let check = parts[..parts.len() - 1].join(" ");
            let (skill, target) = split_skill_target(&check);
            if target.is_some() {
                return (skill, target, amount.clamp(1, 5) as i8);
            }
        }
    }
    let (skill, target) = split_skill_target(&normalized);
    (skill, target, 1)
}

fn normalize_check_arguments(input: &str) -> String {
    normalize_loose_arguments(input)
        .chars()
        .map(|character| match character {
            ',' | '，' | ';' | '；' | '、' | '。' | ':' | '：' | '=' | '＝' => ' ',
            other => other,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_loose_arguments(input: &str) -> String {
    input
        .chars()
        .map(|character| match character {
            '０'..='９' => {
                char::from_u32(u32::from('0') + (u32::from(character) - u32::from('０')))
                    .unwrap_or(character)
            }
            '／' => '/',
            '＋' => '+',
            '－' => '-',
            '．' => '.',
            other => other,
        })
        .collect()
}

fn normalize_roll_arguments(input: &str) -> String {
    normalize_loose_arguments(input)
        .chars()
        .map(|character| match character {
            'ｄ' | 'Ｄ' => 'd',
            '（' => '(',
            '）' => ')',
            '＊' | '×' => '*',
            '÷' => '/',
            other => other,
        })
        .collect()
}

fn parse_optional_count(input: &str) -> u8 {
    let normalized = normalize_loose_arguments(input);
    let value = normalized.trim();
    if value.is_empty() {
        return 1;
    }
    // Zero is an invalid sentinel for non-numeric or oversized input. The handler
    // validates the complete 1..=10 range so the parser never silently clamps it.
    value.parse().unwrap_or(0)
}

fn is_command_help_request(rest: &str) -> bool {
    matches!(rest.trim().to_ascii_lowercase().as_str(), "help" | "帮助")
}

fn command_help_topic(command: &'static str) -> &'static str {
    match command {
        "rd" => "rd",
        "replyprofile" | "persona" | "profile" | "identity" | "身份" | "模板" | "模版" => {
            "persona"
        }
        "r" | "rh" => "r",
        "ra" | "rc" | "rb" | "rp" => "ra",
        "sc" => "san",
        "ti" => "ti",
        "li" => "li",
        "pi" => "pi",
        "coc" => "coc",
        "bg" => "bg",
        "tz" => "tz",
        "getbook" => "getbook",
        "en" => "en",
        "st" | "nn" => "st",
        "team" => "team",
        "log" => "log",
        "clue" => "clue",
        "bot" => "bot",
        "draw" | "deck" | "drawh" => "draw",
        _ => command,
    }
}

fn split_expression_reason(rest: &str) -> (&str, &str) {
    rest.trim()
        .split_once(char::is_whitespace)
        .unwrap_or((rest.trim(), ""))
}

fn with_action<F>(rest: &str, build: F) -> BotCommand
where
    F: FnOnce(String, String) -> BotCommand,
{
    let (action, arguments) = rest
        .trim()
        .split_once(char::is_whitespace)
        .unwrap_or((rest.trim(), ""));
    build(action.to_ascii_lowercase(), arguments.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compatible_commands() {
        assert_eq!(
            parse_command(".rd10", '.'),
            Some(BotCommand::Roll {
                expression: "1d10".into(),
                reason: None,
                hidden: false,
            })
        );
        assert_eq!(parse_command(".rd10", '.'), parse_command(".r1d10", '.'));
        assert_eq!(
            parse_command("。rd １０ 抽签", '.'),
            Some(BotCommand::Roll {
                expression: "1d10".into(),
                reason: Some("抽签".into()),
                hidden: false,
            })
        );
        assert_eq!(
            parse_command(".rd", '.'),
            Some(BotCommand::Roll {
                expression: "1d100".into(),
                reason: None,
                hidden: false,
            })
        );
        assert_eq!(
            parse_command(".rh 1d100 侦查", '.'),
            Some(BotCommand::Roll {
                expression: "1d100".into(),
                reason: Some("侦查".into()),
                hidden: true
            })
        );
        assert_eq!(
            parse_command(".sc 0/1d6", '.'),
            Some(BotCommand::Sanity {
                success_loss: "0".into(),
                failure_loss: "1d6".into()
            })
        );
        assert_eq!(
            parse_command("。ti", '.'),
            Some(BotCommand::TemporaryInsanity)
        );
        assert_eq!(
            parse_command("。li", '.'),
            Some(BotCommand::SummaryInsanity)
        );
        assert_eq!(
            parse_command(".ti 不定", '.'),
            Some(BotCommand::SummaryInsanity)
        );
        assert_eq!(
            parse_command(".pi", '.'),
            Some(BotCommand::PermanentInsanity)
        );
    }

    #[test]
    fn parses_commands_without_spacing_and_with_chinese_punctuation() {
        assert_eq!(
            parse_command("  。 ra侦查８０。", '.'),
            Some(BotCommand::Check {
                skill: "侦查".into(),
                target: Some(80),
                bonus: 0,
            })
        );
        assert_eq!(
            parse_command("．rb侦查80 ２", '.'),
            Some(BotCommand::Check {
                skill: "侦查".into(),
                target: Some(80),
                bonus: 2,
            })
        );
        assert_eq!(
            parse_command("｡st力量65体质55", '.'),
            Some(BotCommand::Character {
                action: "力量65体质55".into(),
                arguments: String::new(),
            })
        );
        assert_eq!(
            parse_command("。sc０／１d６", '.'),
            Some(BotCommand::Sanity {
                success_loss: "0".into(),
                failure_loss: "1d6".into(),
            })
        );
        assert_eq!(
            parse_command("。nn 调查员 林", '.'),
            Some(BotCommand::Character {
                action: "rename".into(),
                arguments: "调查员 林".into(),
            })
        );
    }

    #[test]
    fn parses_character_generation_background_trait_book_and_growth_commands() {
        for (input, expected) in [
            (".coc", BotCommand::GenerateCharacter { count: 1 }),
            (".coc１０", BotCommand::GenerateCharacter { count: 10 }),
            ("。bg２", BotCommand::Background { count: 2 }),
            ("．tz ３", BotCommand::Trait { count: 3 }),
            (
                "｡getbookcard",
                BotCommand::GetBook {
                    topic: "card".into(),
                },
            ),
            (
                ".getbook MAKE",
                BotCommand::GetBook {
                    topic: "make".into(),
                },
            ),
            (
                ".en侦查 图书馆",
                BotCommand::Growth {
                    skills: "侦查 图书馆".into(),
                },
            ),
        ] {
            assert_eq!(parse_command(input, '.'), Some(expected));
        }
    }

    #[test]
    fn preserves_invalid_generation_counts_for_handler_validation() {
        for (input, expected) in [
            (".coc 11", BotCommand::GenerateCharacter { count: 11 }),
            ("。bg０", BotCommand::Background { count: 0 }),
            ("．tz many", BotCommand::Trait { count: 0 }),
            ("｡coc 999", BotCommand::GenerateCharacter { count: 0 }),
        ] {
            assert_eq!(parse_command(input, '.'), Some(expected));
        }
    }

    #[test]
    fn parses_character_management_commands() {
        for (input, action, arguments) in [
            (".st use 调查员", "use", "调查员"),
            (".st 切换 备用卡", "切换", "备用卡"),
            (".st lock", "lock", ""),
            (".st unlock", "unlock", ""),
            (".st export 调查员", "export", "调查员"),
            (".st clear confirm", "clear", "confirm"),
            (".st 清空 确认", "清空", "确认"),
        ] {
            assert_eq!(
                parse_command(input, '.'),
                Some(BotCommand::Character {
                    action: action.into(),
                    arguments: arguments.into(),
                })
            );
        }
        assert_eq!(
            parse_command(".nn新名字", '.'),
            Some(BotCommand::Character {
                action: "rename".into(),
                arguments: "新名字".into(),
            })
        );
        assert_eq!(
            parse_command("。bot关闭", '.'),
            Some(BotCommand::Bot {
                action: "关闭".into(),
                arguments: String::new(),
            })
        );
        for (input, action, arguments) in [
            (".persona list", "list", ""),
            (".profile use 雾灯小姐", "use", "雾灯小姐"),
            ("。身份当前", "当前", ""),
            ("．模板 group 示例玩家", "group", "示例玩家"),
        ] {
            assert_eq!(
                parse_command(input, '.'),
                Some(BotCommand::ReplyProfile {
                    action: action.into(),
                    arguments: arguments.into(),
                })
            );
        }
        assert_eq!(
            parse_command(".persona help", '.'),
            Some(BotCommand::Help {
                topic: "persona".into()
            })
        );
    }

    #[test]
    fn parses_public_and_hidden_deck_draws() {
        assert_eq!(
            parse_command(".draw 遭遇表", '.'),
            Some(BotCommand::Draw {
                deck: "遭遇表".into(),
                hidden: false,
            })
        );
        assert_eq!(
            parse_command(".deck 遭遇表", '.'),
            Some(BotCommand::Draw {
                deck: "遭遇表".into(),
                hidden: false,
            })
        );
        assert_eq!(
            parse_command(".deck", '.'),
            Some(BotCommand::Draw {
                deck: String::new(),
                hidden: false,
            })
        );
        assert_eq!(
            parse_command("。drawh线索牌", '.'),
            Some(BotCommand::Draw {
                deck: "线索牌".into(),
                hidden: true,
            })
        );
    }

    #[test]
    fn parses_help_topics() {
        assert_eq!(
            parse_command(".rd help", '.'),
            Some(BotCommand::Help { topic: "rd".into() })
        );
        assert_eq!(
            parse_command(".help draw", '.'),
            Some(BotCommand::Help {
                topic: "draw".into(),
            })
        );
        assert_eq!(
            parse_command("。帮助 人物卡", '.'),
            Some(BotCommand::Help {
                topic: "人物卡".into(),
            })
        );
        assert_eq!(
            parse_command(".ra   help", '.'),
            Some(BotCommand::Help { topic: "ra".into() })
        );
        assert_eq!(
            parse_command("。ti 帮助", '.'),
            Some(BotCommand::Help { topic: "ti".into() })
        );
        assert_eq!(
            parse_command("。li 帮助", '.'),
            Some(BotCommand::Help { topic: "li".into() })
        );
        assert_eq!(
            parse_command("。pi help", '.'),
            Some(BotCommand::Help { topic: "pi".into() })
        );
        assert_eq!(
            parse_command(".coc help", '.'),
            Some(BotCommand::Help {
                topic: "coc".into()
            })
        );
        assert_eq!(
            parse_command("。en帮助", '.'),
            Some(BotCommand::Help { topic: "en".into() })
        );
        assert_eq!(
            parse_command(".r帮助", '.'),
            Some(BotCommand::Help { topic: "r".into() })
        );
        assert_eq!(
            parse_command(".helpCOC规则", '.'),
            Some(BotCommand::Help {
                topic: "COC规则".into(),
            })
        );
    }

    #[test]
    fn normalizes_full_width_generic_dice_expressions() {
        assert_eq!(
            parse_command("。r ２Ｄ６＋３ 伤害", '.'),
            Some(BotCommand::Roll {
                expression: "2d6+3".into(),
                reason: Some("伤害".into()),
                hidden: false,
            })
        );
        assert_eq!(
            parse_command(".r（１ｄ８＋２）×２", '.'),
            Some(BotCommand::Roll {
                expression: "(1d8+2)*2".into(),
                reason: None,
                hidden: false,
            })
        );
    }
}
