ALTER TABLE group_candidates
  DROP CONSTRAINT IF EXISTS group_candidates_source_check;

ALTER TABLE group_candidates
  ADD CONSTRAINT group_candidates_source_check
  CHECK (source IN ('onebot_api', 'qq_event', 'onebot_event'));
