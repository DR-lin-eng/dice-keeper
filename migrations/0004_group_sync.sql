CREATE TABLE group_candidates (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  connection_id uuid NOT NULL REFERENCES bot_connections(id) ON DELETE CASCADE,
  transport_kind text NOT NULL CHECK (transport_kind IN ('qq_official', 'one_bot11')),
  external_id text NOT NULL,
  name text NOT NULL,
  member_count bigint,
  source text NOT NULL CHECK (source IN ('onebot_api', 'qq_event')),
  metadata jsonb NOT NULL DEFAULT '{}'::jsonb,
  first_seen_at timestamptz NOT NULL DEFAULT now(),
  last_seen_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (connection_id, external_id)
);

CREATE INDEX group_candidates_transport_external
  ON group_candidates(transport_kind, external_id);
