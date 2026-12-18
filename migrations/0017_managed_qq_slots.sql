DROP INDEX IF EXISTS bot_connections_single_managed_personal_qq;

UPDATE bot_connections
SET config = jsonb_set(config, '{managed_slot}', '"1"'::jsonb, true)
WHERE kind = 'one_bot11'
  AND config @> '{"managed":true}'::jsonb
  AND NULLIF(BTRIM(config->>'managed_slot'), '') IS NULL;

CREATE UNIQUE INDEX bot_connections_unique_managed_qq_slot
  ON bot_connections ((COALESCE(NULLIF(BTRIM(config->>'managed_slot'), ''), '1')))
  WHERE kind = 'one_bot11'
    AND enabled
    AND config @> '{"managed":true}'::jsonb;
