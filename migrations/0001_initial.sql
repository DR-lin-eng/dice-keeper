CREATE EXTENSION IF NOT EXISTS pgcrypto;

CREATE TYPE user_role AS ENUM ('owner', 'admin', 'keeper');
CREATE TYPE campaign_status AS ENUM ('planned', 'active', 'archived');
CREATE TYPE suggestion_status AS ENUM ('pending', 'applied', 'rejected', 'reverted');

CREATE TABLE users (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  username text NOT NULL UNIQUE,
  display_name text NOT NULL,
  password_hash text NOT NULL,
  role user_role NOT NULL,
  disabled boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX one_owner_only ON users ((role)) WHERE role = 'owner';

CREATE TABLE sessions (
  id uuid PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  token_hash text NOT NULL UNIQUE,
  csrf_token text NOT NULL,
  expires_at timestamptz NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE invitations (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  token_hash text NOT NULL UNIQUE,
  role user_role NOT NULL DEFAULT 'keeper',
  created_by uuid NOT NULL REFERENCES users(id),
  expires_at timestamptz NOT NULL,
  accepted_by uuid REFERENCES users(id),
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE bot_connections (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name text NOT NULL,
  kind text NOT NULL CHECK (kind IN ('qq_official', 'one_bot11', 'simulator')),
  enabled boolean NOT NULL DEFAULT true,
  status text NOT NULL DEFAULT 'disconnected',
  capabilities jsonb NOT NULL DEFAULT '{}'::jsonb,
  encrypted_credentials text,
  config jsonb NOT NULL DEFAULT '{}'::jsonb,
  last_seen_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE groups (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name text NOT NULL,
  external_id text NOT NULL,
  transport_kind text NOT NULL DEFAULT 'qq_official',
  command_prefix text NOT NULL DEFAULT '.',
  default_rule_pack text NOT NULL DEFAULT 'coc7',
  recording_enabled boolean NOT NULL DEFAULT false,
  ai_enabled boolean NOT NULL DEFAULT false,
  welcome_message text,
  preferred_bot_id uuid REFERENCES bot_connections(id),
  settings jsonb NOT NULL DEFAULT '{}'::jsonb,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (transport_kind, external_id)
);

CREATE TABLE group_access (
  group_id uuid NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  access_role text NOT NULL DEFAULT 'keeper',
  PRIMARY KEY (group_id, user_id)
);

CREATE TABLE campaigns (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  group_id uuid NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  name text NOT NULL,
  rule_pack text NOT NULL DEFAULT 'coc7',
  status campaign_status NOT NULL DEFAULT 'planned',
  secret_mode boolean NOT NULL DEFAULT false,
  settings jsonb NOT NULL DEFAULT '{}'::jsonb,
  started_at timestamptz NOT NULL DEFAULT now(),
  ended_at timestamptz
);

CREATE UNIQUE INDEX one_active_campaign_per_group ON campaigns(group_id) WHERE status = 'active';

CREATE TABLE external_identities (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  transport_kind text NOT NULL,
  bot_id text NOT NULL,
  scope_id text NOT NULL,
  external_id text NOT NULL,
  display_name text NOT NULL DEFAULT '',
  linked_user_id uuid REFERENCES users(id),
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (transport_kind, bot_id, scope_id, external_id)
);

CREATE TABLE identity_link_codes (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  source_identity_id uuid NOT NULL REFERENCES external_identities(id) ON DELETE CASCADE,
  code_hash text NOT NULL UNIQUE,
  expires_at timestamptz NOT NULL,
  consumed_by uuid REFERENCES external_identities(id),
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE campaign_members (
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  identity_id uuid NOT NULL REFERENCES external_identities(id) ON DELETE CASCADE,
  role text NOT NULL DEFAULT 'player',
  is_observer boolean NOT NULL DEFAULT false,
  joined_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (campaign_id, identity_id)
);

CREATE TABLE chat_messages (
  id uuid PRIMARY KEY,
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  external_event_id text NOT NULL,
  identity_id uuid REFERENCES external_identities(id),
  sender_name text NOT NULL,
  content text NOT NULL,
  is_command boolean NOT NULL DEFAULT false,
  raw jsonb NOT NULL DEFAULT '{}'::jsonb,
  occurred_at timestamptz NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (campaign_id, external_event_id)
);
CREATE INDEX chat_messages_campaign_time ON chat_messages(campaign_id, occurred_at DESC);

CREATE TABLE characters (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  owner_identity_id uuid REFERENCES external_identities(id),
  name text NOT NULL,
  locked boolean NOT NULL DEFAULT false,
  values jsonb NOT NULL DEFAULT '{}'::jsonb,
  revision bigint NOT NULL DEFAULT 1,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (campaign_id, name)
);

CREATE TABLE roll_records (
  id uuid PRIMARY KEY,
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  actor_identity_id uuid REFERENCES external_identities(id),
  expression text NOT NULL,
  result jsonb NOT NULL,
  visibility text NOT NULL,
  algorithm text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE state_suggestions (
  id uuid PRIMARY KEY,
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  character_id uuid NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
  field text NOT NULL,
  old_value jsonb NOT NULL,
  new_value jsonb NOT NULL,
  rationale text NOT NULL,
  evidence jsonb NOT NULL DEFAULT '[]'::jsonb,
  status suggestion_status NOT NULL DEFAULT 'pending',
  created_by uuid NOT NULL REFERENCES users(id),
  applied_by uuid REFERENCES users(id),
  created_at timestamptz NOT NULL DEFAULT now(),
  transitioned_at timestamptz
);

CREATE TABLE clues (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  title text NOT NULL,
  body text NOT NULL DEFAULT '',
  visibility text NOT NULL DEFAULT 'keeper_only',
  discovered_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE npcs (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  name text NOT NULL,
  kind text NOT NULL DEFAULT 'npc',
  values jsonb NOT NULL DEFAULT '{}'::jsonb,
  notes text NOT NULL DEFAULT '',
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE decks (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  campaign_id uuid REFERENCES campaigns(id) ON DELETE CASCADE,
  name text NOT NULL,
  entries jsonb NOT NULL DEFAULT '[]'::jsonb,
  draw_mode text NOT NULL DEFAULT 'with_replacement',
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE knowledge_entries (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  campaign_id uuid REFERENCES campaigns(id) ON DELETE CASCADE,
  title text NOT NULL,
  aliases text[] NOT NULL DEFAULT '{}',
  body_markdown text NOT NULL,
  source_label text,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE ai_profiles (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name text NOT NULL UNIQUE,
  base_url text NOT NULL,
  encrypted_api_key text NOT NULL,
  model text NOT NULL,
  temperature real NOT NULL DEFAULT 0.2,
  max_output_tokens integer NOT NULL DEFAULT 1200,
  timeout_seconds integer NOT NULL DEFAULT 60,
  monthly_token_budget bigint,
  system_prompt text NOT NULL DEFAULT '',
  enabled boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE announcements (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  title text NOT NULL,
  body text NOT NULL,
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE feedback (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  created_by uuid REFERENCES users(id),
  body text NOT NULL,
  status text NOT NULL DEFAULT 'open',
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE access_lists (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  group_id uuid REFERENCES groups(id) ON DELETE CASCADE,
  identity_id uuid REFERENCES external_identities(id) ON DELETE CASCADE,
  list_type text NOT NULL CHECK (list_type IN ('allow', 'deny')),
  reason text,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (group_id, identity_id, list_type)
);

CREATE TABLE timers (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  label text NOT NULL,
  fires_at timestamptz NOT NULL,
  status text NOT NULL DEFAULT 'scheduled',
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE initiative_entries (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  name text NOT NULL,
  initiative integer NOT NULL,
  dex integer,
  sort_order integer NOT NULL DEFAULT 0,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE config_overrides (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  scope_type text NOT NULL CHECK (scope_type IN ('global', 'connection', 'group', 'campaign')),
  scope_id uuid,
  values jsonb NOT NULL DEFAULT '{}'::jsonb,
  revision bigint NOT NULL DEFAULT 1,
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (scope_type, scope_id)
);

CREATE TABLE audit_events (
  id uuid PRIMARY KEY,
  actor_id uuid REFERENCES users(id),
  action text NOT NULL,
  resource_type text NOT NULL,
  resource_id uuid,
  before_value jsonb,
  after_value jsonb,
  request_id text,
  occurred_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_events_time ON audit_events(occurred_at DESC);

