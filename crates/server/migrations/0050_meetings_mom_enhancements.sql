-- Enhance meetings & MoM with organization scope, room booking, structured MoM table,
-- recording links, notes, post-meeting tagging, and member contributions.

ALTER TABLE meetings
    ADD COLUMN IF NOT EXISTS organization_id uuid REFERENCES organizations(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS room_number text,
    ADD COLUMN IF NOT EXISTS mom_notes text,
    ADD COLUMN IF NOT EXISTS recording_url text,
    ADD COLUMN IF NOT EXISTS mom_saved_at timestamptz,
    ADD COLUMN IF NOT EXISTS mom_saved_by uuid REFERENCES users(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS meetings_org_start ON meetings (organization_id, start_at DESC) WHERE organization_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS meetings_room_time ON meetings (workspace_id, lower(room_number), start_at, end_at)
    WHERE room_number IS NOT NULL AND status <> 'cancelled';
CREATE INDEX IF NOT EXISTS meetings_created ON meetings (workspace_id, created_at DESC);

-- Track post-meeting tagged members separately without altering original meeting attendance.
ALTER TABLE meeting_participants
    ADD COLUMN IF NOT EXISTS added_after_meeting boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS added_by uuid REFERENCES users(id) ON DELETE SET NULL;

-- Structured MoM discussion points: multiple involved members per point.
CREATE TABLE IF NOT EXISTS meeting_discussion_members (
    discussion_id uuid NOT NULL REFERENCES meeting_discussions(id) ON DELETE CASCADE,
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    added_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    added_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (discussion_id, user_id)
);
CREATE INDEX IF NOT EXISTS meeting_discussion_members_user ON meeting_discussion_members (user_id);

-- Backfill existing responsible_id values into meeting_discussion_members.
INSERT INTO meeting_discussion_members (discussion_id, user_id, added_by, added_at)
SELECT id, responsible_id, created_by, created_at FROM meeting_discussions WHERE responsible_id IS NOT NULL
ON CONFLICT DO NOTHING;

-- Post-meeting contributions by involved members (preserves original organizer MoM content).
CREATE TABLE IF NOT EXISTS meeting_contributions (
    id            uuid PRIMARY KEY,
    meeting_id    uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    discussion_id uuid REFERENCES meeting_discussions(id) ON DELETE SET NULL,
    author_id     uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    content       text NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS meeting_contributions_meeting ON meeting_contributions (meeting_id, created_at);
CREATE INDEX IF NOT EXISTS meeting_contributions_discussion ON meeting_contributions (discussion_id) WHERE discussion_id IS NOT NULL;
