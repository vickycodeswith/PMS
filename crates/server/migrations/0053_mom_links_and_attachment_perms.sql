-- Individual author-attributed video recording links per meeting.
-- Allows multiple authorized workspace members (Owner, Admin, Member) to add, edit,
-- and delete their own recording links without overwriting anyone else's link.
CREATE TABLE IF NOT EXISTS meeting_recording_links (
    id         uuid PRIMARY KEY,
    meeting_id uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    author_id  uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    url        text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS meeting_recording_links_meeting ON meeting_recording_links (meeting_id, created_at ASC, id ASC);

-- Non-destructively migrate existing meetings.recording_url values into individual
-- author-attributed meeting_recording_links records. meetings.recording_url is preserved
-- for backward compatibility with existing API callers.
INSERT INTO meeting_recording_links (id, meeting_id, author_id, url, created_at, updated_at)
SELECT
    md5('legacy_mom_recording:' || m.id::text)::uuid,
    m.id,
    author.id,
    btrim(m.recording_url),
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
WHERE m.recording_url IS NOT NULL
  AND btrim(m.recording_url) <> ''
  AND NOT EXISTS (
      SELECT 1
      FROM meeting_recording_links rl
      WHERE rl.meeting_id = m.id
        AND rl.author_id = author.id
        AND btrim(rl.url) = btrim(m.recording_url)
  )
ON CONFLICT (id) DO NOTHING;
