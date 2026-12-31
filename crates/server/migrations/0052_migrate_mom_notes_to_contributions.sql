-- Non-destructively migrate existing shared meetings.mom_notes values into individual
-- author-attributed meeting_contributions records. meetings.mom_notes is preserved for
-- backward compatibility with existing API callers.
-- Deterministic UUIDs derived from meeting_id keep this migration idempotent.
INSERT INTO meeting_contributions (id, meeting_id, discussion_id, author_id, content, created_at, updated_at)
SELECT
    md5('legacy_mom_note:' || m.id::text)::uuid,
    m.id,
    NULL,
    author.id,
    btrim(m.mom_notes),
    COALESCE(m.mom_saved_at, m.updated_at, m.created_at),
    COALESCE(m.mom_saved_at, m.updated_at, m.created_at)
FROM meetings m
CROSS JOIN LATERAL (
    SELECT u.id
    FROM (VALUES (1, m.mom_saved_by), (2, m.organizer_id), (3, m.created_by)) AS c(ord, user_id)
    JOIN users u ON u.id = c.user_id AND u.workspace_id = m.workspace_id
    ORDER BY c.ord
    LIMIT 1
) AS author
WHERE m.mom_notes IS NOT NULL
  AND btrim(m.mom_notes) <> ''
  AND NOT EXISTS (
      SELECT 1
      FROM meeting_contributions mc
      WHERE mc.meeting_id = m.id
        AND mc.author_id = author.id
        AND btrim(mc.content) = btrim(m.mom_notes)
  )
ON CONFLICT (id) DO NOTHING;
