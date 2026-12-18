CREATE TABLE deck_draw_states (
  deck_id uuid NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
  campaign_id uuid NOT NULL REFERENCES campaigns(id) ON DELETE CASCADE,
  remaining_indices integer[] NOT NULL DEFAULT '{}',
  entry_count integer NOT NULL,
  revision bigint NOT NULL DEFAULT 1,
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (deck_id, campaign_id)
);

