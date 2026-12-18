-- Re-identify the shipped references by their exact text. This keeps manually
-- imported rows with no editor identity customizable after upgrading from 0012.
UPDATE reply_templates
SET is_default = false
WHERE is_default;

WITH defaults(event_kind, success_level, template_text) AS (VALUES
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
), selected AS (
  SELECT defaults.event_kind, defaults.success_level, (
    SELECT candidate.id
    FROM reply_templates candidate
    WHERE candidate.event_kind = defaults.event_kind
      AND candidate.success_level = defaults.success_level
      AND candidate.template_text = defaults.template_text
      AND candidate.updated_by IS NULL
    ORDER BY candidate.position, candidate.created_at, candidate.id
    LIMIT 1
  ) AS id
  FROM defaults
)
UPDATE reply_templates template
SET is_default = true
FROM selected
WHERE selected.id IS NOT NULL
  AND template.id = selected.id;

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

CREATE UNIQUE INDEX reply_templates_one_default_per_slot
  ON reply_templates(event_kind, success_level)
  WHERE is_default;
