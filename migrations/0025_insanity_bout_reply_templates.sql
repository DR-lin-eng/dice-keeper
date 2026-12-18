ALTER TABLE reply_templates
  DROP CONSTRAINT IF EXISTS reply_templates_event_result_check;

ALTER TABLE reply_templates
  ADD CONSTRAINT reply_templates_event_result_check CHECK (
    (event_kind = 'coc_check' AND success_level IN (
      'critical', 'extreme', 'hard', 'regular', 'failure', 'fumble'
    )) OR
    (event_kind = 'san_check' AND success_level IN (
      'critical', 'success', 'failure', 'fumble'
    )) OR
    (event_kind = 'temporary_insanity' AND success_level IN ('triggered', 'avoided')) OR
    (event_kind = 'growth_check' AND success_level IN ('success', 'failure')) OR
    (event_kind = 'character_rename' AND success_level = 'renamed') OR
    (event_kind = 'hidden_roll' AND success_level IN (
      'private_result', 'delivered', 'delivery_failed', 'official_notice'
    )) OR
    (event_kind IN ('insanity_realtime', 'insanity_summary') AND success_level IN (
      'symptom_1', 'symptom_2', 'symptom_3', 'symptom_4', 'symptom_5',
      'symptom_6', 'symptom_7', 'symptom_8', 'symptom_9', 'symptom_10'
    )) OR
    (event_kind = 'permanent_insanity' AND success_level = 'permanent')
  );

INSERT INTO reply_templates(
  event_kind, success_level, template_text, position, is_default
)
SELECT
  'insanity_realtime',
  'symptom_' || symptom_roll,
  '{name}的临时疯狂（即时症状）：1d10={symptom_roll} 【{symptom_title}】{symptom_description}{secondary_detail} 这一发作会持续 1d10={duration} 轮。',
  0,
  true
FROM generate_series(1, 10) AS symptom_roll
WHERE NOT EXISTS (
  SELECT 1 FROM reply_templates existing
  WHERE existing.event_kind = 'insanity_realtime'
    AND existing.success_level = 'symptom_' || symptom_roll
    AND existing.is_default
);

INSERT INTO reply_templates(
  event_kind, success_level, template_text, position, is_default
)
SELECT
  'insanity_summary',
  'symptom_' || symptom_roll,
  '{name}的疯狂发作（总结症状）：1d10={symptom_roll} 【{symptom_title}（{symptom_english_title}）】{symptom_description}{secondary_detail} 调查员在 1d10={duration} 小时后恢复清醒。',
  0,
  true
FROM generate_series(1, 10) AS symptom_roll
WHERE NOT EXISTS (
  SELECT 1 FROM reply_templates existing
  WHERE existing.event_kind = 'insanity_summary'
    AND existing.success_level = 'symptom_' || symptom_roll
    AND existing.is_default
);

INSERT INTO reply_templates(
  event_kind, success_level, template_text, position, is_default
)
SELECT
  'permanent_insanity',
  'permanent',
  '{name}的 SAN 已降至 0，进入永久性疯狂。按照 COC 7 规则，该角色不再由玩家操纵，其最终结局由 KP 决定。',
  0,
  true
WHERE NOT EXISTS (
  SELECT 1 FROM reply_templates existing
  WHERE existing.event_kind = 'permanent_insanity'
    AND existing.success_level = 'permanent'
    AND existing.is_default
);
