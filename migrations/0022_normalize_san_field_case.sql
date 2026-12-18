-- Character fields are case-insensitive for ASCII COC names. Keep the exact
-- lowercase value when a legacy sheet contains both san and San/SAN.
WITH affected AS (
  SELECT
    c.id,
    COALESCE(
      c.values -> 'san',
      (
        SELECT entry.value
        FROM jsonb_each(c.values) AS entry(key, value)
        WHERE lower(entry.key) = 'san'
        ORDER BY entry.key
        LIMIT 1
      )
    ) AS san_value,
    ARRAY(
      SELECT field.key
      FROM jsonb_object_keys(c.values) AS field(key)
      WHERE lower(field.key) = 'san'
    ) AS san_keys
  FROM characters c
  WHERE EXISTS (
    SELECT 1
    FROM jsonb_object_keys(c.values) AS field(key)
    WHERE lower(field.key) = 'san' AND field.key <> 'san'
  )
)
UPDATE characters c
SET values = (c.values - affected.san_keys)
             || jsonb_build_object('san', affected.san_value),
    revision = c.revision + 1,
    updated_at = clock_timestamp()
FROM affected
WHERE c.id = affected.id;

-- Avoid violating the pending-suggestion uniqueness constraint when legacy
-- AI suggestions differ only by SAN casing.
WITH duplicates AS (
  SELECT id,
         row_number() OVER (
           PARTITION BY character_id
           ORDER BY (field = 'san') DESC, created_at DESC, id DESC
         ) AS position
  FROM state_suggestions
  WHERE status = 'pending' AND lower(field) = 'san'
)
UPDATE state_suggestions suggestion
SET status = 'rejected',
    transitioned_at = clock_timestamp()
FROM duplicates
WHERE suggestion.id = duplicates.id AND duplicates.position > 1;

UPDATE state_suggestions
SET field = 'san'
WHERE lower(field) = 'san' AND field <> 'san';
