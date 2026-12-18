ALTER TABLE reply_templates
  DROP CONSTRAINT IF EXISTS reply_templates_event_result_check;

ALTER TABLE reply_templates
  ADD CONSTRAINT reply_templates_event_result_check CHECK (
    (event_kind = 'coc_check' AND success_level IN (
      'critical', 'extreme', 'hard', 'regular', 'failure', 'fumble', 'impale'
    )) OR
    (event_kind = 'san_check' AND success_level IN (
      'critical', 'success', 'failure', 'fumble'
    )) OR
    (event_kind = 'temporary_insanity' AND success_level IN ('triggered', 'avoided')) OR
    (event_kind = 'growth_check' AND success_level IN ('success', 'failure')) OR
    (event_kind = 'character_rename' AND success_level = 'renamed')
  );

INSERT INTO reply_templates(
  event_kind,
  success_level,
  template_text,
  position,
  is_default
)
SELECT defaults.event_kind, defaults.success_level, defaults.template_text, 0, true
FROM (VALUES
  ('san_check', 'critical',
   '{name}的SanCheck: {roll}/{target} 【{level}】你以异常清醒的意志面对了眼前的恐怖。'),
  ('san_check', 'fumble',
   '{name}的SanCheck: {roll}/{target} 【{level}】恐惧击穿了你最后的心理防线。'),
  ('growth_check', 'success',
   '{skill}：{name}的成长鉴定 {expression}={roll}/{target} 【{level}】1d10={increase}，{old_value}→{new_value}'),
  ('growth_check', 'failure',
   '{skill}：{name}的成长鉴定 {expression}={roll}/{target} 【{level}】数值保持 {old_value}'),
  ('character_rename', 'renamed',
   '{display_name}将角色卡「{old_name}」改名为「{new_name}」。')
) AS defaults(event_kind, success_level, template_text)
WHERE NOT EXISTS (
  SELECT 1
  FROM reply_templates existing
  WHERE existing.event_kind = defaults.event_kind
    AND existing.success_level = defaults.success_level
    AND existing.is_default
);
