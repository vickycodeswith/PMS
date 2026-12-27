import { t } from '../i18n'
import { useMemo, useState, type FormEvent } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  ArrowDown, ArrowUp, Building2, CalendarDays, ChevronLeft, CircleCheck, Clock, Download, FileText, FolderKanban, History,
  ListChecks, MapPin, NotebookPen, Paperclip, Pencil, Plus, Printer, Trash2, Users, X,
} from 'lucide-react'
import {
  api, dateTime, shortDate, type ActionPriority, type ActionStatus, type MeetingAttendance, type MeetingDecision, type MeetingDetail as MeetingDetailData,
  type MeetingDiscussion, type MeetingActionItem, type MeetingStatus, type Person,
} from '../api'
import { Avatar, Confirm, Empty, ErrorBox, Loading, Modal, useMe, usePeople, useProjects, useToast } from '../ui'
import {
  ACTION_PRIORITIES, ACTION_STATUSES, ATTENDANCES, MEETING_STATUSES, MeetingEditor, actionStatusLabel, attendanceLabel, formatBytes, formatDuration,
  formatLocalDate, formatMeetingWhen, fromLocalInput, meetingStatusLabel, meetingTypeLabel, priorityBadgeClass, priorityLabel, statusBadgeClass, toLocalInput,
} from './Meetings'
import './Meetings.css'

function formatLocalDateTime(iso: string): string {
  return dateTime(iso)
}

function isHttpUrl(value: string): boolean {
  return /^https?:\/\//i.test(value.trim())
}

const EVENT_LABELS: Record<string, () => string> = {
  'meeting.created': () => t('Created the meeting'),
  'meeting.updated': () => t('Updated meeting details'),
  'participants.updated': () => t('Updated participants'),
  'participant.attendance': () => t('Updated attendance'),
  'discussion.created': () => t('Added a discussion note'),
  'discussion.updated': () => t('Edited a discussion note'),
  'discussion.deleted': () => t('Removed a discussion note'),
  'discussion.reordered': () => t('Reordered the notebook'),
  'decision.created': () => t('Recorded a decision'),
  'decision.updated': () => t('Edited a decision'),
  'decision.deleted': () => t('Removed a decision'),
  'action.created': () => t('Added an action item'),
  'action.updated': () => t('Updated an action item'),
  'action.deleted': () => t('Removed an action item'),
  'action.task_created': () => t('Created a task from an action item'),
  'attachment.added': () => t('Attached a file'),
  'attachment.deleted': () => t('Removed an attachment'),
}

function eventLabel(action: string): string {
  return EVENT_LABELS[action]?.() ?? action.replace(/[._]/g, ' ')
}

// ---- discussion dialog ----

