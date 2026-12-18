CREATE TABLE transport_event_receipts (
  transport_kind text NOT NULL,
  bot_id text NOT NULL,
  external_event_id text NOT NULL,
  received_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (transport_kind, bot_id, external_event_id)
);

CREATE INDEX transport_event_receipts_received_at
  ON transport_event_receipts(received_at);
