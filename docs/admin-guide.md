# PMS admin guide

For workspace owners and administrators, and for project admins. It walks through the settings in
the app; server configuration (environment variables, sign-in providers, e-mail, storage) is in
the [README](../README.md#configuration).

- [Roles at a glance](#roles-at-a-glance)
- [Setting up the workspace](#setting-up-the-workspace)
- [People and teams](#people-and-teams)
- [Signing in and security](#signing-in-and-security)
- [Projects](#projects)
- [Integrations](#integrations)
- [Privacy and retention](#privacy-and-retention)
- [Running PMS](#running-taskcraft)
- [SaaS improvements](#saas-improvements-admin-registration-email-verification-password-visibility-hrm-mom-component-labels)

## Roles at a glance

| Role | Can |
|---|---|
| **Owner** | everything; the only one who can change or remove administrators |
| **Admin** | *Administration*: workspace settings, people, teams, time categories, webhooks, imports, the audit log; every project |
| **Member** | work in the projects they're part of; create projects; create meetings when policy permits |
| **Guest** | only the projects they're added to; don't see e-mail addresses; can only view explicitly shared meetings |

Inside a project, people and teams have a **project role**: *viewer* (reads), *member* (works on
issues) or *admin* (project settings). Every project has a **default role** for workspace members
who aren't listed (none, viewer, member or admin), so a project can be open to everyone or kept to
its members.

## Setting up the workspace

The first visit to a new server asks for the workspace's name and the owner's account (with sample
projects if you like). Then *Administration → Overview*:

- **Workspace**: name, accent colour, **default language** (people can still choose their own; it is
  also the language search understands word forms in), the first day of the week, the **default
  time zone** (times on screen and the morning digest for people who haven't set one) and the
  **date format** (as the language writes dates, day-month-year, month-day-year or ISO).
- **Logo**: a PNG, JPEG, GIF or WebP up to 512 KB, shown in the top bar.
- **Announcement**: a message at the top of every page — planned maintenance, a new process —
  as information or a warning, until a date or until you take it down. People can close it; a new
  one shows again.
- **Features**: turn off what the workspace doesn't use — time tracking, votes, the service desk
  portal, automation, sharing with links, AI assistance, calendar feeds. They disappear for everyone and the API refuses them;
  turning one on again brings everything back as it was.
- **Uploads**: blocked file endings (`exe, bat, cmd, …`) and a size limit. With a virus scanner set
  up on the server every file is checked before it's stored; the card says whether one is.
- **Retention**: how long the trash, the audit log, e-mail logs and read notifications are kept.
- **E-mail**: whether outgoing mail is configured, the sender, and what waits in the outbox; send a
  test message.
- **Two-factor authentication**: required for nobody, for owners and admins, or for everyone.
- **Allow registration**: toggles self-registration at `/register`; when `off`, only admins can add users.

## People and teams

*Administration → Users*: invite people by e-mail (they get an invitation link when e-mail is set
up; otherwise copy the link from their menu), choose their role, and later **deactivate** them
(they can't sign in; their work stays) or **remove them for good** — their name becomes "Former
user …", their e-mail address, sessions, tokens and photo are deleted, and their open issues are
unassigned, while their comments and history stay. From a person's menu you can also reset their
second factor (when they lost their phone), take down their profile photo and download their
personal data.

*Administration → Teams* (or *People & teams*): teams group people for project roles, security
levels, restricted comments and assignment. With single sign-on, teams can follow the groups of
the identity provider.

### Provisioning (SCIM)

Single sign-on creates accounts when people first sign in and updates their teams when they sign
in again. *Administration → Provisioning* closes the gap: with **SCIM 2.0** the identity provider
(Microsoft Entra ID, Okta, OneLogin, …) creates accounts ahead of time, keeps names, addresses
and groups in step, and **deactivates** people who leave — their sessions end and their API
tokens are revoked at once. Nobody is deleted by provisioning: comments, time logs and history
stay, and a person the directory re-enables is active again.

1. *Add a token*, name it after the identity provider, and — if that directory also signs people
   in — pick its single sign-on provider, so that its groups are the same teams the group sync
   at sign-in manages. Choose whether the people it creates are members or guests.
2. In the identity provider's provisioning settings enter the **SCIM address** shown on the page
   (`https://tasks.example.com/scim/v2`) as the tenant URL / base URL, and the token as the secret
   (bearer) token. The token is shown once; delete it and make a new one if it's lost.
3. Assign the people and groups to provision. An existing account with the same e-mail address is
   taken over rather than doubled; a group becomes a team (a team of your own with the same name
   is never taken over — the directory's gets a suffix).

The page shows per token how many people and teams it provisions, its last request and the last
error; every change is in the audit log (`scim.…`). The workspace owner can't be deactivated by
a directory. Supported: `/Users` and `/Groups` with `filter` (`userName`, `externalId`,
`displayName` … `eq`), paging, `PUT`, `PATCH` (add / replace / remove, with or without paths) and
`DELETE` (a person is deactivated; a group's team is removed), `/ServiceProviderConfig`,
`/ResourceTypes`, `/Schemas`. Passwords aren't provisioned.

### Admin → Users: new user flows

- **Self-registration** (`/register`): new users register with full name, email, new password,
  confirm password. Eye toggle shows/hides passwords. Registration is pending until the user
  clicks the verification link e-mailed (or copied from the URL). Unverified accounts cannot log in.
  `TASKCRAFT_ALLOW_REGISTRATION` must be `on`.
- **Admin-created user**: *Administration → Users → Add person*: full name, email, role
  (Admin/Member/Guest), optional team assignment. The admin can choose **Invitation link** (Method A)
  or **Set password now** (Method B).
  - **Method A** (invitation link): generates a secure unique expiring link; the admin copies the
    link or uses the manual Gmail workflow (see below). The user clicks the link, sees the
    invitation, and sets their password. Links expire after `TASKCRAFT_INVITE_EXPIRY_DAYS` (default 7).
  - **Method B** (set password now): the admin sets a password and confirm password (with eye
    toggles). The user immediately logs in with the new password. On first login, the system
    flags `must_change_password` and the user is prompted to change their password.
- **Resend invitation**: `POST /users/{id}/invitation/resend` returns `{url,emailed,invitation:{to,subject,body,url,role,expiresAt}}`; defaults to `sendEmail:false` for manual Gmail workflow.
- **Revoke invitation**: `DELETE /users/{id}/invitation` → 204; revokes pending invitation links and
  deactivates an invited account so the link can no longer be used.
- **Verification link**: `POST /users/{id}/verification-link` creates and optionally e-mails a fresh
  verification link for a pending self-registration, so an admin can pass it on when SMTP is unavailable.
- **Employee import** (HRM): `GET /hrm/status` shows whether HRM import is configured. If
  `TASKCRAFT_HRM_URL` is set, `POST /hrm/import` pulls employee records from the configured
  connector. Existing people are matched by e-mail (never duplicated); new people get an invited
  account and a manual invitation link. No e-mail is sent automatically. HRM import is disabled
  when `TASKCRAFT_HRM_URL` is not set (returns 503 `Unavailable`). Configure an HRM connector
  endpoint and restart PMS to enable. The contract is a JSON array or
  `{users|employees:[...]}`; duplicate user/email prevention is enforced.

*Administration → Provisioning*: SCIM 2.0 integration (see above).

## Signing in and security

Sign-in methods are configured on the server: passwords, OpenID Connect, GitHub, LDAP / Active
Directory and SAML, and whether password sign-in is allowed at all — see
[Sign-in](../README.md#sign-in-sso-ldap--active-directory-saml). People can add an authenticator
app and passkeys themselves; *Two-factor authentication* in the overview makes it required.
Sessions end after `TASKCRAFT_SESSION_DAYS`, and after `TASKCRAFT_SESSION_IDLE_MINUTES` without a
request when that's set.

The **audit log** (*Administration → Audit log*) records sign-ins, changes to people and roles,
workspace settings, imports, exports, share links, infected uploads and more.

Password visibility: eye toggle consistently shown on registration, login, password reset,
password change, invitation setup, and admin-created user password forms.

## Projects

*Projects → New project* starts from a template: **Scrum** (backlog and sprints), **Kanban** (one
board), **Issue tracker** (a workflow for bugs and requests) or **Work plan** (tasks and milestones
with dates, for teams outside software). A project can be a **subproject** of another; filters and
reports can then include the whole tree.

*Project settings* (project admins):

- **Details**: name, key (old keys keep working in links and searches), icon, colour, lead,
  description, estimation in points or hours, the parent project, the WikiCraft space.
- **Members**: people and teams with their project role, and the default role for everyone else.
- **Permissions**: who may delete or move issues, plan sprints, manage releases, edit others'
  comments, log time for others and change who sees an issue; and **security levels** for private
  issues (by role, teams or people, with a default for new issues).
- **Workflow**: statuses with their category (to do, in progress, done), free or restricted
  transitions, and rules per status — who may move issues there, which fields must be filled, a
  required comment, the resolutions to choose from. A status can also carry an **approval**:
  issues entering it wait for a decision by the people, teams, project roles, person field,
  assignee, reporter or requester you name — in up to five steps (one after another or all at
  once), each needing one, all, a number or a share of approvals — and then move to the status
  you chose for approved or rejected. Reminders, a timeout (hand the step to someone, skip it or
  reject), whether whoever asks may approve too, and whether service-level clocks pause
  meanwhile are set there as well. With nobody left to ask (everyone excluded or gone), the
  project's lead is asked, else its admins. Deleting a status an approval leads to turns that
  approval off.
- **Issue types**: icons, levels (epic, standard, sub-task), a description template, and per type
  which fields are hidden or required.
- **Fields & components**: custom fields (text, number, select, multi-select, date, person,
  checkbox, link) and components with their leads. **Components** now also support an optional
  **color** (`#rrggbb` or null). Workspace admins also add **fields of all projects** there — one
  definition every project of the workspace has, so searches, filters, dashboards and exports line
  up across projects — or share a project's field with all projects: fields of the same name in
  other projects merge into it, their values come along (choices matched by label).
- **Boards**: columns and the statuses in them, WIP limits, a base filter, quick filters, card
  fields and swimlanes.
- **Templates**: issue templates, and recurring issues created on a schedule.
- **Automation**: rules that act when something happens (created, status changed, commented, …)
  or on a schedule, if a TQL condition matches: set the status, priority or sprint, assign, add a
  label, comment, notify people or post to a chat channel.
- **Service levels**: goals for first response and resolution by priority (in calendar hours), a
  queue sorted by what's due, and alerts when a goal is missed.
- **E-mail**: an address that turns messages into issues and replies into comments; who may write.
- **Service desk**: the request form (public, with its fields and spam protection) and the portal
  where requesters follow their requests.
- **Sharing**: read-only links for people without an account — a status page (issues from a TQL
  query) or the roadmap — with an optional password and end date. Private issues and restricted
  comments never show; names only when you choose so. Revoking a link stops it at once.
- **Import**: issues from a CSV file into this project.
- **Trash**: deleted issues, restorable until the retention period ends.
- **Export, archive or delete**: workspace admins export the project as a `.zip` that another
  PMS imports (*Administration → Import*); archived projects are read-only and hidden from
  the project list; deleting removes the project with everything in it.

## MoM (Meeting Minutes)

### Meeting types

- **Project Meeting**: linked to a specific project; accessible to people with access to that project.
- **General Company Meeting**: company-wide, no project required; subject to meeting policy.

### Creating meetings

- *Meetings → New meeting*: choose **Project Meeting** or **General Company Meeting**.
- **Fields**: title, meeting type, optional project (for project meetings), meeting date, start time,
  closing/end time, auto-calculated duration, location/link, description, status (Scheduled/In
  progress/Completed/Cancelled).
- **Duration**: auto-calculated from start/end times; if `endTime < startTime`, implies crossing
  midnight unless explicit `endDate` is set; equal times are rejected; max 7 days.
- **Meeting policy**: stored in workspace settings → `meetings`:
  - `allowMemberCompanyMeetings` (default `true`): whether members can create general company meetings
  - `allowMemberProjectMeetings` (default `true`): whether members can create project meetings they can access
  - `allowParticipantMinutes` (default `true`): whether active participants may add minutes
  - Per-employee `can_create_company_meetings`: grants a specific member the ability to create company meetings

### Participant management

- Add participants by user ID; set attendance: Invited, Accepted, Declined, Attended, Absent
- Organizer is auto-added as participant; members cannot set another organizer; only admins choose
  organizer on create
- Members can change their own attendance; organizers and admins can set anyone's attendance

### Notebook (discussion entries)

- Add/edit/delete per permissions
- Reorder entries
- Each entry: title, details, responsible person, timestamp, related decisions/action items, attachments
- View prior discussions; history view: All, Project, General Company, Upcoming, Completed, Cancelled

### Decisions section

- Title, description, assigned employee, due date, priority (low|medium|high|urgent), status
  (Open|In progress|Completed|Cancelled), related meeting, optional related project task
- Link/create without duplicate tasks; refuses 409 if action item already has a task

### Action items section

- Title, description, assigned employee, due date, priority (low|medium|high|urgent), status
  (Open|In progress|Completed|Cancelled), related meeting, optional related project task
- `POST /meetings/{id}/actions/{aid}/issue` returns 201 `{issue:{id,key,title}}` and 409 if already linked

### Meeting views

- **All**, **Project**, **General Company**, **Upcoming**, **Completed**, **Cancelled**
- Search, filters, date range, project, participant
- **Meeting detail**: info header, status quick select, print/export Markdown, edit/delete,
  participants + attendance management dialog, notebook timeline with add/edit/delete/reorder/attachments,
  decisions CRUD, action items CRUD with priority/status/assignee/due/link or create task, attachments
  upload/delete, audit history, permission-gated actions, confirmations, toasts

### Meeting permissions

| Role | Can create | Can view | Can add minutes |
|---|---|---|---|
| **Admin** | Always | All authorized | Yes (if `allowParticipantMinutes`) |
| **Member** | When `allowMemberCompanyMeetings` (company) or `allowMemberProjectMeetings` (project) | Company meetings, accessible project meetings, own meetings, participant meetings | Yes (if `allowParticipantMinutes` + active participant + (company or project viewer) + non-guest) |
| **Guest** | Never | Explicitly shared meetings only | No |

- `/me` returns `canCreateCompanyMeetings` / `canCreateProjectMeetings` computed from effective policy
  + employee grant
- Company meetings: guest can view only if they are a participant; member sees company meetings,
  accessible project meetings, own meetings, participant meetings
- Project meetings: guest can view if participant or project viewer; member sees accessible project
  meetings, own meetings, participant meetings

### Meeting minutes export

- `GET /meetings/{id}/minutes.md` returns Markdown export (no CSRF header for GET; mutating requests
  require `x-taskcraft: 1`)
- Supported for printing or PDF conversion when the existing architecture supports it

## Custom project component labels and colors

- **Project → Project settings → Fields & components → Components**: configurable per-project custom
  component names/labels (+ color)
- **Add**: enter name, description, lead ID, color (`#rrggbb` or leave null for no color); save
- **Edit**: inline rename/description/lead; color swatch can be changed
- **Delete**: confirmation with data-preserving wording; removes from project only, not from workspace
- Color is persisted in DB; component CRUD stays project-admin-only
- Backend color validation: `#rrggbb` or null
- Isolated by project; preserves existing projects/data

### Example

| Component | Color |
|---|---|
| Backend | `#4A90E2` |
| Frontend | `#F5A623` |
| Design | `#7ED321` |

## Integrations

- **Webhooks** (*Administration → Webhooks*): signed JSON events for your own services, or readable
  messages for chat channels (Slack and compatible ones such as Mattermost, Microsoft Teams, Google
  Chat). Private issues and restricted comments never go to chat channels. Failed deliveries are
  retried; each webhook shows how its last delivery went.
- **WikiCraft**: pages linked to issues with live titles, a project's wiki space, pages created
  from issues, sprints and releases — see [WikiCraft integration](../README.md#wikicraft-integration).
- **AI assistants** through the built-in MCP server, with each person's own permissions — see
  [AI assistants (MCP)](../README.md#ai-assistants-mcp).
- **AI assistance**: once the server has a model — Claude through the Anthropic API, or a model
  running in your own network (Ollama, llama.cpp, vLLM, LM Studio, LocalAI) or at another
  OpenAI-compatible service, see [AI assistance](../README.md#ai-assistance) — people can
  summarize long threads and search in plain words. Only what the person asking may read is
  sent, and only when they ask; each person gets `TASKCRAFT_AI_PER_HOUR` requests an hour.
  *Features* shows which model is set up and lets you turn it off for the workspace.

## Privacy and retention

- Everyone downloads what PMS keeps about them (*Profile & settings → My data*);
  administrators can download it for anyone.
- **Retention** rules delete old trash, audit entries, e-mail logs and read notifications.
- Removing a person anonymizes them, as described above.
- Imports, backups and project exports contain personal data: keep the files safe and delete them
  when you're done.

## Running PMS

- **Upgrades**: start the new version; database migrations run on start. Take a backup first.
- **Backups**: `taskcraft backup FILE` writes the whole workspace with its files in one consistent
  file while the server runs; `taskcraft restore FILE` loads it into an empty database — see
  [Backup and restore](../README.md#backup-and-restore). A single project moves with *Export
  project*.
- **Monitoring**: `/api/health` (the process), `/api/ready` (with the database), Prometheus metrics
  at `/api/metrics` with `TASKCRAFT_METRICS_TOKEN`, JSON logs with `TASKCRAFT_LOG_FORMAT=json` —
  see [Monitoring](../README.md#monitoring).
- **Several replicas** share the database and the file storage (S3-compatible); background work
  (e-mails, schedules, imports) is coordinated through the database.

## SaaS improvements: admin registration + email verification + password visibility + HRM + MoM + component labels

### Admin registration and email verification

1. **Enable self-registration**: set `TASKCRAFT_ALLOW_REGISTRATION=true` in environment variables
   and restart PMS. The `/register` endpoint becomes available.
2. **User registers**: visits `/register`, enters full name, email, new password, confirm password.
   Eye toggle shows/hides passwords. Registration submits to `POST /auth/register` → 201 `{ok,
   verificationRequired, emailed}`. The account is created in `pending` status.
3. **Verification link e-mailed** (or copied): the response includes `inviteUrl` with a token.
   - If SMTP is configured, the verification e-mail is sent automatically.
   - If SMTP is unavailable, `sendEmail:false` (default for manual workflow); the admin copies
     the URL from `inviteUrl` and shares it with the user.
4. **User clicks verification link**: `POST /auth/verify-email` with `{token: "..."}` → 200 `{ok:
   true}`. Account status changes to `active`.
5. **User can now log in**: `POST /auth/login` with email/password → 200. Role is derived from DB:
   Admin/Owner, Member, Guest.
6. **Admin resends verification**: `POST /users/{id}/verification-link` → `{url, emailed}`; the admin
   can e-mail the link or copy it for manual sharing.
7. **Unverified account cannot log in**: `POST /auth/login` with pending account → 403
   `Unverified account cannot log in`.

### User creation, invitation links, password setup and manual Gmail workflow

#### Method A: Invitation link

1. Admin goes to *Administration → Users → Add person*.
2. Enters full name, email, role (Admin/Member/Guest), optional team assignment.
3. Selects **Invitation link** (Method A).
4. System generates a secure unique expiring link; the response includes:
   - `url`: the full invitation URL with token
   - `emailed`: whether SMTP sent the e-mail (default `false` for manual workflow)
   - `invitation`: `{to, subject, body, url, role, expiresAt}`
5. Admin **copies the link** or uses the manual Gmail workflow (see below).
6. User clicks the link → sees invitation page → sets password (with eye toggles, confirm password,
   strength validation).
7. User logs in with the new password; role is derived from DB.

#### Method B: Set password now

1. Admin goes to *Administration → Users → Add person*.
2. Enters full name, email, role, optional team assignment.
3. Selects **Set password now** (Method B).
4. Admin sets password + confirm password (with eye toggles).
5. System creates the user immediately; `must_change_password` is tracked on the user model.
6. User logs in immediately; on first login they are prompted to change their password.
7. After password change, the account is fully active.

#### Manual Gmail workflow (never claim auto-sent)

1. Admin creates invitation via `POST /users/{id}/invitation/resend` with `sendEmail:false`.
2. Response returns `{url, emailed: false, invitation:{to, subject, body, url, role, expiresAt}}`.
3. Admin opens Gmail compose new tab:
   ```
   https://mail.google.com/mail/?view=cm&fs=1&to={urlencoded(to)}&su={urlencoded(subject)}&body={urlencoded(body)}
   ```
4. Admin sends the e-mail manually to the recipient.
5. The invitation link in the e-mail expires after `TASKCRAFT_INVITE_EXPIRY_DAYS` (default 7).
6. Admin can resend a fresh link anytime; each resend defaults to `sendEmail:false`.

**SMTP configuration**: outgoing mail is configured via `TASKCRAFT_S3_BUCKET` / `_ENDPOINT` / `_REGION`
/ `_ACCESS_KEY_ID` / `_SECRET_ACCESS_KEY` for attachments; e-mail sending uses the SMTP settings
defined in the workspace *E-mail* configuration. When SMTP is unavailable, the manual Gmail workflow
is the default (`sendEmail:false`). Test e-mail delivery via *Administration → Overview → E-mail → Send
test message*.

### Employee management and HRM integration

1. **Check HRM status**: `GET /hrm/status` returns `{enabled, source, explanation, contract}`.
   - If `TASKCRAFT_HRM_URL` is not set: `enabled: false`, `explanation: "HRM import is disabled because
     TASKCRAFT_HRM_URL is not set. Configure an HRM connector endpoint on the server and restart
     PMS to enable imports."`, `contract: null`.
   - If `TASKCRAFT_HRM_URL` is set: `enabled: true`, `source: "configured"`, `explanation: ""`,
     `contract: "{users|employees:[...]}"`.
2. **Run HRM import**: `POST /hrm/import` returns `{created, updated, skipped, duplicates, errors, invitations}`.
   - Existing people matched by e-mail (never duplicated).
   - New people get an invited account and a manual invitation link.
   - No e-mail is sent automatically (`sendEmail:false`).
3. **HRM import is feature-gated**: when `TASKCRAFT_HRM_URL` is not set, the endpoint returns 503
   `Unavailable` and HRM is hidden/disabled in the UI with explanation.
4. **Configure HRM connector**: set `TASKCRAFT_HRM_URL` and optionally `TASKCRAFT_HRM_TOKEN` in
   environment variables, restart PMS. The contract is a JSON array or
   `{users|employees:[...]}` with at minimum `email` and `name` fields per entry.
5. **Employee import workflow**:
   - People already in the workspace (matching e-mail) are kept as-is, never duplicated.
   - New people receive an `invited` status account with a manual invitation link.
   - Admins can view the import result and manage invitations from *Users*.

### MoM meetings: meeting duration, start/end times, minutes, decisions and action items

#### Meeting timing

- **Start time** and **closing/end time** are set per meeting.
- **Duration** is auto-calculated from start/end times.
- If `endTime < startTime`, it implies crossing midnight **unless** an explicit `endDate` is set.
- Equal start and end times are rejected.
- Maximum meeting duration: 7 days.
- Meetings store UTC `start_at`/`end_at`; the UI returns local `date/startTime/endTime/endDate/durationSeconds/durationMinutes`.

#### Creating a meeting

1. Go to *Meetings → New meeting*.
2. Choose **Project Meeting** (linked to a project) or **General Company Meeting** (company-wide).
3. Fill in: title, project (for project meetings), date, start time, end time, location/link, description.
4. Status defaults to **Scheduled**.
5. Click **Create**.

#### Adding discussions (notebook entries)

1. Open a meeting detail page.
2. Go to the **Notebook** tab.
3. Click **Add discussion entry**.
4. Enter: title, details, responsible person.
5. Optionally add attachments.
6. Click **Save**.
7. Reorder entries by dragging or using the order dialog.
8. View prior discussions; filter by All, Project, General Company, Upcoming, Completed, Cancelled.

#### Adding decisions

1. In the meeting detail, go to the **Decisions** section.
2. Click **Add decision**.
3. Enter: title, description, assigned employee, due date, priority (low|medium|high|urgent),
   status (Open|In progress|Completed|Cancelled), related meeting.
4. If the decision should create a project task, use the **link/create task** button (refuses 409 if
   already linked).
5. Click **Save**.

#### Adding action items

1. In the meeting detail, go to the **Action items** section.
2. Click **Add action item**.
3. Enter: title, description, assigned employee, due date, priority (low|medium|high|urgent),
   status (Open|In progress|Completed|Cancelled), related meeting.
4. Optionally link to a project task via **Create task** (refuses 409 if already linked).
5. Click **Save**.

#### Setting participant attendance

1. Open meeting detail → **Participants** tab.
2. Add users by ID or search.
3. Set attendance for each: Invited, Accepted, Declined, Attended, Absent.
4. Organizer is auto-added as participant; members can change their own attendance; organizers
   and admins can set anyone's attendance.

### Company-wide and project-linked meetings

#### Company-wide meetings (General Company Meeting)

- Subject to workspace policy: `allowMemberCompanyMeetings` (default `true`).
- Admin always allowed; members allowed when policy permits; guests cannot create.
- Visible to: Admin (all), Member (company meetings + accessible project meetings + own meetings +
  participant meetings), Guest (only if they are a participant).

#### Project-linked meetings (Project Meeting)

- Subject to policy: `allowMemberProjectMeetings` (default `true`) + per-employee
  `can_create_company_meetings` grant.
- Admin always allowed; members can create for projects they can access; guests cannot create.
- Visible to: Admin (all), Member (project meetings for accessible projects + own meetings +
  participant meetings), Guest (if participant or project viewer).

### Meeting permissions by role

| Role | Create company meetings | Create project meetings | View meetings | Add minutes |
|---|---|---|---|---|
| **Admin** | Always | Always | All authorized | Yes (if `allowParticipantMinutes`) |
| **Member** | When `allowMemberCompanyMeetings` | When `allowMemberProjectMeetings` + project access | Company + project (accessible) + own + participant | Yes (if `allowParticipantMinutes` + active participant + (company or project viewer) + non-guest) |
| **Guest** | Never | Never | Explicitly shared only (participant or project viewer) | No |

### `/me` response additions

```json
{
  "canCreateCompanyMeetings": true,
  "canCreateProjectMeetings": true
}
```

These are computed from the effective policy + per-employee grants.

## End of admin guide