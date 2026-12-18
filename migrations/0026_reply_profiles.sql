-- A reply profile owns an independent wording pool for every supported event.
-- Existing installations are moved into one default profile so the upgrade is
-- behavior-preserving until an administrator explicitly selects another one.
CREATE TABLE reply_profiles (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name text NOT NULL UNIQUE,
  description text NOT NULL DEFAULT '',
  enabled boolean NOT NULL DEFAULT true,
  is_default boolean NOT NULL DEFAULT false,
  created_by uuid REFERENCES users(id) ON DELETE SET NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  CHECK (char_length(name) BETWEEN 1 AND 80),
  CHECK (name = btrim(name)),
  CHECK (char_length(description) <= 500)
);

CREATE UNIQUE INDEX reply_profiles_name_ci ON reply_profiles (lower(name));
CREATE UNIQUE INDEX reply_profiles_one_default ON reply_profiles (is_default)
  WHERE is_default;

INSERT INTO reply_profiles(name,description,is_default)
VALUES ('默认身份','沿用升级前的夜骰默认回复文案。',true);

ALTER TABLE reply_templates
  ADD COLUMN profile_id uuid REFERENCES reply_profiles(id) ON DELETE CASCADE;

UPDATE reply_templates
SET profile_id = (SELECT id FROM reply_profiles WHERE is_default);

DROP INDEX IF EXISTS reply_templates_one_default_per_slot;
CREATE UNIQUE INDEX reply_templates_one_default_per_profile_slot
  ON reply_templates(profile_id,event_kind,success_level)
  WHERE is_default AND profile_id IS NOT NULL;
CREATE INDEX reply_templates_profile_pool
  ON reply_templates(profile_id,event_kind,success_level,enabled,position,created_at,id);

ALTER TABLE groups
  ADD COLUMN reply_profile_id uuid REFERENCES reply_profiles(id) ON DELETE SET NULL;

ALTER TABLE campaigns
  ADD COLUMN reply_profile_id uuid REFERENCES reply_profiles(id) ON DELETE SET NULL;

ALTER TABLE keyword_reply_sets
  ADD COLUMN reply_profile_id uuid REFERENCES reply_profiles(id) ON DELETE CASCADE;

UPDATE keyword_reply_sets
SET reply_profile_id = (SELECT id FROM reply_profiles WHERE is_default);

ALTER TABLE keyword_reply_sets
  DROP CONSTRAINT IF EXISTS keyword_reply_sets_keyword_key;
DROP INDEX IF EXISTS keyword_reply_sets_keyword_key;
CREATE UNIQUE INDEX keyword_reply_sets_profile_keyword
  ON keyword_reply_sets(reply_profile_id,lower(keyword))
  WHERE reply_profile_id IS NOT NULL;
CREATE INDEX keyword_reply_sets_profile_lookup
  ON keyword_reply_sets(reply_profile_id,keyword,enabled);
