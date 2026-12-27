-- Meeting Minutes (MoM): project and general company meetings with a notebook, decisions and actions.

CREATE TABLE meetings (
    id              uuid PRIMARY KEY,
    workspace_id    uuid NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    -- NULL = general company meeting; set = project-linked meeting
    project_id      uuid REFERENCES projects(id) ON DELETE CASCADE,
    meeting_type    text NOT NULL CHECK (meeting_type IN ('project', 'company')),
    title           text NOT NULL,
    description     text,
    location        text,
    -- Canonical timestamps in UTC. The API accepts/returns the workspace-local meeting date and times too.
    start_at        timestamptz NOT NULL,
    end_at          timestamptz NOT NULL,
    organizer_id    uuid REFERENCES users(id) ON DELETE SET NULL,
    -- scheduled | in_progress | completed | cancelled
    status          text NOT NULL DEFAULT 'scheduled' CHECK (status IN ('scheduled', 'in_progress', 'completed', 'cancelled')),
    created_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    CHECK (end_at > start_at),
    CHECK ((meeting_type = 'project' AND project_id IS NOT NULL) OR (meeting_type = 'company' AND project_id IS NULL))
);
CREATE INDEX meetings_workspace_start ON meetings (workspace_id, start_at DESC);
CREATE INDEX meetings_project_start ON meetings (project_id, start_at DESC) WHERE project_id IS NOT NULL;
CREATE INDEX meetings_status ON meetings (workspace_id, status);

CREATE TABLE meeting_participants (
    meeting_id      uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    user_id         uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- invited | accepted | declined | attended | absent
    attendance      text NOT NULL DEFAULT 'invited' CHECK (attendance IN ('invited', 'accepted', 'declined', 'attended', 'absent')),
    added_at        timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (meeting_id, user_id)
);
CREATE INDEX meeting_participants_user ON meeting_participants (user_id, meeting_id);

CREATE TABLE meeting_discussions (
    id              uuid PRIMARY KEY,
    meeting_id      uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    title           text NOT NULL,
    details         text NOT NULL DEFAULT '',
    responsible_id  uuid REFERENCES users(id) ON DELETE SET NULL,
    discussion_at   timestamptz NOT NULL DEFAULT now(),
    position        double precision NOT NULL DEFAULT 0,
    created_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX meeting_discussions_meeting ON meeting_discussions (meeting_id, position, discussion_at);

CREATE TABLE meeting_decisions (
    id                      uuid PRIMARY KEY,
    meeting_id              uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    title                   text NOT NULL,
    details                 text NOT NULL DEFAULT '',
    related_discussion_id   uuid REFERENCES meeting_discussions(id) ON DELETE SET NULL,
    decided_at              timestamptz NOT NULL DEFAULT now(),
    created_by              uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at              timestamptz NOT NULL DEFAULT now(),
    updated_at              timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX meeting_decisions_meeting ON meeting_decisions (meeting_id, created_at);

CREATE TABLE meeting_action_items (
    id              uuid PRIMARY KEY,
    meeting_id      uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    title           text NOT NULL,
    description     text NOT NULL DEFAULT '',
    assignee_id     uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    due_date        date,
    -- low | medium | high | urgent
    priority        text NOT NULL DEFAULT 'medium' CHECK (priority IN ('low', 'medium', 'high', 'urgent')),
    -- open | in_progress | completed | cancelled
    status          text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'in_progress', 'completed', 'cancelled')),
    issue_id        uuid REFERENCES issues(id) ON DELETE SET NULL,
    created_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    completed_at    timestamptz
);
CREATE INDEX meeting_action_items_meeting ON meeting_action_items (meeting_id);
CREATE INDEX meeting_action_items_assignee ON meeting_action_items (assignee_id, status);

CREATE TABLE meeting_attachments (
    id              uuid PRIMARY KEY,
    meeting_id      uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    name            text NOT NULL,
    mime            text NOT NULL,
    size            bigint NOT NULL,
    storage_key     text NOT NULL,
    uploaded_by     uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX meeting_attachments_meeting ON meeting_attachments (meeting_id, created_at);

CREATE TABLE meeting_events (
    id              uuid PRIMARY KEY,
    meeting_id      uuid NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    actor_id        uuid REFERENCES users(id) ON DELETE SET NULL,
    action          text NOT NULL,
    data            jsonb NOT NULL DEFAULT '{}',
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX meeting_events_meeting ON meeting_events (meeting_id, created_at DESC);
