use rand::Rng;

use crate::insanity_tables::{MANIA_ENTRIES, PHOBIA_ENTRIES};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemporaryInsanitySymptom {
    pub title: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemporaryInsanitySubtableKind {
    Phobia,
    Mania,
}

impl TemporaryInsanitySubtableKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Phobia => "phobia",
            Self::Mania => "mania",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Phobia => "恐惧症状",
            Self::Mania => "狂躁症状",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecondaryInsanitySymptom {
    pub roll: u8,
    pub title: &'static str,
    pub english_title: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemporaryInsanityRoll {
    pub symptom_roll: u8,
    pub duration_rounds: u8,
    pub symptom: TemporaryInsanitySymptom,
    pub secondary_table: Option<TemporaryInsanitySubtableKind>,
    pub secondary_roll: Option<u8>,
    pub secondary_symptom: Option<SecondaryInsanitySymptom>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummaryInsanitySymptom {
    pub title: &'static str,
    pub english_title: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummaryInsanityRoll {
    pub symptom_roll: u8,
    pub duration_hours: u8,
    pub symptom: SummaryInsanitySymptom,
    pub secondary_table: Option<TemporaryInsanitySubtableKind>,
    pub secondary_roll: Option<u8>,
    pub secondary_symptom: Option<SecondaryInsanitySymptom>,
}

const TEMPORARY_INSANITY_SYMPTOMS: [TemporaryInsanitySymptom; 10] = [
    TemporaryInsanitySymptom {
        title: "失忆",
        description: "调查员忘记了从最近一次身处安全地点起发生的事情，对眼前局势一片茫然。",
    },
    TemporaryInsanitySymptom {
        title: "假性残疾",
        description: "调查员因强烈心理冲击暂时失去一种感官，或无法正常使用一侧肢体。",
    },
    TemporaryInsanitySymptom {
        title: "暴力倾向",
        description: "调查员失去克制，可能把最近的人或物当成威胁并发起攻击。",
    },
    TemporaryInsanitySymptom {
        title: "偏执",
        description: "调查员认定周围的人正在欺骗、监视或伤害自己，难以信任任何解释。",
    },
    TemporaryInsanitySymptom {
        title: "人际依赖",
        description: "调查员把眼前某人错认成自己经历中的重要人物，并按照这种错认采取行动。",
    },
    TemporaryInsanitySymptom {
        title: "昏厥",
        description: "调查员被冲击压垮而失去意识，倒地后无法主动行动。",
    },
    TemporaryInsanitySymptom {
        title: "逃避行为",
        description: "调查员会用任何手段逃离当前位置，即使这意味着抛下同伴或开走唯一交通工具。",
    },
    TemporaryInsanitySymptom {
        title: "竭嘶底里",
        description: "调查员出现无法控制的哭泣、尖叫、大笑或其他强烈情绪反应。",
    },
    TemporaryInsanitySymptom {
        title: "恐惧",
        description: "调查员形成新的强烈恐惧；继续投恐惧症状表，或由 KP 选择恐惧源。",
    },
    TemporaryInsanitySymptom {
        title: "狂躁",
        description: "调查员形成新的强迫性迷恋；继续投狂躁症状表，或由 KP 选择诱因。",
    },
];

const SUMMARY_INSANITY_SYMPTOMS: [SummaryInsanitySymptom; 10] = [
    SummaryInsanitySymptom {
        title: "失忆",
        english_title: "Amnesia",
        description: "调查员在陌生的地方回过神来，并暂时忘记了自己是谁；记忆会随时间逐渐恢复。",
    },
    SummaryInsanitySymptom {
        title: "被窃",
        english_title: "Robbed",
        description:
            "调查员恢复清醒时身体无恙，但有价值的随身物品已经遗失；重要物品是否被窃由幸运检定决定。",
    },
    SummaryInsanitySymptom {
        title: "遍体鳞伤",
        english_title: "Battered",
        description: "调查员醒来时满身拳痕与瘀伤，生命值降至疯狂前的一半，但不会因此造成重伤。",
    },
    SummaryInsanitySymptom {
        title: "暴力倾向",
        english_title: "Violence",
        description:
            "调查员沉浸在强烈的暴力与破坏欲中；伤害了谁、破坏了什么以及是否保留记忆由 KP 决定。",
    },
    SummaryInsanitySymptom {
        title: "极端信念",
        english_title: "Ideology/Beliefs",
        description: "调查员以极端而疯狂的方式践行背景中的一项思想或信念。",
    },
    SummaryInsanitySymptom {
        title: "重要之人",
        english_title: "Significant People",
        description: "调查员不顾一切地接近背景中的重要之人，并围绕这段关系采取行动。",
    },
    SummaryInsanitySymptom {
        title: "被收容",
        english_title: "Institutionalized",
        description:
            "调查员在精神病院病房或警察局牢房中回过神来，并可能慢慢想起自己为何被关在这里。",
    },
    SummaryInsanitySymptom {
        title: "逃避行为",
        english_title: "Flee in panic",
        description: "调查员恢复清醒时已经身处远方，也许迷失在荒野，或正在驶向远方的交通工具上。",
    },
    SummaryInsanitySymptom {
        title: "恐惧",
        english_title: "Phobia",
        description: "调查员患上一种新的恐惧症；继续投恐惧症状表，或由 KP 选择恐惧源。",
    },
    SummaryInsanitySymptom {
        title: "狂躁",
        english_title: "Mania",
        description: "调查员患上一种新的狂躁症；继续投狂躁症状表，或由 KP 选择诱因。",
    },
];

pub fn temporary_insanity_symptom(roll: u8) -> Option<TemporaryInsanitySymptom> {
    roll.checked_sub(1)
        .and_then(|index| TEMPORARY_INSANITY_SYMPTOMS.get(usize::from(index)))
        .copied()
}

pub fn summary_insanity_symptom(roll: u8) -> Option<SummaryInsanitySymptom> {
    roll.checked_sub(1)
        .and_then(|index| SUMMARY_INSANITY_SYMPTOMS.get(usize::from(index)))
        .copied()
}

pub fn temporary_insanity_subtable(roll: u8) -> Option<TemporaryInsanitySubtableKind> {
    match roll {
        9 => Some(TemporaryInsanitySubtableKind::Phobia),
        10 => Some(TemporaryInsanitySubtableKind::Mania),
        _ => None,
    }
}

pub fn secondary_insanity_symptom(
    table: TemporaryInsanitySubtableKind,
    roll: u8,
) -> Option<SecondaryInsanitySymptom> {
    let index = usize::from(roll.checked_sub(1)?);
    let (title, english_title, description) = match table {
        TemporaryInsanitySubtableKind::Phobia => PHOBIA_ENTRIES.get(index)?,
        TemporaryInsanitySubtableKind::Mania => MANIA_ENTRIES.get(index)?,
    };
    Some(SecondaryInsanitySymptom {
        roll,
        title,
        english_title,
        description,
    })
}

pub fn roll_temporary_insanity<R: Rng + ?Sized>(rng: &mut R) -> TemporaryInsanityRoll {
    let symptom_roll = rng.gen_range(1..=10);
    let secondary_table = temporary_insanity_subtable(symptom_roll);
    let secondary_roll = secondary_table.map(|_| rng.gen_range(1..=100));
    let duration_rounds = rng.gen_range(1..=10);
    TemporaryInsanityRoll {
        symptom_roll,
        duration_rounds,
        symptom: temporary_insanity_symptom(symptom_roll)
            .expect("a 1d10 result always maps to a temporary insanity symptom"),
        secondary_table,
        secondary_roll,
        secondary_symptom: secondary_table
            .zip(secondary_roll)
            .and_then(|(table, roll)| secondary_insanity_symptom(table, roll)),
    }
}

pub fn roll_summary_insanity<R: Rng + ?Sized>(rng: &mut R) -> SummaryInsanityRoll {
    let symptom_roll = rng.gen_range(1..=10);
    let secondary_table = temporary_insanity_subtable(symptom_roll);
    let secondary_roll = secondary_table.map(|_| rng.gen_range(1..=100));
    let duration_hours = rng.gen_range(1..=10);
    SummaryInsanityRoll {
        symptom_roll,
        duration_hours,
        symptom: summary_insanity_symptom(symptom_roll)
            .expect("a 1d10 result always maps to a summary insanity symptom"),
        secondary_table,
        secondary_roll,
        secondary_symptom: secondary_table
            .zip(secondary_roll)
            .and_then(|(table, roll)| secondary_insanity_symptom(table, roll)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand_chacha::ChaCha20Rng;

    #[test]
    fn covers_every_d10_symptom_boundary() {
        let titles = (1..=10)
            .map(|roll| temporary_insanity_symptom(roll).unwrap().title)
            .collect::<Vec<_>>();
        assert_eq!(
            titles,
            vec![
                "失忆",
                "假性残疾",
                "暴力倾向",
                "偏执",
                "人际依赖",
                "昏厥",
                "逃避行为",
                "竭嘶底里",
                "恐惧",
                "狂躁",
            ]
        );
        assert!(temporary_insanity_symptom(0).is_none());
        assert!(temporary_insanity_symptom(11).is_none());
    }

    #[test]
    fn covers_every_summary_symptom_boundary() {
        let titles = (1..=10)
            .map(|roll| summary_insanity_symptom(roll).unwrap().title)
            .collect::<Vec<_>>();
        assert_eq!(
            titles,
            vec![
                "失忆",
                "被窃",
                "遍体鳞伤",
                "暴力倾向",
                "极端信念",
                "重要之人",
                "被收容",
                "逃避行为",
                "恐惧",
                "狂躁",
            ]
        );
        assert!(summary_insanity_symptom(0).is_none());
        assert!(summary_insanity_symptom(11).is_none());
    }

    #[test]
    fn maps_the_two_secondary_tables_and_the_user_example() {
        assert_eq!(temporary_insanity_subtable(8), None);
        assert_eq!(
            temporary_insanity_subtable(9),
            Some(TemporaryInsanitySubtableKind::Phobia)
        );
        assert_eq!(
            temporary_insanity_subtable(10),
            Some(TemporaryInsanitySubtableKind::Mania)
        );
        let phobia = secondary_insanity_symptom(TemporaryInsanitySubtableKind::Phobia, 96)
            .expect("96 is a valid phobia result");
        assert_eq!(phobia.title, "女巫恐惧症");
        assert_eq!(phobia.english_title, "Wiccaphobia");
        assert_eq!(phobia.description, "对女巫与巫术的恐惧。");
        assert!(secondary_insanity_symptom(TemporaryInsanitySubtableKind::Phobia, 0).is_none());
        assert!(secondary_insanity_symptom(TemporaryInsanitySubtableKind::Mania, 101).is_none());
    }

    #[test]
    fn injected_rng_makes_the_roll_reproducible() {
        let mut first = ChaCha20Rng::seed_from_u64(7);
        let mut second = ChaCha20Rng::seed_from_u64(7);
        let first = roll_temporary_insanity(&mut first);
        let second = roll_temporary_insanity(&mut second);
        assert_eq!(first, second);
        assert!((1..=10).contains(&first.symptom_roll));
        assert!((1..=10).contains(&first.duration_rounds));
        if let Some(table) = first.secondary_table {
            assert!(first.secondary_roll.is_some());
            assert!(first.secondary_symptom.is_some());
            assert!(matches!(
                table,
                TemporaryInsanitySubtableKind::Phobia | TemporaryInsanitySubtableKind::Mania
            ));
        } else {
            assert!(first.secondary_roll.is_none());
            assert!(first.secondary_symptom.is_none());
        }
    }

    #[test]
    fn injected_rng_makes_summary_roll_reproducible() {
        let mut first = ChaCha20Rng::seed_from_u64(19);
        let mut second = ChaCha20Rng::seed_from_u64(19);
        let first = roll_summary_insanity(&mut first);
        let second = roll_summary_insanity(&mut second);
        assert_eq!(first, second);
        assert!((1..=10).contains(&first.symptom_roll));
        assert!((1..=10).contains(&first.duration_hours));
        assert_eq!(
            first.secondary_table.is_some(),
            first.secondary_roll.is_some()
        );
        assert_eq!(
            first.secondary_table.is_some(),
            first.secondary_symptom.is_some()
        );
    }

    #[test]
    fn both_subtables_have_one_hundred_safe_entries() {
        for roll in 1..=100 {
            assert!(
                secondary_insanity_symptom(TemporaryInsanitySubtableKind::Phobia, roll).is_some()
            );
            assert!(
                secondary_insanity_symptom(TemporaryInsanitySubtableKind::Mania, roll).is_some()
            );
        }
    }
}
