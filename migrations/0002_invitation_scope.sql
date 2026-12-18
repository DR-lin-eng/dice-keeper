ALTER TABLE invitations
  ADD COLUMN group_id uuid REFERENCES groups(id) ON DELETE CASCADE;

CREATE INDEX invitations_active ON invitations(expires_at)
  WHERE accepted_by IS NULL;

