CREATE TABLE ai_usage_events (
  id uuid PRIMARY KEY,
  profile_id uuid NOT NULL REFERENCES ai_profiles(id) ON DELETE CASCADE,
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  reserved_tokens bigint NOT NULL CHECK (reserved_tokens > 0),
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX ai_usage_profile_month
  ON ai_usage_events(profile_id, created_at DESC);

CREATE UNIQUE INDEX one_pending_suggestion_per_character_field
  ON state_suggestions(character_id, field)
  WHERE status = 'pending';
