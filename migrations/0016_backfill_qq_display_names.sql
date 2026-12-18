UPDATE chat_messages
SET sender_name = COALESCE(
    NULLIF(btrim(raw #>> '{sender,card}'), ''),
    NULLIF(btrim(raw #>> '{sender,nickname}'), ''),
    NULLIF(btrim(raw #>> '{author,username}'), ''),
    NULLIF(btrim(raw #>> '{author,name}'), ''),
    '调查员'
)
WHERE btrim(sender_name) = '';

WITH latest_names AS (
    SELECT DISTINCT ON (identity_id)
           identity_id,
           sender_name
    FROM chat_messages
    WHERE identity_id IS NOT NULL
      AND btrim(sender_name) <> ''
    ORDER BY identity_id, occurred_at DESC, id DESC
)
UPDATE external_identities identity
SET display_name = latest_names.sender_name
FROM latest_names
WHERE identity.id = latest_names.identity_id
  AND btrim(identity.display_name) = '';
