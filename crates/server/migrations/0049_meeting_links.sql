-- Links between MoM discussion entries, action items and attachments.
ALTER TABLE meeting_attachments ADD COLUMN IF NOT EXISTS discussion_id uuid REFERENCES meeting_discussions(id) ON DELETE SET NULL;
ALTER TABLE meeting_action_items ADD COLUMN IF NOT EXISTS discussion_id uuid REFERENCES meeting_discussions(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS meeting_attachments_discussion ON meeting_attachments (discussion_id) WHERE discussion_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS meeting_action_items_discussion ON meeting_action_items (discussion_id) WHERE discussion_id IS NOT NULL;
