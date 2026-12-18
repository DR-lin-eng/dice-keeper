CREATE TABLE media_assets (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  purpose text NOT NULL CHECK (purpose IN ('deck_entry', 'reply_template')),
  content_type text NOT NULL CHECK (content_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
  original_name text NOT NULL DEFAULT '',
  byte_size integer NOT NULL CHECK (byte_size BETWEEN 1 AND 5242880),
  sha256 text NOT NULL,
  data bytea NOT NULL,
  created_by uuid NOT NULL REFERENCES users(id),
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX media_assets_sha256 ON media_assets(sha256);

CREATE TABLE deck_entries (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  deck_id uuid NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
  title text NOT NULL DEFAULT '',
  body text NOT NULL DEFAULT '',
  image_asset_id uuid REFERENCES media_assets(id) ON DELETE SET NULL,
  position integer NOT NULL DEFAULT 0 CHECK (position >= 0),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  CHECK (char_length(title) <= 200),
  CHECK (char_length(body) <= 10000),
  CHECK (btrim(title) <> '' OR btrim(body) <> '' OR image_asset_id IS NOT NULL)
);

CREATE INDEX deck_entries_order ON deck_entries(deck_id, position, created_at, id);

INSERT INTO deck_entries(deck_id, body, position)
SELECT d.id, item.value #>> '{}', (item.ordinality - 1)::integer
FROM decks d
CROSS JOIN LATERAL jsonb_array_elements(d.entries) WITH ORDINALITY AS item(value, ordinality)
WHERE jsonb_typeof(d.entries) = 'array'
  AND jsonb_typeof(item.value) = 'string'
  AND btrim(item.value #>> '{}') <> '';

CREATE TABLE reply_templates (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  event_kind text NOT NULL DEFAULT 'coc_check' CHECK (event_kind = 'coc_check'),
  success_level text NOT NULL CHECK (success_level IN ('critical', 'extreme', 'hard', 'regular', 'failure', 'fumble', 'impale')),
  template_text text NOT NULL CHECK (char_length(template_text) BETWEEN 1 AND 1500),
  image_asset_id uuid REFERENCES media_assets(id) ON DELETE SET NULL,
  enabled boolean NOT NULL DEFAULT true,
  updated_by uuid REFERENCES users(id),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE(event_kind, success_level)
);

INSERT INTO reply_templates(event_kind, success_level, template_text) VALUES
  ('coc_check', 'critical', '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】漂亮！这是一次大成功。'),
  ('coc_check', 'extreme',  '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】这一步做得非常稳。'),
  ('coc_check', 'hard',     '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】这不是还挺能干的吗？我有改观。'),
  ('coc_check', 'regular',  '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】检定通过。'),
  ('coc_check', 'failure',  '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】这次没有找到突破口。'),
  ('coc_check', 'fumble',   '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】情况似乎变得更糟了。'),
  ('coc_check', 'impale',   '{name}进行的{skill}鉴定{dice}结果:{expression}={roll}/{target} 【{level}】准确命中了要害。');
