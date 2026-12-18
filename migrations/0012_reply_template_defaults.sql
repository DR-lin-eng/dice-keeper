ALTER TABLE reply_templates
  ADD COLUMN is_default boolean NOT NULL DEFAULT false;

-- Rows shipped by migrations have no editor identity. Preserve those rows as
-- examples, while rows created through the admin API remain customizable.
UPDATE reply_templates
SET is_default = true
WHERE updated_by IS NULL;

-- Keep one reference example available for every supported result slot, even
-- when an earlier installation had already replaced or removed its row.
INSERT INTO reply_templates(event_kind, success_level, template_text, position, is_default)
SELECT defaults.event_kind, defaults.success_level, defaults.template_text, 0, true
FROM (VALUES
  ('coc_check', 'critical', '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】漂亮！这是一次大成功。'),
  ('coc_check', 'extreme',  '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】这一步做得非常稳。'),
  ('coc_check', 'hard',     '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】这不是还挺能干的吗？我有改观。'),
  ('coc_check', 'regular',  '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】检定通过。'),
  ('coc_check', 'failure',  '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】这次没有找到突破口。'),
  ('coc_check', 'fumble',   '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】情况似乎变得更糟了。'),
  ('coc_check', 'impale',   '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】准确命中了要害。'),
  ('san_check', 'success',   '{name}的SanCheck: {roll}/{target} 【{level}】你稳住了心神。'),
  ('san_check', 'failure',   '{name}的SanCheck: {roll}/{target} 【{level}】你看上去气色不太好，是看到了什么不该看的吗？'),
  ('temporary_insanity', 'triggered', '智力鉴定 {expression}={roll}/{target} 【{level}】临时疯狂……那么你理解了一些不该知道的东西，脑子一片混乱，恍惚中看到了由无数躯骸构成的如山脉一般的支架……等等，你不会当真了吧？！'),
  ('temporary_insanity', 'avoided',   '智力鉴定 {expression}={roll}/{target} 【{level}】你没有完全理解眼前的恐怖，暂时逃过了疯狂。')
) AS defaults(event_kind, success_level, template_text)
WHERE NOT EXISTS (
  SELECT 1
  FROM reply_templates existing
  WHERE existing.event_kind = defaults.event_kind
    AND existing.success_level = defaults.success_level
    AND existing.is_default
);

CREATE INDEX reply_templates_default_pool
  ON reply_templates(event_kind, success_level, is_default, enabled, position, created_at, id);