function DiscussionDialog({
  meetingId,
  discussion,
  onClose,
  onDone,
}: {
  meetingId: string
  discussion?: MeetingDiscussion
  onClose: () => void
  onDone: () => void
}) {
  const toast = useToast()
  const people = usePeople()
  const [title, setTitle] = useState(discussion?.title ?? '')
  const [details, setDetails] = useState(discussion?.details ?? '')
  const [responsibleId, setResponsibleId] = useState(discussion?.responsibleId ?? '')
  const [when, setWhen] = useState(toLocalInput(discussion?.discussionAt ?? new Date().toISOString()))
  const [files, setFiles] = useState<File[]>([])
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const submit = async (e?: FormEvent) => {
    e?.preventDefault()
    if (!title.trim()) return setErr(t('A title is required.'))
    if (!when) return setErr(t('A date and time are required.'))
    const discussionAt = fromLocalInput(when)
    if (!discussionAt) return setErr(t('Enter a valid date and time.'))
    setBusy(true)
    setErr('')
    try {
      let discussionId = discussion?.id
      const payload = {
        title: title.trim(),
        details: details.trim(),
        responsibleId: responsibleId || null,
        discussionAt,
      }
      if (discussion) {
        await api.patch(`/meetings/${meetingId}/discussions/${discussion.id}`, payload)
      } else {
        const created = await api.post<{ id: string }>(`/meetings/${meetingId}/discussions`, payload)
        discussionId = created.id
      }
      if (files.length > 0 && discussionId) {
        const form = new FormData()
        form.append('discussionId', discussionId)
        for (const f of files) form.append('file', f)
        await api.upload(`/meetings/${meetingId}/attachments`, form)
      }
      toast(discussion ? t('Discussion note saved') : t('Discussion note added'))
      onDone()
      onClose()
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Modal
      title={discussion ? t('Edit discussion note') : t('Add discussion note')}
      onClose={onClose}
      width={640}
      footer={
        <>
          {err && <span className="error-text adm-foot-msg" role="alert">{err}</span>}
          <button type="button" className="btn" onClick={onClose}>{t('Cancel')}</button>
          <button type="submit" form="mo-disc-form" className="btn btn-primary" disabled={busy || !title.trim()}>
            {busy ? t('Saving…') : discussion ? t('Save note') : t('Add note')}
          </button>
        </>
      }
    >
      <form id="mo-disc-form" onSubmit={submit}>
        <div className="field">
          <label htmlFor="mo-disc-title">{t('Title')}</label>
          <input id="mo-disc-title" className="input" autoFocus value={title} onChange={(e) => setTitle(e.target.value)} maxLength={200} required placeholder={t('e.g. Release timeline')} />
        </div>
        <div className="field">
          <label htmlFor="mo-disc-details">{t('Discussion details')}</label>
          <textarea id="mo-disc-details" className="input" rows={7} value={details} onChange={(e) => setDetails(e.target.value)} maxLength={20000} placeholder={t('What was discussed, options considered, open questions…')} />
        </div>
        <div className="mo-form-row">
          <div className="field">
            <label htmlFor="mo-disc-resp">{t('Responsible person (optional)')}</label>
            <select id="mo-disc-resp" className="select" value={responsibleId} onChange={(e) => setResponsibleId(e.target.value)}>
              <option value="">{t('None')}</option>
              {(people.data ?? []).map((p) => (
                <option key={p.id} value={p.id}>{p.name}</option>
              ))}
            </select>
          </div>
          <div className="field">
            <label htmlFor="mo-disc-when">{t('Discussed at')}</label>
            <input id="mo-disc-when" type="datetime-local" className="input" value={when} onChange={(e) => setWhen(e.target.value)} required />
          </div>
        </div>
        <div className="field">
          <label htmlFor="mo-disc-files">{t('Attachments (optional)')}</label>
          <input
            id="mo-disc-files"
            type="file"
            multiple
            className="mo-file-input"
            onChange={(e) => setFiles(Array.from(e.target.files ?? []))}
          />
          {files.length > 0 && (
            <span className="field-hint">{t('{count} file(s) selected: {names}', { count: files.length, names: files.map((f) => f.name).join(', ') })}</span>
          )}
          <span className="field-hint">{t('Attached after the note is saved. Files use the workspace upload rules.')}</span>
        </div>
      </form>
    </Modal>
  )
}

// ---- decision dialog ----

function DecisionDialog({
  meetingId,
  decision,
  discussions,
  onClose,
  onDone,
}: {
  meetingId: string
  decision?: MeetingDecision
  discussions: MeetingDiscussion[]
  onClose: () => void
  onDone: () => void
}) {
  const toast = useToast()
  const [title, setTitle] = useState(decision?.title ?? '')
  const [details, setDetails] = useState(decision?.details ?? '')
  const [relatedDiscussionId, setRelatedDiscussionId] = useState(decision?.relatedDiscussionId ?? '')
  const [when, setWhen] = useState(toLocalInput(decision?.decidedAt ?? new Date().toISOString()))
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const submit = async (e?: FormEvent) => {
    e?.preventDefault()
    if (!title.trim()) return setErr(t('A title is required.'))
    const decidedAt = fromLocalInput(when)
    if (!decidedAt) return setErr(t('Enter a valid date and time.'))
    setBusy(true)
    setErr('')
    try {
      const payload = {
        title: title.trim(),
        details: details.trim(),
        relatedDiscussionId: relatedDiscussionId || null,
        decidedAt,
      }
      if (decision) await api.patch(`/meetings/${meetingId}/decisions/${decision.id}`, payload)
      else await api.post(`/meetings/${meetingId}/decisions`, payload)
      toast(decision ? t('Decision saved') : t('Decision recorded'))
      onDone()
      onClose()
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Modal
      title={decision ? t('Edit decision') : t('Record decision')}
      onClose={onClose}
      width={600}
      footer={
        <>
          {err && <span className="error-text adm-foot-msg" role="alert">{err}</span>}
          <button type="button" className="btn" onClick={onClose}>{t('Cancel')}</button>
          <button type="submit" form="mo-dec-form" className="btn btn-primary" disabled={busy || !title.trim()}>
            {busy ? t('Saving…') : decision ? t('Save decision') : t('Record decision')}
          </button>
        </>
      }
    >
      <form id="mo-dec-form" onSubmit={submit}>
        <div className="field">
          <label htmlFor="mo-dec-title">{t('Decision')}</label>
          <input id="mo-dec-title" className="input" autoFocus value={title} onChange={(e) => setTitle(e.target.value)} maxLength={200} required placeholder={t('What was decided')} />
        </div>
        <div className="field">
          <label htmlFor="mo-dec-details">{t('Details / rationale')}</label>
          <textarea id="mo-dec-details" className="input" rows={4} value={details} onChange={(e) => setDetails(e.target.value)} maxLength={20000} />
        </div>
        <div className="mo-form-row">
          <div className="field">
            <label htmlFor="mo-dec-disc">{t('Related discussion (optional)')}</label>
            <select id="mo-dec-disc" className="select" value={relatedDiscussionId} onChange={(e) => setRelatedDiscussionId(e.target.value)}>
              <option value="">{t('None')}</option>
              {discussions.map((d) => (
                <option key={d.id} value={d.id}>{d.title}</option>
              ))}
            </select>
          </div>
          <div className="field">
            <label htmlFor="mo-dec-when">{t('Decided at')}</label>
            <input id="mo-dec-when" type="datetime-local" className="input" value={when} onChange={(e) => setWhen(e.target.value)} required />
          </div>
        </div>
      </form>
    </Modal>
  )
}

// ---- action item dialog ----

function ActionDialog({
  meetingId,
  action,
  discussions,
  defaultProjectKey,
  onClose,
  onDone,
}: {
  meetingId: string
  action?: MeetingActionItem
  discussions: MeetingDiscussion[]
  defaultProjectKey?: string
  onClose: () => void
  onDone: () => void
}) {
  const toast = useToast()
  const people = usePeople()
  const projects = useProjects()
  const [title, setTitle] = useState(action?.title ?? '')
  const [description, setDescription] = useState(action?.description ?? '')
  const [assigneeId, setAssigneeId] = useState(action?.assigneeId ?? '')
  const [dueDate, setDueDate] = useState(action?.dueDate ?? '')
  const [priority, setPriority] = useState<ActionPriority>(action?.priority ?? 'medium')
  const [status, setStatus] = useState<ActionStatus>(action?.status ?? 'open')
  const [relatedDiscussionId, setRelatedDiscussionId] = useState(action?.relatedDiscussionId ?? '')
  const [issueKey, setIssueKey] = useState(action?.issue?.key ?? '')
  const [createTask, setCreateTask] = useState(false)
  const [projectKey, setProjectKey] = useState(defaultProjectKey ?? '')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const submit = async (e?: FormEvent) => {
    e?.preventDefault()
    if (!title.trim()) return setErr(t('A title is required.'))
    if (!assigneeId) return setErr(t('Choose an assignee.'))
    if (createTask && !projectKey) return setErr(t('Choose a project for the new task.'))
    setBusy(true)
    setErr('')
    try {
      const payload: Record<string, unknown> = {
        title: title.trim(),
        description: description.trim(),
        assigneeId,
        dueDate: dueDate || null,
        priority,
        status,
        relatedDiscussionId: relatedDiscussionId || null,
      }
      if (!action) {
        if (createTask) {
          payload.createIssue = true
          payload.projectKey = projectKey
        } else if (issueKey.trim()) {
          payload.issueKey = issueKey.trim()
        }
        await api.post(`/meetings/${meetingId}/actions`, payload)
        toast(t('Action item added'))
      } else {
        const originalKey = action.issue?.key ?? ''
        if (createTask) {
          // creating a task for an existing action happens through the dedicated endpoint
          payload.issueId = null
        } else if (issueKey.trim() && issueKey.trim() !== originalKey) {
          payload.issueKey = issueKey.trim()
        } else if (!issueKey.trim() && action.issue) {
          payload.issueId = null
        }
        await api.patch(`/meetings/${meetingId}/actions/${action.id}`, payload)
        if (createTask && projectKey) {
          await api.post(`/meetings/${meetingId}/actions/${action.id}/issue`, { projectKey })
        }
        toast(t('Action item saved'))
      }
      onDone()
      onClose()
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Modal
      title={action ? t('Edit action item') : t('Add action item')}
      onClose={onClose}
      width={640}
      footer={
        <>
          {err && <span className="error-text adm-foot-msg" role="alert">{err}</span>}
          <button type="button" className="btn" onClick={onClose}>{t('Cancel')}</button>
          <button type="submit" form="mo-act-form" className="btn btn-primary" disabled={busy || !title.trim() || !assigneeId}>
            {busy ? t('Saving…') : action ? t('Save action item') : t('Add action item')}
          </button>
        </>
      }
    >
      <form id="mo-act-form" onSubmit={submit}>
        <div className="field">
          <label htmlFor="mo-act-title">{t('Title')}</label>
          <input id="mo-act-title" className="input" autoFocus value={title} onChange={(e) => setTitle(e.target.value)} maxLength={200} required />
        </div>
        <div className="field">
          <label htmlFor="mo-act-desc">{t('Description')}</label>
          <textarea id="mo-act-desc" className="input" rows={3} value={description} onChange={(e) => setDescription(e.target.value)} maxLength={20000} />
        </div>
        <div className="mo-form-row">
          <div className="field">
            <label htmlFor="mo-act-assignee">{t('Assigned to')}</label>
            <select id="mo-act-assignee" className="select" value={assigneeId} onChange={(e) => setAssigneeId(e.target.value)} required>
              <option value="">{t('Choose a person…')}</option>
              {(people.data ?? []).map((p) => (
                <option key={p.id} value={p.id}>{p.name}</option>
              ))}
              {assigneeId && !(people.data ?? []).some((p) => p.id === assigneeId) && action?.assigneeName && (
                <option value={assigneeId}>{action.assigneeName}</option>
              )}
            </select>
          </div>
          <div className="field">
            <label htmlFor="mo-act-due">{t('Due date')}</label>
            <input id="mo-act-due" type="date" className="input" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
          </div>
        </div>
        <div className="mo-form-row">
          <div className="field">
            <label htmlFor="mo-act-priority">{t('Priority')}</label>
            <select id="mo-act-priority" className="select" value={priority} onChange={(e) => setPriority(e.target.value as ActionPriority)}>
              {ACTION_PRIORITIES.map((p) => (
                <option key={p} value={p}>{priorityLabel(p)}</option>
              ))}
            </select>
          </div>
          <div className="field">
            <label htmlFor="mo-act-status">{t('Status')}</label>
            <select id="mo-act-status" className="select" value={status} onChange={(e) => setStatus(e.target.value as ActionStatus)}>
              {ACTION_STATUSES.map((s) => (
                <option key={s} value={s}>{actionStatusLabel(s)}</option>
              ))}
            </select>
          </div>
        </div>
        <div className="field">
          <label htmlFor="mo-act-disc">{t('Related discussion (optional)')}</label>
          <select id="mo-act-disc" className="select" value={relatedDiscussionId} onChange={(e) => setRelatedDiscussionId(e.target.value)}>
            <option value="">{t('None')}</option>
            {discussions.map((d) => (
              <option key={d.id} value={d.id}>{d.title}</option>
            ))}
          </select>
        </div>
        {!createTask && (
          <div className="field">
            <label htmlFor="mo-act-issue">{t('Linked task (optional)')}</label>
            <input id="mo-act-issue" className="input" value={issueKey} onChange={(e) => setIssueKey(e.target.value)} placeholder={t('Issue key, e.g. WEB-12')} disabled={createTask} />
            <span className="field-hint">
              {action?.issue
                ? t('Clear this field to unlink the task {key}. The task itself is kept.', { key: action.issue.key })
                : t('Link an existing task by its key. Leave empty if there is no task yet.')}
            </span>
          </div>
        )}
        <div className="field">
          <label className="row small">
            <input
              type="checkbox"
              checked={createTask}
              onChange={(e) => {
                setCreateTask(e.target.checked)
                if (e.target.checked && !projectKey && defaultProjectKey) setProjectKey(defaultProjectKey)
              }}
            />
            {t('Also create a new project task for this action item')}
          </label>
          {createTask && (
            <select className="select" value={projectKey} onChange={(e) => setProjectKey(e.target.value)} aria-label={t('Project for the new task')}>
              <option value="">{t('Choose a project…')}</option>
              {(projects.data ?? []).map((p) => (
                <option key={p.id} value={p.key}>{p.key} · {p.name}</option>
              ))}
            </select>
          )}
          <span className="field-hint">{t('An action item is linked to at most one task, so a duplicate task is never created.')}</span>
        </div>
      </form>
    </Modal>
  )
}

// ---- create task for existing action ----

function CreateTaskDialog({
  meetingId,
  action,
  defaultProjectKey,
  onClose,
  onDone,
}: {
  meetingId: string
  action: MeetingActionItem
  defaultProjectKey?: string
  onClose: () => void
  onDone: () => void
}) {
  const toast = useToast()
  const projects = useProjects()
  const [projectKey, setProjectKey] = useState(defaultProjectKey ?? '')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const submit = async () => {
    if (!projectKey) return setErr(t('Choose a project for the new task.'))
    setBusy(true)
    setErr('')
    try {
      const r = await api.post<{ issue?: { key: string } }>(`/meetings/${meetingId}/actions/${action.id}/issue`, { projectKey })
      toast(r.issue?.key ? t('Task {key} created and linked', { key: r.issue.key }) : t('Task created and linked'))
      onDone()
      onClose()
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Modal
      title={t('Create task from action item')}
      onClose={onClose}
      width={460}
      footer={
        <>
          {err && <span className="error-text adm-foot-msg" role="alert">{err}</span>}
          <button type="button" className="btn" onClick={onClose}>{t('Cancel')}</button>
          <button type="button" className="btn btn-primary" disabled={busy || !projectKey} onClick={submit}>{busy ? t('Creating…') : t('Create task')}</button>
        </>
      }
    >
      <p className="small muted" style={{ marginTop: 0 }}>{t('A new task will be created for “{title}” and linked to this action item.', { title: action.title })}</p>
      <div className="field">
        <label htmlFor="mo-task-project">{t('Project')}</label>
        <select id="mo-task-project" className="select" value={projectKey} onChange={(e) => setProjectKey(e.target.value)}>
          <option value="">{t('Choose a project…')}</option>
          {(projects.data ?? []).map((p) => (
            <option key={p.id} value={p.key}>{p.key} · {p.name}</option>
          ))}
        </select>
      </div>
    </Modal>
  )
}

// ---- manage participants ----

function ParticipantsDialog({
  meeting,
  onClose,
  onDone,
}: {
  meeting: MeetingDetailData
  onClose: () => void
  onDone: () => void
}) {
  const toast = useToast()
  const people = usePeople()
  const [ids, setIds] = useState<string[]>(() => meeting.participants.map((p) => p.userId))
  const [search, setSearch] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const organizerId = meeting.organizerId
  const activeIds = new Set((people.data ?? []).map((p) => p.id))
  const extraExisting: Person[] = meeting.participants
    .filter((p) => !activeIds.has(p.userId))
    .map((p) => ({ id: p.userId, name: p.name, email: p.email, role: p.role }))
  const options: Person[] = [...(people.data ?? []), ...extraExisting]
  const needle = search.trim().toLowerCase()
  const filtered = options.filter((p) => !needle || `${p.name} ${p.email ?? ''}`.toLowerCase().includes(needle))
  const toggle = (id: string) => setIds((cur) => (cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id]))
  const submit = async () => {
    setBusy(true)
    setErr('')
    try {
      // only send active workspace members; deactivated people cannot be newly invited
      const activeSelected = ids.filter((id) => activeIds.has(id) || id === organizerId)
      await api.put(`/meetings/${meeting.id}/participants`, { userIds: activeSelected })
      toast(t('Participants updated'))
      onDone()
      onClose()
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Modal
      title={t('Manage participants')}
      onClose={onClose}
      width={520}
      footer={
        <>
          {err && <span className="error-text adm-foot-msg" role="alert">{err}</span>}
          <button type="button" className="btn" onClick={onClose}>{t('Cancel')}</button>
          <button type="button" className="btn btn-primary" disabled={busy} onClick={submit}>{busy ? t('Saving…') : t('Save participants')}</button>
        </>
      }
    >
      <div className="field">
        <label htmlFor="mo-part-search">{t('Find people')}</label>
        <input id="mo-part-search" className="input" value={search} onChange={(e) => setSearch(e.target.value)} placeholder={t('Search by name or e-mail')} />
      </div>
      {people.isLoading && <Loading />}
      <div className="mo-pick-list" role="group" aria-label={t('Participants')}>
        {filtered.map((p) => {
          const isOrganizer = p.id === organizerId
          const isInactive = !activeIds.has(p.id)
          const on = ids.includes(p.id) || isOrganizer
          return (
            <label key={p.id} className={`mo-pick-row ${on ? 'on' : ''} ${isInactive ? 'mo-pick-muted' : ''}`}>
              <input type="checkbox" checked={on} disabled={isOrganizer || isInactive} onChange={() => toggle(p.id)} />
              <Avatar name={p.name} id={p.id} size={24} />
              <span className="mo-pick-name">{p.name}</span>
              {p.email && <span className="faint small mo-pick-email">{p.email}</span>}
              {isOrganizer && <span className="badge">{t('Organizer')}</span>}
              {!isOrganizer && p.role === 'guest' && <span className="badge">{t('Guest')}</span>}
              {isInactive && <span className="badge">{t('Inactive')}</span>}
            </label>
          )
        })}
        {options.length === 0 && !people.isLoading && <div className="faint small mo-pick-empty">{t('No people available')}</div>}
      </div>
      <span className="field-hint">{t('Only registered active people in this workspace can be invited. The same person is never added twice.')}</span>
    </Modal>
  )
}

// ---- main page ----

type ConfirmTarget =
  | { kind: 'meeting' }
  | { kind: 'discussion'; item: MeetingDiscussion }
  | { kind: 'decision'; item: MeetingDecision }
  | { kind: 'action'; item: MeetingActionItem }
  | { kind: 'attachment'; id: string; name: string }

export default function MeetingDetail() {
  const { id = '' } = useParams()
  const nav = useNavigate()
  const qc = useQueryClient()
  const toast = useToast()
  const me = useMe().data
  const query = useQuery({
    queryKey: ['meeting', id],
    queryFn: () => api.get<MeetingDetailData>(`/meetings/${id}`),
    enabled: !!id,
  })
  const meeting = query.data
  const [editing, setEditing] = useState(false)
  const [participantsOpen, setParticipantsOpen] = useState(false)
  const [discForm, setDiscForm] = useState<{ open: boolean; item?: MeetingDiscussion }>({ open: false })
  const [decForm, setDecForm] = useState<{ open: boolean; item?: MeetingDecision }>({ open: false })
  const [actForm, setActForm] = useState<{ open: boolean; item?: MeetingActionItem }>({ open: false })
  const [taskFor, setTaskFor] = useState<MeetingActionItem | null>(null)
  const [confirming, setConfirming] = useState<ConfirmTarget | null>(null)
  const [uploading, setUploading] = useState(false)
  const [statusBusy, setStatusBusy] = useState(false)

  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['meeting', id] })
    qc.invalidateQueries({ queryKey: ['meetings'] })
  }

  const discussions = meeting?.discussions ?? []
  const discussionTitle = useMemo(() => {
    const m = new Map<string, string>()
    for (const d of discussions) m.set(d.id, d.title)
    return m
  }, [discussions])
  const participantsById = useMemo(() => {
    const m = new Map<string, string>()
    for (const p of meeting?.participants ?? []) m.set(p.userId, p.name)
    return m
  }, [meeting?.participants])

  if (query.isLoading) {
    return <div className="page mo-page"><Loading /></div>
  }
  if (query.error || !meeting) {
    return (
      <div className="page mo-page">
        <div className="page-head">
          <Link to="/meetings" className="btn btn-sm btn-ghost"><ChevronLeft size={15} /> {t('All meetings')}</Link>
        </div>
        {query.error ? <ErrorBox error={query.error} /> : <Empty title={t('Meeting not found')} />}
      </div>
    )
  }

  const perms = meeting.permissions
  const canMinutes = perms.canManageMinutes
  const currentUserId = me?.user?.id

  const changeStatus = async (status: MeetingStatus) => {
    setStatusBusy(true)
    try {
      await api.patch(`/meetings/${meeting.id}`, { status })
      refresh()
      toast(t('Status updated'))
    } catch (e) {
      toast((e as Error).message)
    } finally {
      setStatusBusy(false)
    }
  }

  const setAttendance = async (userId: string, attendance: MeetingAttendance) => {
    try {
      await api.patch(`/meetings/${meeting.id}/participants/${userId}`, { attendance })
      refresh()
      toast(t('Attendance updated'))
    } catch (e) {
      toast((e as Error).message)
    }
  }

  const moveDiscussion = async (index: number, dir: -1 | 1) => {
    const next = [...discussions]
    const j = index + dir
    if (j < 0 || j >= next.length) return
    ;[next[index], next[j]] = [next[j], next[index]]
    try {
      await api.put(`/meetings/${meeting.id}/discussions/order`, { ids: next.map((d) => d.id) })
      refresh()
    } catch (e) {
      toast((e as Error).message)
    }
  }

  const uploadAttachments = async (files: FileList | null) => {
    if (!files || files.length === 0) return
    setUploading(true)
    try {
      const form = new FormData()
      for (const f of Array.from(files)) form.append('file', f)
      await api.upload(`/meetings/${meeting.id}/attachments`, form)
      refresh()
      toast(t('Files attached'))
    } catch (e) {
      toast((e as Error).message)
    } finally {
      setUploading(false)
    }
  }

  const removeAttachment = async (attId: string) => {
    try {
      await api.del(`/meeting-attachments/${attId}`)
      refresh()
      toast(t('Attachment removed'))
    } catch (e) {
      toast((e as Error).message)
    }
  }

  const confirmAction = async () => {
    if (!confirming) return
    try {
      if (confirming.kind === 'meeting') {
        await api.del(`/meetings/${meeting.id}`)
        qc.invalidateQueries({ queryKey: ['meetings'] })
        toast(t('Meeting deleted'))
        nav('/meetings')
      } else if (confirming.kind === 'discussion') {
        await api.del(`/meetings/${meeting.id}/discussions/${confirming.item.id}`)
        refresh()
        toast(t('Discussion note removed'))
      } else if (confirming.kind === 'decision') {
        await api.del(`/meetings/${meeting.id}/decisions/${confirming.item.id}`)
        refresh()
        toast(t('Decision removed'))
      } else if (confirming.kind === 'action') {
        await api.del(`/meetings/${meeting.id}/actions/${confirming.item.id}`)
        refresh()
        toast(t('Action item removed'))
      } else {
        await removeAttachment(confirming.id)
      }
    } catch (e) {
      toast((e as Error).message)
      throw e
    }
  }

  const confirmTitle = (() => {
    switch (confirming?.kind) {
      case 'meeting':
        return t('Delete this meeting?')
      case 'discussion':
        return t('Delete discussion note “{title}”?', { title: confirming.item.title })
      case 'decision':
        return t('Delete decision “{title}”?', { title: confirming.item.title })
      case 'action':
        return t('Delete action item “{title}”?', { title: confirming.item.title })
      case 'attachment':
        return t('Remove attachment “{name}”?', { name: confirming.name })
      default:
        return ''
    }
  })()

  const confirmBody = (() => {
    switch (confirming?.kind) {
      case 'meeting':
        return <p>{t('This removes the meeting, its notebook, decisions, action items and attachments. The workspace audit log keeps a record. This cannot be undone.')}</p>
      case 'discussion':
        return <p>{t('The note and its attachment links are removed. Decisions and action items stay in the meeting.')}</p>
      case 'decision':
        return <p>{t('This decision is removed from the meeting minutes.')}</p>
      case 'action':
        return <p>{t('This action item is removed. A project task already created from it is kept.')}</p>
      case 'attachment':
        return <p>{t('The file is removed from this meeting.')}</p>
      default:
        return null
    }
  })()

  return (
    <div className="page mo-page mo-detail-page">
      <div className="page-head mo-detail-head">
        <Link to="/meetings" className="btn btn-sm btn-ghost no-print"><ChevronLeft size={15} /> {t('All meetings')}</Link>
        <span className="spacer" />
        <div className="mo-head-actions no-print">
          <button type="button" className="btn btn-sm" onClick={() => window.print()}><Printer size={14} /> {t('Print / PDF')}</button>
          <a className="btn btn-sm" href={`/api/meetings/${meeting.id}/minutes.md`} download><Download size={14} /> {t('Export Markdown')}</a>
          {perms.canEdit && <button type="button" className="btn btn-sm" onClick={() => setEditing(true)}><Pencil size={14} /> {t('Edit')}</button>}
          {perms.canDelete && (
            <button type="button" className="btn btn-sm btn-danger" onClick={() => setConfirming({ kind: 'meeting' })}>
              <Trash2 size={14} /> {t('Delete')}
            </button>
          )}
        </div>
      </div>

      <header className="mo-detail-title">
        <h1>{meeting.title}</h1>
        <div className="mo-detail-badges">
          <span className={`badge ${meeting.meetingType === 'project' ? 'badge-accent' : ''}`}>
            {meeting.meetingType === 'project' ? <FolderKanban size={12} /> : <Building2 size={12} />} {meetingTypeLabel(meeting.meetingType)}
          </span>
          <span className={statusBadgeClass(meeting.status)}>{meetingStatusLabel(meeting.status)}</span>
          {meeting.project && (
            <Link to={`/projects/${meeting.project.key}`} className="badge badge-accent mo-project-link">
              {meeting.project.key} · {meeting.project.name}
            </Link>
          )}
        </div>
      </header>

      <section className="mo-info-grid" aria-label={t('Meeting details')}>
        <div className="mo-info-card">
          <h2><CalendarDays size={16} /> {t('When')}</h2>
          <p className="mo-info-main">{formatMeetingWhen(meeting)}</p>
          <p className="faint small">{formatLocalDate(meeting.date)} · {meeting.startTime}–{meeting.endTime} ({meeting.timeZone})</p>
          <p className="small"><Clock size={14} aria-hidden /> {t('Duration')}: <strong>{formatDuration(meeting.durationSeconds)}</strong> ({meeting.durationMinutes} min)</p>
          {perms.canEdit ? (
            <div className="mo-status-inline no-print">
              <label htmlFor="mo-quick-status" className="small faint">{t('Status')}</label>
              <select id="mo-quick-status" className="select select-sm" value={meeting.status} disabled={statusBusy} onChange={(e) => changeStatus(e.target.value as MeetingStatus)}>
                {MEETING_STATUSES.map((s) => (
                  <option key={s.id} value={s.id}>{s.label()}</option>
                ))}
              </select>
            </div>
          ) : null}
        </div>
        <div className="mo-info-card">
          <h2><Users size={16} /> {t('People')}</h2>
          <p className="small">
            {t('Organizer')}:{' '}
            {meeting.organizer ? (
              <span className="mo-person-inline"><Avatar name={meeting.organizer.name} id={meeting.organizer.id} size={20} /> {meeting.organizer.name}</span>
            ) : (
              <span className="faint">{t('None')}</span>
            )}
          </p>
          <p className="small">{t('Participants')}: <strong>{meeting.participants.length}</strong></p>
          {meeting.location && (
            <p className="small">
              <MapPin size={14} aria-hidden /> {t('Location')}:{' '}
              {isHttpUrl(meeting.location) ? (
                <a href={meeting.location} target="_blank" rel="noopener noreferrer">{meeting.location}</a>
              ) : (
                <span>{meeting.location}</span>
              )}
            </p>
          )}
          {meeting.description && (
            <details className="mo-desc">
              <summary className="small">{t('Description / agenda')}</summary>
              <p className="mo-pre small">{meeting.description}</p>
            </details>
          )}
        </div>
      </section>

      {/* participants */}
      <section className="mo-section" aria-labelledby="mo-sec-participants">
        <div className="mo-section-head">
          <h2 id="mo-sec-participants"><Users size={17} /> {t('Participants')} <span className="faint small">({meeting.participants.length})</span></h2>
          <span className="spacer" />
          {perms.canManageParticipants && (
            <button type="button" className="btn btn-sm no-print" onClick={() => setParticipantsOpen(true)}>
              <Pencil size={13} /> {t('Manage participants')}
            </button>
          )}
        </div>
        {meeting.participants.length === 0 ? (
          <Empty icon={<Users size={28} />} title={t('No participants yet')} />
        ) : (
          <div className="mo-table-wrap">
            <table className="list mo-table mo-participants-table">
              <thead>
                <tr>
                  <th>{t('Name')}</th>
                  <th className="mo-hide-sm">{t('E-mail')}</th>
                  <th className="mo-hide-sm">{t('Role')}</th>
                  <th>{t('Attendance')}</th>
                </tr>
              </thead>
              <tbody>
                {meeting.participants.map((p) => {
                  const canSet = perms.canManageParticipants || (perms.canUpdateOwnAttendance && p.userId === currentUserId)
                  return (
                    <tr key={p.userId}>
                      <td>
                        <div className="adm-person">
                          <Avatar name={p.name} id={p.userId} size={26} />
                          <div>
                            <div className="adm-person-name">
                              {p.name}
                              {p.userId === meeting.organizerId && <span className="badge">{t('Organizer')}</span>}
                            </div>
                            <div className="faint small mo-show-sm">{p.email}</div>
                          </div>
                        </div>
                      </td>
                      <td className="mo-hide-sm small">{p.email ?? <span className="faint">—</span>}</td>
                      <td className="mo-hide-sm small">{p.role}</td>
                      <td>
                        {canSet ? (
                          <select
                            className="select select-sm mo-att-select no-print"
                            value={p.attendance}
                            aria-label={t('Attendance for {name}', { name: p.name })}
                            onChange={(e) => setAttendance(p.userId, e.target.value as MeetingAttendance)}
                          >
                            {ATTENDANCES.map((a) => (
                              <option key={a} value={a}>{attendanceLabel(a)}</option>
                            ))}
                          </select>
                        ) : (
                          <span className="badge mo-print-only-inline">{attendanceLabel(p.attendance)}</span>
                        )}
                        <span className="badge mo-print-show">{attendanceLabel(p.attendance)}</span>
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {/* notebook */}
      <section className="mo-section" aria-labelledby="mo-sec-notebook">
        <div className="mo-section-head">
          <h2 id="mo-sec-notebook"><NotebookPen size={17} /> {t('Discussion notebook')} <span className="faint small">({discussions.length})</span></h2>
          <span className="spacer" />
          {canMinutes && (
            <button type="button" className="btn btn-sm btn-primary no-print" onClick={() => setDiscForm({ open: true })}>
              <Plus size={14} /> {t('Add discussion note')}
            </button>
          )}
        </div>
        {discussions.length === 0 ? (
          <Empty icon={<NotebookPen size={30} />} title={t('The notebook is empty')}>
            {canMinutes ? t('Capture what was discussed, who is responsible and link decisions and action items.') : t('Discussion notes added by the organizer or participants will appear here.')}
          </Empty>
        ) : (
          <ol className="mo-notebook">
            {discussions.map((d, index) => (
              <li key={d.id} className="mo-note">
                <div className="mo-note-marker" aria-hidden>{index + 1}</div>
                <article className="mo-note-card">
                  <header className="mo-note-head">
                    <div className="mo-note-title-row">
                      <h3>{d.title}</h3>
                      <span className="faint small"><Clock size={12} aria-hidden /> {formatLocalDateTime(d.discussionAt)}</span>
                    </div>
                    <div className="mo-note-meta">
                      {d.responsible && (
                        <span className="mo-person-inline small"><Avatar name={d.responsible.name} id={d.responsible.id} size={18} /> {t('Responsible: {name}', { name: d.responsible.name })}</span>
                      )}
                      {d.createdBy && <span className="faint small">{t('Added by {name}', { name: d.createdBy.name })}</span>}
                    </div>
                    {canMinutes && (
                      <div className="mo-note-actions no-print">
                        <button type="button" className="icon-btn" disabled={index === 0} onClick={() => moveDiscussion(index, -1)} aria-label={t('Move up')} title={t('Move up')}><ArrowUp size={14} /></button>
                        <button type="button" className="icon-btn" disabled={index === discussions.length - 1} onClick={() => moveDiscussion(index, 1)} aria-label={t('Move down')} title={t('Move down')}><ArrowDown size={14} /></button>
                        <button type="button" className="icon-btn" onClick={() => setDiscForm({ open: true, item: d })} aria-label={t('Edit discussion note')} title={t('Edit')}><Pencil size={14} /></button>
                        <button type="button" className="icon-btn" onClick={() => setConfirming({ kind: 'discussion', item: d })} aria-label={t('Delete discussion note')} title={t('Delete')}><Trash2 size={14} /></button>
                      </div>
                    )}
                  </header>
                  {d.details && <p className="mo-pre mo-note-details">{d.details}</p>}
                  {d.attachments.length > 0 && (
                    <div className="mo-note-attachments">
                      {d.attachments.map((a) => (
                        <span key={a.id} className="mo-att-chip">
                          <Paperclip size={12} aria-hidden />
                          <a href={a.url} download={a.name}>{a.name}</a>
                          <span className="faint small">{formatBytes(a.size)}</span>
                          {canMinutes && (
                            <button type="button" className="icon-btn icon-btn-xs no-print" aria-label={t('Remove attachment {name}', { name: a.name })} onClick={() => setConfirming({ kind: 'attachment', id: a.id, name: a.name })}>
                              <X size={12} />
                            </button>
                          )}
                        </span>
                      ))}
                    </div>
                  )}
                  {(d.decisions.length > 0 || d.actionItems.length > 0) && (
                    <footer className="mo-note-links small faint">
                      {d.decisions.length > 0 && <span>{t('{count} decision(s)', { count: d.decisions.length })}</span>}
                      {d.actionItems.length > 0 && <span>{t('{count} action item(s)', { count: d.actionItems.length })}</span>}
                    </footer>
                  )}
                </article>
              </li>
            ))}
          </ol>
        )}
      </section>

      {/* decisions */}
      <section className="mo-section" aria-labelledby="mo-sec-decisions">
        <div className="mo-section-head">
          <h2 id="mo-sec-decisions"><CircleCheck size={17} /> {t('Decisions')} <span className="faint small">({meeting.decisions.length})</span></h2>
          <span className="spacer" />
          {canMinutes && (
            <button type="button" className="btn btn-sm btn-primary no-print" onClick={() => setDecForm({ open: true })}>
              <Plus size={14} /> {t('Record decision')}
            </button>
          )}
        </div>
        {meeting.decisions.length === 0 ? (
          <Empty icon={<CircleCheck size={28} />} title={t('No decisions recorded')} />
        ) : (
          <div className="mo-cards">
            {meeting.decisions.map((d) => (
              <article key={d.id} className="mo-card-static">
                <header className="mo-card-head">
                  <h3><CircleCheck size={15} aria-hidden /> {d.title}</h3>
                  <span className="faint small">{formatLocalDateTime(d.decidedAt)}</span>
                  {canMinutes && (
                    <span className="mo-row-actions no-print">
                      <button type="button" className="icon-btn" aria-label={t('Edit decision')} title={t('Edit')} onClick={() => setDecForm({ open: true, item: d })}><Pencil size={14} /></button>
                      <button type="button" className="icon-btn" aria-label={t('Delete decision')} title={t('Delete')} onClick={() => setConfirming({ kind: 'decision', item: d })}><Trash2 size={14} /></button>
                    </span>
                  )}
                </header>
                {d.details && <p className="mo-pre small">{d.details}</p>}
                <footer className="faint small">
                  {d.relatedDiscussionId && discussionTitle.get(d.relatedDiscussionId) && <span>{t('From discussion: {title}', { title: discussionTitle.get(d.relatedDiscussionId) })}</span>}
                  {d.createdBy && <span> · {t('Recorded by {name}', { name: d.createdBy.name })}</span>}
                </footer>
              </article>
            ))}
          </div>
        )}
      </section>

      {/* action items */}
      <section className="mo-section" aria-labelledby="mo-sec-actions">
        <div className="mo-section-head">
          <h2 id="mo-sec-actions"><ListChecks size={17} /> {t('Action items')} <span className="faint small">({meeting.actionItems.length})</span></h2>
          <span className="spacer" />
          {canMinutes && (
            <button type="button" className="btn btn-sm btn-primary no-print" onClick={() => setActForm({ open: true })}>
              <Plus size={14} /> {t('Add action item')}
            </button>
          )}
        </div>
        {meeting.actionItems.length === 0 ? (
          <Empty icon={<ListChecks size={28} />} title={t('No action items yet')}>
            {canMinutes ? t('Add follow-ups with an owner, due date and priority. Link or create a project task when needed.') : undefined}
          </Empty>
        ) : (
          <div className="mo-cards">
            {meeting.actionItems.map((a) => {
              const overdue = !!a.dueDate && a.dueDate < new Date().toISOString().slice(0, 10) && a.status !== 'completed' && a.status !== 'cancelled'
              return (
                <article key={a.id} className={`mo-card-static mo-action-card ${a.status === 'completed' ? 'mo-action-done' : ''}`}>
                  <header className="mo-card-head">
                    <h3>{a.title}</h3>
                    <span className={priorityBadgeClass(a.priority)}>{priorityLabel(a.priority)}</span>
                    {canMinutes ? (
                      <select
                        className="select select-sm mo-action-status no-print"
                        value={a.status}
                        aria-label={t('Status for {title}', { title: a.title })}
                        onChange={async (e) => {
                          try {
                            await api.patch(`/meetings/${meeting.id}/actions/${a.id}`, { status: e.target.value })
                            refresh()
                            toast(t('Action item updated'))
                          } catch (err) {
                            toast((err as Error).message)
                          }
                        }}
                      >
                        {ACTION_STATUSES.map((s) => (
                          <option key={s} value={s}>{actionStatusLabel(s)}</option>
                        ))}
                      </select>
                    ) : (
                      <span className="badge">{actionStatusLabel(a.status)}</span>
                    )}
                    <span className="badge mo-print-show">{actionStatusLabel(a.status)}</span>
                    {canMinutes && (
                      <span className="mo-row-actions no-print">
                        <button type="button" className="icon-btn" aria-label={t('Edit action item')} title={t('Edit')} onClick={() => setActForm({ open: true, item: a })}><Pencil size={14} /></button>
                        <button type="button" className="icon-btn" aria-label={t('Delete action item')} title={t('Delete')} onClick={() => setConfirming({ kind: 'action', item: a })}><Trash2 size={14} /></button>
                      </span>
                    )}
                  </header>
                  {a.description && <p className="mo-pre small">{a.description}</p>}
                  <div className="mo-action-meta small">
                    <span className="mo-person-inline">
                      <Avatar name={a.assigneeName ?? a.assignee?.name ?? '?'} id={a.assigneeId} size={20} />
                      {a.assigneeName ?? a.assignee?.name ?? t('Unassigned')}
                    </span>
                    {a.assigneeEmail && <span className="faint">{a.assigneeEmail}</span>}
                    <span className={overdue ? 'error-text' : 'faint'}>
                      {t('Due')}: {a.dueDate ? formatLocalDate(a.dueDate) : t('No due date')}
                      {overdue ? ` (${t('overdue')})` : ''}
                    </span>
                    {a.relatedDiscussionId && discussionTitle.get(a.relatedDiscussionId) && (
                      <span className="faint">{t('From: {title}', { title: discussionTitle.get(a.relatedDiscussionId) })}</span>
                    )}
                    {a.issue ? (
                      <Link to={`/issues/${a.issue.key}`} className="mo-task-link">
                        <FileText size={13} aria-hidden /> {a.issue.key} · {a.issue.title}
                      </Link>
                    ) : canMinutes ? (
                      <button type="button" className="btn btn-sm no-print" onClick={() => setTaskFor(a)}>
                        <FileText size={13} /> {t('Create task')}
                      </button>
                    ) : (
                      <span className="faint">{t('No linked task')}</span>
                    )}
                  </div>
                </article>
              )
            })}
          </div>
        )}
      </section>

      {/* attachments */}
      <section className="mo-section" aria-labelledby="mo-sec-files">
        <div className="mo-section-head">
          <h2 id="mo-sec-files"><Paperclip size={17} /> {t('Attachments')} <span className="faint small">({meeting.attachments.length})</span></h2>
          <span className="spacer" />
          {canMinutes && (
            <label className={`btn btn-sm no-print ${uploading ? 'disabled' : ''}`}>
              <Paperclip size={13} /> {uploading ? t('Uploading…') : t('Attach files')}
              <input type="file" multiple className="mo-sr-file" disabled={uploading} onChange={(e) => { uploadAttachments(e.target.files); e.target.value = '' }} />
            </label>
          )}
        </div>
        {meeting.attachments.length === 0 ? (
          <Empty icon={<Paperclip size={28} />} title={t('No attachments')} />
        ) : (
          <div className="mo-table-wrap">
            <table className="list mo-table mo-files-table">
              <thead>
                <tr>
                  <th>{t('File')}</th>
                  <th className="mo-hide-sm">{t('Size')}</th>
                  <th className="mo-hide-sm">{t('Uploaded')}</th>
                  <th><span className="sr-only">{t('Actions')}</span></th>
                </tr>
              </thead>
              <tbody>
                {meeting.attachments.map((a) => (
                  <tr key={a.id}>
                    <td>
                      <a href={a.url} download={a.name} className="mo-file-link"><Paperclip size={13} aria-hidden /> {a.name}</a>
                      {a.discussionId && discussionTitle.get(a.discussionId) && <div className="faint small">{t('On note: {title}', { title: discussionTitle.get(a.discussionId) })}</div>}
                    </td>
                    <td className="mo-hide-sm small">{formatBytes(a.size)}</td>
                    <td className="mo-hide-sm small">
                      {a.uploadedBy?.name ?? '—'} · {shortDate(a.createdAt)}
                    </td>
                    <td className="adm-actions">
                      {canMinutes && (
                        <button type="button" className="icon-btn no-print" aria-label={t('Remove attachment {name}', { name: a.name })} title={t('Remove')} onClick={() => setConfirming({ kind: 'attachment', id: a.id, name: a.name })}>
                          <Trash2 size={14} />
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {/* history */}
      <section className="mo-section mo-history" aria-labelledby="mo-sec-history">
        <div className="mo-section-head">
          <h2 id="mo-sec-history"><History size={17} /> {t('Meeting history')} <span className="faint small">({meeting.events.length})</span></h2>
        </div>
        {meeting.events.length === 0 ? (
          <p className="faint small">{t('No recorded activity yet.')}</p>
        ) : (
          <ul className="mo-history-list">
            {meeting.events.map((ev) => (
              <li key={ev.id}>
                <span className="mo-history-dot" aria-hidden />
                <span className="small">
                  <strong>{eventLabel(ev.action)}</strong>
                  {' · '}
                  {ev.actor?.name ?? t('System')}
                  {' · '}
                  <span className="faint">{formatLocalDateTime(ev.createdAt)}</span>
                  {typeof ev.data?.title === 'string' && <span className="faint"> · {ev.data.title}</span>}
                  {typeof ev.data?.name === 'string' && <span className="faint"> · {ev.data.name}</span>}
                  {ev.action === 'participant.attendance' && typeof ev.data?.userId === 'string' && (
                    <span className="faint">
                      {' · '}
                      {participantsById.get(ev.data.userId) ?? t('Participant')}
                      {typeof ev.data?.attendance === 'string' ? ` → ${attendanceLabel(ev.data.attendance)}` : ''}
                    </span>
                  )}
                </span>
              </li>
            ))}
          </ul>
        )}
        <p className="faint small mo-history-foot">{t('Every change to this meeting is recorded with who made it and when.')}</p>
      </section>

      {/* modals */}
      {editing && (
        <MeetingEditor
          meeting={meeting}
          onClose={() => setEditing(false)}
          onSaved={() => refresh()}
        />
      )}
      {participantsOpen && (
        <ParticipantsDialog meeting={meeting} onClose={() => setParticipantsOpen(false)} onDone={refresh} />
      )}
      {discForm.open && (
        <DiscussionDialog
          meetingId={meeting.id}
          discussion={discForm.item}
          onClose={() => setDiscForm({ open: false })}
          onDone={refresh}
        />
      )}
      {decForm.open && (
        <DecisionDialog
          meetingId={meeting.id}
          decision={decForm.item}
          discussions={discussions}
          onClose={() => setDecForm({ open: false })}
          onDone={refresh}
        />
      )}
      {actForm.open && (
        <ActionDialog
          meetingId={meeting.id}
          action={actForm.item}
          discussions={discussions}
          defaultProjectKey={meeting.project?.key}
          onClose={() => setActForm({ open: false })}
          onDone={refresh}
        />
      )}
      {taskFor && (
        <CreateTaskDialog
          meetingId={meeting.id}
          action={taskFor}
          defaultProjectKey={meeting.project?.key}
          onClose={() => setTaskFor(null)}
          onDone={refresh}
        />
      )}
      {confirming && (
        <Confirm
          title={confirmTitle}
          body={confirmBody}
          confirmLabel={confirming.kind === 'meeting' ? t('Delete meeting') : confirming.kind === 'attachment' ? t('Remove attachment') : t('Delete')}
          danger
          onClose={() => setConfirming(null)}
          onConfirm={confirmAction}
        />
      )}
    </div>
  )
}
