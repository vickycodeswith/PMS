-- Employee profiles extend existing TaskCraft users without duplicating identities.
-- HRM is optional: no external HRM schema is assumed; records are imported through a configured connector.
CREATE TABLE employees (
    id                              uuid PRIMARY KEY,
    workspace_id                    uuid NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    user_id                         uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    employee_number                 text,
    department                      text,
    designation                     text,
    -- full_time | part_time | contract | intern
    employment_type                 text NOT NULL DEFAULT 'full_time',
    manager_id                      uuid REFERENCES users(id) ON DELETE SET NULL,
    joining_date                    date,
    -- active | on_leave | terminated
    status                          text NOT NULL DEFAULT 'active',
    -- Workspace policy: may this member create general company meetings?
    can_create_company_meetings     boolean NOT NULL DEFAULT false,
    hrm_external_id                 text,
    hrm_synced_at                   timestamptz,
    created_by                      uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at                      timestamptz NOT NULL DEFAULT now(),
    updated_at                      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (user_id)
);
CREATE UNIQUE INDEX employees_number ON employees (workspace_id, lower(employee_number)) WHERE employee_number IS NOT NULL;
CREATE UNIQUE INDEX employees_hrm_external ON employees (workspace_id, hrm_external_id) WHERE hrm_external_id IS NOT NULL;
CREATE INDEX employees_workspace ON employees (workspace_id, status);
CREATE INDEX employees_department ON employees (workspace_id, lower(department));
