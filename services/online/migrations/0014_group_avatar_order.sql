ALTER TABLE members ADD COLUMN first_join_order BIGINT;

-- Older rosters only record a message cutoff. Keep ties stable across clients.
WITH ranked AS (
    SELECT m.conversation_id, m.account_id,
           row_number() OVER (
               PARTITION BY m.conversation_id ORDER BY m.joined_after, m.account_id
           ) AS position
    FROM members m JOIN conversations c ON c.id = m.conversation_id
    WHERE c.title IS NOT NULL
)
UPDATE members m SET first_join_order = ranked.position
FROM ranked
WHERE m.conversation_id = ranked.conversation_id AND m.account_id = ranked.account_id;
