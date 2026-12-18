ALTER TABLE media_assets
  DROP CONSTRAINT IF EXISTS media_assets_purpose_check;

ALTER TABLE media_assets
  ADD CONSTRAINT media_assets_purpose_check CHECK (
    purpose IN ('deck_entry', 'reply_template', 'keyword_reply')
  );

CREATE TABLE keyword_reply_sets (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  keyword text NOT NULL UNIQUE,
  enabled boolean NOT NULL DEFAULT true,
  created_by uuid REFERENCES users(id) ON DELETE SET NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  CHECK (char_length(keyword) BETWEEN 1 AND 200),
  CHECK (keyword = btrim(keyword))
);

CREATE TABLE keyword_reply_candidates (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  keyword_reply_set_id uuid NOT NULL REFERENCES keyword_reply_sets(id) ON DELETE CASCADE,
  reply_text text NOT NULL,
  image_asset_id uuid REFERENCES media_assets(id) ON DELETE SET NULL,
  enabled boolean NOT NULL DEFAULT true,
  position integer NOT NULL DEFAULT 0 CHECK (position >= 0),
  created_by uuid REFERENCES users(id) ON DELETE SET NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  CHECK (char_length(reply_text) BETWEEN 1 AND 1500),
  CHECK (btrim(reply_text) <> '')
);

CREATE INDEX keyword_reply_candidates_pool
  ON keyword_reply_candidates(keyword_reply_set_id, enabled, position, created_at, id);
