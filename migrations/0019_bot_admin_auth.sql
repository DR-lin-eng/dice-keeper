CREATE TABLE bot_admin_site_key (
  singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
  key_hash text NOT NULL CHECK (char_length(key_hash) = 64),
  rotated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE bot_admin_grants (
  transport_kind text NOT NULL CHECK (
    transport_kind IN ('qq_official', 'one_bot11', 'simulator')
  ),
  bot_id text NOT NULL CHECK (
    char_length(bot_id) BETWEEN 1 AND 200
  ),
  external_id text NOT NULL CHECK (
    char_length(external_id) BETWEEN 1 AND 200
  ),
  granted_at timestamptz NOT NULL DEFAULT now(),
  last_authenticated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (transport_kind, bot_id, external_id)
);

CREATE INDEX bot_admin_grants_granted_at
  ON bot_admin_grants(granted_at DESC);
