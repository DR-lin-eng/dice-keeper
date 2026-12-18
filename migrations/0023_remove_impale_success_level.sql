-- COC 7 treats impale as a weapon damage effect, not a success level. Keep
-- administrator-authored wording by moving it into the extreme-success pool.
DELETE FROM reply_templates
WHERE event_kind = 'coc_check'
  AND success_level = 'impale'
  AND is_default;

UPDATE reply_templates
SET success_level = 'extreme', updated_at = now()
WHERE event_kind = 'coc_check'
  AND success_level = 'impale';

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
    ))
  );

-- Roll history is JSONB. Normalize every path currently emitted by checks and
-- SanCheck so old records remain readable after removing the Rust enum variant.
UPDATE roll_records
SET result = jsonb_set(result, '{level}', to_jsonb('extreme'::text), false)
WHERE result ->> 'level' = 'impale';

UPDATE roll_records
SET result = jsonb_set(result, '{check,level}', to_jsonb('extreme'::text), false)
WHERE result #>> '{check,level}' = 'impale';

UPDATE roll_records
SET result = jsonb_set(
  result,
  '{temporary_insanity,check,level}',
  to_jsonb('extreme'::text),
  false
)
WHERE result #>> '{temporary_insanity,check,level}' = 'impale';
