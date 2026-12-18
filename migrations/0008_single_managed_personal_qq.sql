CREATE UNIQUE INDEX bot_connections_single_managed_personal_qq
  ON bot_connections ((config->>'managed'))
  WHERE kind = 'one_bot11'
    AND enabled
    AND config @> '{"managed":true}'::jsonb;
