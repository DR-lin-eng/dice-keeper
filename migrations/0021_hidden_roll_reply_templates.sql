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
    (event_kind = 'character_rename' AND success_level = 'renamed') OR
    (event_kind = 'hidden_roll' AND success_level IN (
      'private_result', 'delivered', 'delivery_failed', 'official_notice'
    ))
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
  ('hidden_roll', 'private_result',
   '暗骰结果（群 {group_id}）：{result}'),
  ('hidden_roll', 'delivered',
   '{name}进行了一次暗骰，结果已通过私聊发送。'),
  ('hidden_roll', 'delivery_failed',
   '{name}的暗骰结果无法私发，请先添加机器人好友后重试。'),
  ('hidden_roll', 'official_notice',
   '{name}进行了一次暗骰。QQ 官方机器人暂不支持群临时会话，结果不会在群内公开；KP 可在网页工作台查看。需要机器人私发结果时，请改用 OneBot/NapCat 通道并先添加机器人好友。')
) AS defaults(event_kind, success_level, template_text)
WHERE NOT EXISTS (
  SELECT 1
  FROM reply_templates existing
  WHERE existing.event_kind = defaults.event_kind
    AND existing.success_level = defaults.success_level
    AND existing.is_default
);
