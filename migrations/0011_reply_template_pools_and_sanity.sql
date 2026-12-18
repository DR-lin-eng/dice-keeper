ALTER TABLE reply_templates
  DROP CONSTRAINT IF EXISTS reply_templates_event_kind_check,
  DROP CONSTRAINT IF EXISTS reply_templates_success_level_check,
  DROP CONSTRAINT IF EXISTS reply_templates_event_kind_success_level_key;

ALTER TABLE reply_templates
  ADD COLUMN position integer NOT NULL DEFAULT 0 CHECK (position >= 0),
  ADD COLUMN created_at timestamptz NOT NULL DEFAULT now(),
  ADD CONSTRAINT reply_templates_event_result_check CHECK (
    (event_kind = 'coc_check' AND success_level IN (
      'critical', 'extreme', 'hard', 'regular', 'failure', 'fumble', 'impale'
    )) OR
    (event_kind = 'san_check' AND success_level IN ('success', 'failure')) OR
    (event_kind = 'temporary_insanity' AND success_level IN ('triggered', 'avoided'))
  );

CREATE INDEX reply_templates_pool
  ON reply_templates(event_kind, success_level, enabled, position, created_at, id);

INSERT INTO reply_templates(event_kind, success_level, template_text, position) VALUES
  ('san_check', 'success',
   '{name}的SanCheck: {roll}/{target} 【{level}】你稳住了心神。', 0),
  ('san_check', 'failure',
   '{name}的SanCheck: {roll}/{target} 【{level}】你看上去气色不太好，是看到了什么不该看的吗？', 0),
  ('temporary_insanity', 'triggered',
   '智力鉴定 {expression}={roll}/{target} 【{level}】临时疯狂……那么你理解了一些不该知道的东西，脑子一片混乱，恍惚中看到了由无数躯骸构成的如山脉一般的支架……等等，你不会当真了吧？！', 0),
  ('temporary_insanity', 'avoided',
   '智力鉴定 {expression}={roll}/{target} 【{level}】你没有完全理解眼前的恐怖，暂时逃过了疯狂。', 0);
