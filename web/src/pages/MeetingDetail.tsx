import { t } from '../i18n'
import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Building2, CalendarDays, ChevronDown, ChevronLeft, Clock, Download, ExternalLink, FolderKanban,
  History, MapPin, NotebookPen, Paperclip, Pencil, Plus, Printer, Trash2, Upload, UserPlus, Users, Video,
} from 'lucide-react'
import {
  api, dateTime, type MeetingAttendance, type MeetingDetail as MeetingDetailData, type MeetingStatus, type Person,
} from '../api'
import { Avatar, Confirm, Empty, ErrorBox, Loading, Modal, PopButton, useMe, usePeople, useToast } from '../ui'
import {
  ATTENDANCES, MEETING_STATUSES, MeetingEditor, attendanceLabel, formatBytes, formatDuration,
  formatLocalDate, formatMeetingWhen, meetingStatusLabel, meetingTypeLabel, statusBadgeClass,
} from './Meetings'
import './Meetings.css'

function formatLocalDateTime(iso: string): string {
  return dateTime(iso)
}

function isHttpUrl(value: string): boolean {
  return /^https?:\/\//i.test(value.trim())
}

function attendanceBadgeClass(att: MeetingAttendance): string {
  switch (att) {
    case 'attended':
    case 'accepted':
      return 'badge mo-att-badge mo-att-positive'
    case 'declined':
    case 'absent':
      return 'badge mo-att-badge mo-att-negative'
    default:
      return 'badge mo-att-badge'
  }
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
  'mom.saved': () => 'Saved Minutes of Meeting (MoM)',
  'mom.members_tagged': () => 'Tagged members after the meeting',
  'mom.contribution_added': () => 'Added a contribution',
  'mom.contribution_updated': () => 'Updated a contribution',
  'mom.contribution_deleted': () => 'Removed a contribution',
  'mom.recording_added': () => 'Added a recording link',
  'mom.recording_updated': () => 'Updated a recording link',
  'mom.recording_deleted': () => 'Removed a recording link',
}

function eventLabel(action: string): string {
  return EVENT_LABELS[action]?.() ?? action.replace(/[._]/g, ' ')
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

// ---- compact involved members dropdown (per discussion point) ----

function InvolvedMembersSelect({
  people,
  selectedIds,
  onToggle,
  onClear,
  pointIndex,
}: {
  people: Person[]
  selectedIds: string[]
  onToggle: (userId: string) => void
  onClear: () => void
  pointIndex: number
}) {
  const [search, setSearch] = useState('')
  const selectedPeople = useMemo(() => {
    const byId = new Map(people.map((p) => [p.id, p]))
    return selectedIds.map((id) => byId.get(id)).filter((p): p is Person => Boolean(p))
  }, [people, selectedIds])
  const needle = search.trim().toLowerCase()
  const filtered = people.filter((p) => !needle || `${p.name} ${p.email ?? ''}`.toLowerCase().includes(needle))

  const triggerLabel = (
    <span className="mom-ms-trigger-content">
      {selectedIds.length === 0 ? (
        <span className="faint">Involved Members</span>
      ) : (
        <span className="mom-ms-chips">
          {selectedPeople.slice(0, 2).map((p) => (
            <span key={p.id} className="mom-ms-chip">{p.name}</span>
          ))}
          {selectedIds.length > Math.min(2, selectedPeople.length) && (
            <span className="mom-ms-chip mom-ms-count">
              +{selectedIds.length - Math.min(2, selectedPeople.length)}
            </span>
          )}
        </span>
      )}
      <ChevronDown size={14} className="mom-ms-caret" aria-hidden />
    </span>
  )

  return (
    <PopButton
      className="btn mom-ms-trigger"
      title={`Involved Members for point ${pointIndex + 1}`}
      label={triggerLabel}
      width={276}
      align="end"
    >
      {(close) => (
        <div className="mom-popover-body">
          <div className="mom-popover-head">
            <span className="small"><strong>Involved Members</strong></span>
            <span className="spacer" />
            {selectedIds.length > 0 && (
              <button type="button" className="btn btn-sm btn-ghost mom-link-btn" onClick={onClear}>Clear</button>
            )}
          </div>
          {people.length > 6 && (
            <input
              type="search"
              className="input input-sm"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search people…"
              aria-label="Search involved members"
            />
          )}
          <div className="mom-popover-list" role="group" aria-label={`Members for point ${pointIndex + 1}`}>
            {filtered.map((p) => {
              const on = selectedIds.includes(p.id)
              return (
                <label key={p.id} className={`mom-popover-row ${on ? 'on' : ''}`}>
                  <input type="checkbox" checked={on} onChange={() => onToggle(p.id)} />
                  <Avatar name={p.name} id={p.id} size={18} decorative />
                  <span className="mom-popover-name">{p.name}</span>
                </label>
              )
            })}
            {filtered.length === 0 && <div className="faint small mom-popover-empty">No matching people</div>}
          </div>
          <div className="mom-popover-foot">
            <span className="faint small">{selectedIds.length} selected</span>
            <button type="button" className="btn btn-sm btn-primary" onClick={close}>Done</button>
          </div>
        </div>
      )}
    </PopButton>
  )
}

// ---- tag members dropdown (top-right of MoM header) ----

function TagMembersPopover({
  meeting,
  people,
  onTagged,
}: {
  meeting: MeetingDetailData
  people: Person[]
  onTagged: () => void
}) {
  const toast = useToast()
  const [selectedIds, setSelectedIds] = useState<string[]>([])
  const [pointId, setPointId] = useState('')
  const [search, setSearch] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')

  const alreadyTaggedIds = useMemo(
    () => new Set(meeting.participants.filter((p) => p.addedAfterMeeting).map((p) => p.userId)),
    [meeting.participants],
  )

  const needle = search.trim().toLowerCase()
  const filtered = people.filter((p) => !needle || `${p.name} ${p.email ?? ''}`.toLowerCase().includes(needle))

  const toggle = (uid: string) => {
    setSelectedIds((prev) => (prev.includes(uid) ? prev.filter((id) => id !== uid) : [...prev, uid]))
  }

  const submit = async (close: () => void) => {
    if (selectedIds.length === 0) return
    setBusy(true)
    setErr('')
    try {
      await api.post(`/meetings/${meeting.id}/mom/members`, {
        userIds: selectedIds,
        discussionId: pointId || null,
      })
      setSelectedIds([])
      setPointId('')
      setSearch('')
      toast('Member(s) tagged and notified')
      onTagged()
      close()
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  const taggedCount = alreadyTaggedIds.size

  return (
    <PopButton
      className="btn btn-sm mom-secondary-btn no-print"
      width={316}
      align="end"
      label={(
        <>
          <UserPlus size={14} aria-hidden />
          <span>Tag Members</span>
          {(selectedIds.length > 0 || taggedCount > 0) && (
            <span className="mom-tag-count">{selectedIds.length > 0 ? selectedIds.length : taggedCount}</span>
          )}
          <ChevronDown size={13} aria-hidden />
        </>
      )}
    >
      {(close) => (
        <div className="mom-popover-body">
          <div className="mom-popover-head">
            <span className="small"><strong>Tag members after meeting</strong></span>
            <span className="spacer" />
            {selectedIds.length > 0 && (
              <button type="button" className="btn btn-sm btn-ghost mom-link-btn" onClick={() => setSelectedIds([])}>Clear</button>
            )}
          </div>
          {people.length > 6 && (
            <input
              type="search"
              className="input input-sm"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search people…"
              aria-label="Search people to tag"
            />
          )}
          <div className="mom-popover-list" role="group" aria-label="Members to tag">
            {filtered.map((p) => {
              const on = selectedIds.includes(p.id)
              const wasTagged = alreadyTaggedIds.has(p.id)
              return (
                <label key={p.id} className={`mom-popover-row ${on ? 'on' : ''}`}>
                  <input type="checkbox" checked={on} onChange={() => toggle(p.id)} />
                  <Avatar name={p.name} id={p.id} size={18} decorative />
                  <span className="mom-popover-name">{p.name}</span>
                  {wasTagged && <span className="badge mo-badge-xs mom-tagged-pill">Tagged</span>}
                </label>
              )
            })}
            {filtered.length === 0 && <div className="faint small mom-popover-empty">No matching people</div>}
          </div>
          <div className="mom-popover-field">
            <label htmlFor="mom-tag-point-pop" className="small faint">Link to discussion point (optional)</label>
            <select
              id="mom-tag-point-pop"
              className="select select-sm"
              value={pointId}
              onChange={(e) => setPointId(e.target.value)}
            >
              <option value="">General MoM</option>
              {meeting.discussions.map((d, idx) => (
                <option key={d.id} value={d.id}>#{idx + 1} · {(d.details || d.title).slice(0, 40)}</option>
              ))}
            </select>
          </div>
          {err && <span className="error-text small" role="alert">{err}</span>}
          <div className="mom-popover-foot">
            <span className="faint small">{selectedIds.length} selected</span>
            <button
              type="button"
              className="btn btn-sm btn-primary"
              disabled={busy || selectedIds.length === 0}
              onClick={() => submit(close)}
            >
              {busy ? 'Saving…' : 'Tag selected members'}
            </button>
          </div>
        </div>
      )}
    </PopButton>
  )
}

// ---- main page ----

type ConfirmTarget =
  | { kind: 'meeting' }
  | { kind: 'attachment'; id: string; name: string }
  | { kind: 'note'; id: string }
  | { kind: 'recording'; id: string }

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
  useEffect(() => {
    const prev = document.title
    document.title = meeting?.title ? `${meeting.title} · MoM | PMS` : 'MoM | PMS'
    return () => {
      document.title = prev
    }
  }, [meeting?.title])

  const [editing, setEditing] = useState(false)
  const [participantsOpen, setParticipantsOpen] = useState(false)
  const [confirming, setConfirming] = useState<ConfirmTarget | null>(null)
  const [uploading, setUploading] = useState(false)
  const [statusBusy, setStatusBusy] = useState(false)
  const [attUserId, setAttUserId] = useState('')
  const [attStatus, setAttStatus] = useState<MeetingAttendance>('invited')
  const [attBusy, setAttBusy] = useState(false)

  const currentUserId = me?.user?.id

  const editableParticipants = useMemo(() => {
    if (!meeting) return []
    if (meeting.permissions.canManageParticipants) return meeting.participants
    if (meeting.permissions.canUpdateOwnAttendance && currentUserId) {
      return meeting.participants.filter((p) => p.userId === currentUserId)
    }
    return []
  }, [meeting, currentUserId])

  useEffect(() => {
    if (editableParticipants.length === 0) {
      setAttUserId('')
      return
    }
    const existing = editableParticipants.find((p) => p.userId === attUserId)
    const target = existing ?? editableParticipants[0]
    if (target.userId !== attUserId) setAttUserId(target.userId)
    setAttStatus(target.attendance)
  }, [editableParticipants, attUserId])

  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['meeting', id] })
    qc.invalidateQueries({ queryKey: ['meetings'] })
  }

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
          <Link to="/meetings" className="btn btn-sm btn-ghost"><ChevronLeft size={15} /> MoM</Link>
        </div>
        {query.error ? <ErrorBox error={query.error} /> : <Empty title={t('Meeting not found')} />}
      </div>
    )
  }

  const perms = meeting.permissions
  const selectedParticipant = editableParticipants.find((p) => p.userId === attUserId)
  const attendanceUnchanged = !selectedParticipant || selectedParticipant.attendance === attStatus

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

  const handleAttParticipantChange = (userId: string) => {
    setAttUserId(userId)
    const found = editableParticipants.find((p) => p.userId === userId)
    if (found) setAttStatus(found.attendance)
  }

  const saveAttendance = async () => {
    if (!attUserId || attendanceUnchanged) return
    setAttBusy(true)
    try {
      await api.patch(`/meetings/${meeting.id}/participants/${attUserId}`, { attendance: attStatus })
      refresh()
      toast(t('Attendance updated'))
    } catch (e) {
      toast((e as Error).message)
    } finally {
      setAttBusy(false)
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

  const removeContribution = async (contribId: string) => {
    try {
      await api.del(`/meetings/${meeting.id}/contributions/${contribId}`)
      refresh()
      toast('Contribution removed')
    } catch (e) {
      toast((e as Error).message)
    }
  }

  const removeRecordingLink = async (linkId: string) => {
    try {
      await api.del(`/meetings/${meeting.id}/recording-links/${linkId}`)
      refresh()
      toast('Recording link removed')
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
      } else if (confirming.kind === 'note') {
        await removeContribution(confirming.id)
      } else if (confirming.kind === 'recording') {
        await removeRecordingLink(confirming.id)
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
      case 'attachment':
        return t('Remove attachment “{name}”?', { name: confirming.name })
      case 'note':
        return 'Delete this contribution?'
      case 'recording':
        return 'Delete this recording link?'
      default:
        return ''
    }
  })()

  const confirmBody = (() => {
    switch (confirming?.kind) {
      case 'meeting':
        return <p>{t('This removes the meeting, its notebook, decisions, action items and attachments. The workspace audit log keeps a record. This cannot be undone.')}</p>
      case 'attachment':
        return <p>{t('The file is removed from this meeting.')}</p>
      case 'note':
        return <p>This contribution will be removed from the Minutes of Meeting (MoM).</p>
      case 'recording':
        return <p>This video recording link will be removed from the meeting.</p>
      default:
        return null
    }
  })()

  return (
    <div className="page mo-page mo-detail-page">
      <div className="page-head mo-detail-head">
        <Link to="/meetings" className="btn btn-sm btn-ghost no-print"><ChevronLeft size={15} /> MoM</Link>
        <span className="spacer" />
        <div className="mo-head-actions no-print">
          <button type="button" className="btn btn-sm" onClick={() => window.print()}><Printer size={14} /> {t('Print / PDF')}</button>
          <a className="btn btn-sm" href={`/api/meetings/${meeting.id}/minutes.md`} download><Download size={14} /> {t('Export Markdown')}</a>
          {perms.canEdit && <button type="button" className="btn btn-sm mom-secondary-btn" onClick={() => setEditing(true)}><Pencil size={14} /> {t('Edit')}</button>}
          {perms.canDelete && (
            <button type="button" className="btn btn-sm btn-danger" onClick={() => setConfirming({ kind: 'meeting' })}>
              <Trash2 size={14} /> {t('Delete')}
            </button>
          )}
        </div>
      </div>

      {/* 1. Compact Meeting Header (individual cards) */}
      <header className="mo-hdr-grid" aria-label="Meeting information">
        <div className="mo-hdr-top">
          <div className="mo-block mo-title-card">
            <h1>{meeting.title}</h1>
            {meeting.description && <p className="mo-header-agenda mo-pre">{meeting.description}</p>}
            {(meeting.organization || meeting.project) && (
              <div className="mo-header-tags">
                <span className={`badge mo-badge-xs ${meeting.meetingType === 'project' ? 'badge-accent' : ''}`}>
                  {meeting.meetingType === 'project' ? <FolderKanban size={11} /> : <Building2 size={11} />} {meetingTypeLabel(meeting.meetingType)}
                </span>
                {meeting.organization && (
                  <span className="badge mo-badge-xs">
                    <Building2 size={11} /> {meeting.organization.name}
                  </span>
                )}
                {meeting.project && (
                  <Link to={`/projects/${meeting.project.key}`} className="badge mo-badge-xs badge-accent mo-project-link">
                    {meeting.project.key} · {meeting.project.name}
                  </Link>
                )}
              </div>
            )}
          </div>

          <div className="mo-block mo-status-card">
            {perms.canEdit ? (
              <select
                id="mo-quick-status"
                className="select select-sm mo-status-select no-print"
                aria-label={t('Status')}
                value={meeting.status}
                disabled={statusBusy}
                onChange={(e) => changeStatus(e.target.value as MeetingStatus)}
              >
                {MEETING_STATUSES.map((s) => (
                  <option key={s.id} value={s.id}>{s.label()}</option>
                ))}
              </select>
            ) : null}
            <span className={`${statusBadgeClass(meeting.status)} ${perms.canEdit ? 'mo-print-show' : ''}`}>
              {meetingStatusLabel(meeting.status)}
            </span>
          </div>
        </div>

        <div className="mo-hdr-meta">
          <div className="mo-block mo-meta-card" title={formatMeetingWhen(meeting)}>
            <CalendarDays size={14} aria-hidden />
            <span>{formatLocalDate(meeting.date)}</span>
          </div>
          <div className="mo-block mo-meta-card">
            <Clock size={14} aria-hidden />
            <span>{meeting.startTime}–{meeting.endTime}</span>
            <span className="faint">({formatDuration(meeting.durationSeconds)})</span>
          </div>
          <div className="mo-block mo-meta-card">
            {meeting.organizer ? (
              <span className="mo-person-inline">
                <Avatar name={meeting.organizer.name} id={meeting.organizer.id} size={18} decorative />
                <span>{meeting.organizer.name}</span>
              </span>
            ) : (
              <span className="faint">{t('None')}</span>
            )}
          </div>
          {meeting.roomNumber && (
            <div className="mo-block mo-meta-card">
              <Building2 size={14} aria-hidden />
              <span>Room {meeting.roomNumber}</span>
            </div>
          )}
          {meeting.location && (
            <div className="mo-block mo-meta-card mo-meta-link-card">
              <MapPin size={14} aria-hidden />
              {isHttpUrl(meeting.location) ? (
                <a href={meeting.location} target="_blank" rel="noopener noreferrer" className="mo-ext-link">
                  <span>{meeting.location}</span>
                  <ExternalLink size={12} aria-hidden />
                </a>
              ) : (
                <span className="mo-meta-text-trunc">{meeting.location}</span>
              )}
            </div>
          )}
        </div>

        {editableParticipants.length > 0 && (
          <div className="mo-block mo-att-card no-print" role="group" aria-label="Attendance">
            <span className="mo-inline-label">Attendance</span>
            <select
              className="select select-sm mo-att-person-select"
              aria-label="Select participant"
              value={attUserId}
              disabled={editableParticipants.length === 1}
              onChange={(e) => handleAttParticipantChange(e.target.value)}
            >
              {editableParticipants.map((p) => (
                <option key={p.userId} value={p.userId}>{p.name}</option>
              ))}
            </select>
            <select
              className="select select-sm mo-att-status-select"
              aria-label="Select attendance status"
              value={attStatus}
              disabled={attBusy || !attUserId}
              onChange={(e) => setAttStatus(e.target.value as MeetingAttendance)}
            >
              {ATTENDANCES.map((a) => (
                <option key={a} value={a}>{attendanceLabel(a)}</option>
              ))}
            </select>
            <button
              type="button"
              className="btn btn-sm mom-secondary-btn"
              disabled={attBusy || attendanceUnchanged}
              onClick={saveAttendance}
            >
              {attBusy ? 'Saving…' : 'Update'}
            </button>
          </div>
        )}
      </header>

      {/* 2. Single Clean Minutes of Meeting (MoM) Card */}
      <MomSection
        meeting={meeting}
        onRefresh={refresh}
        onUpload={uploadAttachments}
        uploading={uploading}
        onRemoveAttachment={(attId, name) => setConfirming({ kind: 'attachment', id: attId, name })}
        onRemoveNote={(noteId) => setConfirming({ kind: 'note', id: noteId })}
        onRemoveRecording={(linkId) => setConfirming({ kind: 'recording', id: linkId })}
      />

      {/* 3. Participants */}
      <section className="mo-section" aria-labelledby="mo-sec-participants">
        <div className="mo-section-head">
          <h2 id="mo-sec-participants"><Users size={15} /> {t('Participants')} <span className="faint small">({meeting.participants.length})</span></h2>
          <span className="spacer" />
          {perms.canManageParticipants && (
            <button type="button" className="btn btn-sm mom-secondary-btn no-print" onClick={() => setParticipantsOpen(true)}>
              <Pencil size={12} /> {t('Manage participants')}
            </button>
          )}
        </div>
        {meeting.participants.length === 0 ? (
          <div className="mo-empty-inline faint small">{t('No participants yet')}</div>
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
                {meeting.participants.map((p) => (
                  <tr key={p.userId}>
                    <td>
                      <div className="adm-person">
                        <Avatar name={p.name} id={p.userId} size={22} decorative />
                        <div className="mo-part-cell">
                          <div className="adm-person-name">
                            <span>{p.name}</span>
                            {p.userId === meeting.organizerId && <span className="badge mo-badge-xs">{t('Organizer')}</span>}
                            {p.addedAfterMeeting && <span className="badge mo-badge-xs mom-tagged-pill">Tagged after meeting</span>}
                          </div>
                          <div className="faint small mo-show-sm">{p.email}</div>
                        </div>
                      </div>
                    </td>
                    <td className="mo-hide-sm small faint">{p.email ?? '—'}</td>
                    <td className="mo-hide-sm small faint">{p.role}</td>
                    <td>
                      <span className={attendanceBadgeClass(p.attendance)}>{attendanceLabel(p.attendance)}</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {/* 4. Meeting History (collapsible at bottom) */}
      <details className="mo-section mo-history mo-history-details" aria-labelledby="mo-sec-history">
        <summary className="mo-history-summary" id="mo-sec-history">
          <History size={15} aria-hidden />
          <span>Meeting History <span className="faint small">({meeting.events.length})</span></span>
          <span className="spacer" />
          <ChevronDown size={15} className="mo-history-caret" aria-hidden />
        </summary>
        <div className="mo-history-body">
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
        </div>
      </details>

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
      {confirming && (
        <Confirm
          title={confirmTitle}
          body={confirmBody}
          confirmLabel={
            confirming.kind === 'meeting'
              ? t('Delete meeting')
              : confirming.kind === 'note'
                ? 'Delete contribution'
                : confirming.kind === 'recording'
                  ? 'Delete link'
                  : t('Remove attachment')
          }
          danger
          onClose={() => setConfirming(null)}
          onConfirm={confirmAction}
        />
      )}
    </div>
  )
}

function MomSection({
  meeting,
  onRefresh,
  onUpload,
  uploading,
  onRemoveAttachment,
  onRemoveNote,
  onRemoveRecording,
}: {
  meeting: MeetingDetailData
  onRefresh: () => void
  onUpload: (files: FileList | null) => void
  uploading: boolean
  onRemoveAttachment: (id: string, name: string) => void
  onRemoveNote: (id: string) => void
  onRemoveRecording: (id: string) => void
}) {
  const toast = useToast()
  const people = usePeople()
  const canSaveMom = !!meeting.permissions.canSaveMom
  const canTagMembers = !!meeting.permissions.canTagMembers
  const canContribute = !!meeting.permissions.canContribute
  const canAttach = canContribute

  interface DraftRow {
    key: string
    id?: string
    text: string
    memberIds: string[]
  }

  const buildDrafts = (m: MeetingDetailData): DraftRow[] => {
    if (m.discussions.length === 0) {
      return [{ key: 'row-0', text: '', memberIds: [] }]
    }
    return m.discussions.map((d, idx) => ({
      key: d.id || `row-${idx}`,
      id: d.id,
      text: d.details || d.title,
      memberIds: d.memberIds ?? (d.responsibleId ? [d.responsibleId] : []),
    }))
  }

  const snapshot = (r: DraftRow[]) =>
    JSON.stringify({
      r: r.map((x) => ({ t: x.text.trim(), m: [...x.memberIds].sort() })),
    })

  const [rows, setRows] = useState<DraftRow[]>(() => buildDrafts(meeting))
  const [saving, setSaving] = useState(false)
  const [saveErr, setSaveErr] = useState('')
  const [noteDraft, setNoteDraft] = useState('')
  const [noteBusy, setNoteBusy] = useState(false)
  const [noteErr, setNoteErr] = useState('')
  const [editingNoteId, setEditingNoteId] = useState<string | null>(null)
  const [editingNoteText, setEditingNoteText] = useState('')
  const [editNoteBusy, setEditNoteBusy] = useState(false)
  const [editNoteErr, setEditNoteErr] = useState('')
  const [linkDraft, setLinkDraft] = useState('')
  const [linkBusy, setLinkBusy] = useState(false)
  const [linkErr, setLinkErr] = useState('')
  const [editingLinkId, setEditingLinkId] = useState<string | null>(null)
  const [editingLinkUrl, setEditingLinkUrl] = useState('')
  const [editLinkBusy, setEditLinkBusy] = useState(false)
  const [editLinkErr, setEditLinkErr] = useState('')

  const contributions = meeting.contributions ?? []
  const legacyNote = meeting.momNotes?.trim() ?? ''
  const showLegacyNote = legacyNote.length > 0 && !contributions.some((c) => c.content.trim() === legacyNote)
  const recordingLinks = meeting.recordingLinks ?? []
  const legacyRecording = meeting.recordingUrl?.trim() ?? ''
  const showLegacyRecording = legacyRecording.length > 0 && !recordingLinks.some((rl) => rl.url.trim() === legacyRecording)

  const addContribution = async () => {
    const content = noteDraft.trim()
    if (!content || noteBusy) return
    setNoteErr('')
    setNoteBusy(true)
    try {
      await api.post(`/meetings/${meeting.id}/contributions`, { content, discussionId: null })
      setNoteDraft('')
      toast('Contribution added')
      onRefresh()
    } catch (err) {
      setNoteErr((err as Error).message)
    } finally {
      setNoteBusy(false)
    }
  }

  const startEditContribution = (contribId: string, content: string) => {
    setEditingNoteId(contribId)
    setEditingNoteText(content)
    setEditNoteErr('')
  }

  const cancelEditContribution = () => {
    setEditingNoteId(null)
    setEditingNoteText('')
    setEditNoteErr('')
  }

  const saveEditedContribution = async () => {
    if (!editingNoteId || editNoteBusy) return
    const content = editingNoteText.trim()
    if (!content) {
      setEditNoteErr('Contribution cannot be empty.')
      return
    }
    setEditNoteErr('')
    setEditNoteBusy(true)
    try {
      await api.patch(`/meetings/${meeting.id}/contributions/${editingNoteId}`, { content })
      setEditingNoteId(null)
      setEditingNoteText('')
      toast('Contribution updated')
      onRefresh()
    } catch (err) {
      setEditNoteErr((err as Error).message)
    } finally {
      setEditNoteBusy(false)
    }
  }

  const addRecordingLink = async () => {
    const url = linkDraft.trim()
    if (!url || linkBusy) return
    if (!isHttpUrl(url)) {
      setLinkErr('Link must start with http:// or https://')
      return
    }
    setLinkErr('')
    setLinkBusy(true)
    try {
      await api.post(`/meetings/${meeting.id}/recording-links`, { url })
      setLinkDraft('')
      toast('Recording link added')
      onRefresh()
    } catch (err) {
      setLinkErr((err as Error).message)
    } finally {
      setLinkBusy(false)
    }
  }

  const startEditLink = (linkId: string, url: string) => {
    setEditingLinkId(linkId)
    setEditingLinkUrl(url)
    setEditLinkErr('')
  }

  const cancelEditLink = () => {
    setEditingLinkId(null)
    setEditingLinkUrl('')
    setEditLinkErr('')
  }

  const saveEditedLink = async () => {
    if (!editingLinkId || editLinkBusy) return
    const url = editingLinkUrl.trim()
    if (!url || !isHttpUrl(url)) {
      setEditLinkErr('Link must start with http:// or https://')
      return
    }
    setEditLinkErr('')
    setEditLinkBusy(true)
    try {
      await api.patch(`/meetings/${meeting.id}/recording-links/${editingLinkId}`, { url })
      setEditingLinkId(null)
      setEditingLinkUrl('')
      toast('Recording link updated')
      onRefresh()
    } catch (err) {
      setEditLinkErr((err as Error).message)
    } finally {
      setEditLinkBusy(false)
    }
  }

  useEffect(() => {
    setRows(buildDrafts(meeting))
  }, [meeting.id, meeting.momSavedAt, meeting.discussions.length])

  const savedBaseline = useMemo(
    () => snapshot(buildDrafts(meeting)),
    [meeting],
  )
  const isDirty = canSaveMom && snapshot(rows) !== savedBaseline

  useEffect(() => {
    if (!isDirty) return
    const onUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault()
      e.returnValue = ''
    }
    window.addEventListener('beforeunload', onUnload)
    return () => window.removeEventListener('beforeunload', onUnload)
  }, [isDirty])

  const allPeople = people.data ?? []
  const addPoint = () => setRows((prev) => [...prev, { key: `new-${Date.now()}-${prev.length}`, text: '', memberIds: [] }])
  const removePoint = (key: string) => setRows((prev) => (prev.length > 1 ? prev.filter((r) => r.key !== key) : [{ key: 'row-0', text: '', memberIds: [] }]))
  const updatePointText = (key: string, text: string) => setRows((prev) => prev.map((r) => (r.key === key ? { ...r, text } : r)))
  const togglePointMember = (key: string, uid: string) =>
    setRows((prev) =>
      prev.map((r) =>
        r.key === key
          ? { ...r, memberIds: r.memberIds.includes(uid) ? r.memberIds.filter((x) => x !== uid) : [...r.memberIds, uid] }
          : r,
      ),
    )
  const clearPointMembers = (key: string) =>
    setRows((prev) => prev.map((r) => (r.key === key ? { ...r, memberIds: [] } : r)))

  const saveMom = async (e?: FormEvent) => {
    e?.preventDefault()
    if (saving) return
    setSaveErr('')
    const filled = rows.filter((r) => r.text.trim().length > 0)
    if (filled.length === 0) {
      return setSaveErr('Add at least one discussion point before saving.')
    }
    setSaving(true)
    try {
      await api.put(`/meetings/${meeting.id}/mom`, {
        points: filled.map((r) => ({ id: r.id, text: r.text.trim(), memberIds: r.memberIds })),
      })
      toast('Minutes of Meeting (MoM) saved')
      onRefresh()
    } catch (err) {
      setSaveErr((err as Error).message)
    } finally {
      setSaving(false)
    }
  }

  return (
    <section className="mo-section mom-section" aria-labelledby="mo-sec-mom">
      <form className="mom-shell" onSubmit={saveMom}>
        <div className="mo-block mom-head-bar">
          <div className="mom-card-title">
            <h2 id="mo-sec-mom"><NotebookPen size={16} aria-hidden /> Minutes of Meeting (MoM)</h2>
            {meeting.momSavedAt && (
              <span className="badge badge-success mom-saved-badge">
                Saved {formatLocalDateTime(meeting.momSavedAt)}{meeting.momSavedBy ? ` · ${meeting.momSavedBy.name}` : ''}
              </span>
            )}
          </div>
          {canTagMembers && (
            <TagMembersPopover meeting={meeting} people={allPeople} onTagged={onRefresh} />
          )}
        </div>

        {/* Discussion Points (individual compact blocks; narrow textarea with retained height) */}
        <div className="mom-points-list" role="list" aria-label="Discussion points">
          {canSaveMom ? (
            rows.map((row, idx) => (
              <div key={row.key} className="mom-point-blocks" role="listitem">
                <div className="mo-block mom-num-block" aria-hidden>{idx + 1}</div>
                <textarea
                  className="input mom-point-textarea"
                  rows={3}
                  value={row.text}
                  onChange={(e) => updatePointText(row.key, e.target.value)}
                  placeholder="Write discussion point here..."
                  aria-label={`Discussion point ${idx + 1}`}
                />
                <div className="mo-block mom-members-block">
                  <InvolvedMembersSelect
                    people={allPeople}
                    selectedIds={row.memberIds}
                    onToggle={(uid) => togglePointMember(row.key, uid)}
                    onClear={() => clearPointMembers(row.key)}
                    pointIndex={idx}
                  />
                </div>
                <div className="mo-block mom-del-block no-print">
                  <button
                    type="button"
                    className="icon-btn mom-point-del"
                    title="Delete point"
                    aria-label={`Delete point ${idx + 1}`}
                    onClick={() => removePoint(row.key)}
                  >
                    <Trash2 size={15} />
                  </button>
                </div>
              </div>
            ))
          ) : meeting.discussions.length === 0 ? (
            <div className="mo-block mom-empty-points faint small">No discussion points added yet.</div>
          ) : (
            meeting.discussions.map((d, idx) => {
              const members = (d.members ?? []).length > 0
                ? (d.members ?? []).map((m) => m.name)
                : d.responsible?.name ? [d.responsible.name] : []
              return (
                <div key={d.id} className="mom-point-blocks mom-point-readonly" role="listitem">
                  <div className="mo-block mom-num-block" aria-hidden>{idx + 1}</div>
                  <div className="mo-block mom-text-readonly">
                    <p className="mo-pre mom-point-text">{d.details || d.title}</p>
                  </div>
                  <div className="mo-block mom-members-block">
                    {members.length > 0 ? (
                      <span className="mom-ms-chips">
                        {members.map((name) => (
                          <span key={name} className="mom-ms-chip">{name}</span>
                        ))}
                      </span>
                    ) : (
                      <span className="faint small">—</span>
                    )}
                  </div>
                </div>
              )
            })
          )}
        </div>

        {canSaveMom && (
          <div className="mom-add-row no-print">
            <button type="button" className="btn btn-sm mom-secondary-btn" onClick={addPoint}>
              <Plus size={14} aria-hidden /> Add Point
            </button>
          </div>
        )}

        {/* Bottom 3 separate compact cards in one row on desktop */}
        <div className="mom-bottom-grid">
          <div className="mo-block mom-bottom-card mom-notes-card" aria-label="Contributions">
            <div className="mom-subpanel-head">
              <label htmlFor={canContribute ? 'mom-collab-note-input' : undefined} className="mom-field-label">
                <NotebookPen size={14} aria-hidden /> Contributions {contributions.length > 0 && <span className="faint small">({contributions.length})</span>}
              </label>
              <span className="spacer" />
              {canContribute && (
                <button
                  type="button"
                  className="btn btn-sm mom-secondary-btn no-print"
                  disabled={noteBusy || !noteDraft.trim()}
                  onClick={addContribution}
                >
                  <Plus size={13} aria-hidden /> {noteBusy ? 'Adding…' : 'Add'}
                </button>
              )}
            </div>

            {showLegacyNote && (
              <div className="mom-note-item mom-note-legacy">
                <div className="mom-link-head">
                  {meeting.momSavedBy && <Avatar name={meeting.momSavedBy.name} id={meeting.momSavedBy.id} size={18} decorative />}
                  <span className="mom-note-author small mom-link-author">{meeting.momSavedBy?.name ?? 'Previous MoM note'}</span>
                </div>
                {meeting.momSavedAt && <div className="faint small mom-note-time mom-link-time">{formatLocalDateTime(meeting.momSavedAt)}</div>}
                <p className="mom-note-body mo-pre small">{legacyNote}</p>
              </div>
            )}

            {contributions.length > 0 ? (
              <ul className="mom-collab-list" aria-label="Contribution history">
                {contributions.map((c) => {
                  const isEditingThis = editingNoteId === c.id
                  const isEdited = Boolean(c.updatedAt && c.createdAt && c.updatedAt !== c.createdAt)
                  return (
                    <li key={c.id} className="mom-note-item">
                      <div className="mom-link-head">
                        <Avatar name={c.author.name} id={c.author.id} size={18} decorative />
                        <span className="mom-note-author small mom-link-author">{c.author.name}</span>
                        <span className="spacer" />
                        {c.canEdit && !isEditingThis && (
                          <span className="mom-note-actions no-print">
                            <button
                              type="button"
                              className="icon-btn icon-btn-xs"
                              title="Edit contribution"
                              aria-label={`Edit contribution by ${c.author.name}`}
                              onClick={() => startEditContribution(c.id, c.content)}
                            >
                              <Pencil size={12} />
                            </button>
                            <button
                              type="button"
                              className="icon-btn icon-btn-xs"
                              title="Delete contribution"
                              aria-label={`Delete contribution by ${c.author.name}`}
                              onClick={() => onRemoveNote(c.id)}
                            >
                              <Trash2 size={12} />
                            </button>
                          </span>
                        )}
                      </div>
                      <div className="faint small mom-note-time mom-link-time" title={isEdited ? `Edited ${formatLocalDateTime(c.updatedAt)}` : undefined}>
                        {formatLocalDateTime(c.createdAt)}{isEdited ? ' · edited' : ''}
                      </div>
                      {isEditingThis ? (
                        <div className="mom-note-edit no-print">
                          <textarea
                            className="input mom-notes-textarea"
                            rows={2}
                            value={editingNoteText}
                            onChange={(e) => setEditingNoteText(e.target.value)}
                            aria-label="Edit contribution"
                            onKeyDown={(e) => {
                              if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
                                e.preventDefault()
                                saveEditedContribution()
                              }
                            }}
                          />
                          {editNoteErr && <span className="error-text small" role="alert">{editNoteErr}</span>}
                          <div className="mom-note-edit-actions">
                            <button type="button" className="btn btn-sm" disabled={editNoteBusy} onClick={cancelEditContribution}>Cancel</button>
                            <button type="button" className="btn btn-sm btn-primary" disabled={editNoteBusy || !editingNoteText.trim()} onClick={saveEditedContribution}>
                              {editNoteBusy ? 'Saving…' : 'Save'}
                            </button>
                          </div>
                        </div>
                      ) : (
                        <p className="mom-note-body mo-pre small">{c.content}</p>
                      )}
                    </li>
                  )
                })}
              </ul>
            ) : (
              !showLegacyNote && !canContribute && (
                <div className="mom-readonly-box small"><span className="faint">No contributions yet.</span></div>
              )
            )}

            {canContribute && (
              <div className="mom-note-composer no-print">
                <textarea
                  id="mom-collab-note-input"
                  className="input mom-compact-input mom-compact-textarea"
                  rows={1}
                  value={noteDraft}
                  onChange={(e) => setNoteDraft(e.target.value)}
                  placeholder="Write your contribution..."
                  aria-label="Add a contribution"
                  onKeyDown={(e) => {
                    if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
                      e.preventDefault()
                      addContribution()
                    }
                  }}
                />
                {noteErr && <span className="error-text small" role="alert">{noteErr}</span>}
              </div>
            )}
          </div>

          <div className="mo-block mom-bottom-card mom-links-card" aria-label="Video recording links">
            <div className="mom-subpanel-head">
              <label htmlFor={canContribute ? 'mom-recording-input' : undefined} className="mom-field-label">
                <Video size={14} aria-hidden /> Video Recording Link {recordingLinks.length > 0 && <span className="faint small">({recordingLinks.length})</span>}
              </label>
              <span className="spacer" />
              {canContribute && (
                <button
                  type="button"
                  className="btn btn-sm mom-secondary-btn no-print"
                  disabled={linkBusy || !linkDraft.trim()}
                  onClick={addRecordingLink}
                >
                  <Plus size={13} aria-hidden /> {linkBusy ? 'Adding…' : 'Add Link'}
                </button>
              )}
            </div>

            {showLegacyRecording && (
              <div className="mom-note-item mom-note-legacy">
                <div className="mom-link-head">
                  {meeting.momSavedBy && <Avatar name={meeting.momSavedBy.name} id={meeting.momSavedBy.id} size={18} decorative />}
                  <span className="mom-note-author small mom-link-author">{meeting.momSavedBy?.name ?? 'Saved link'}</span>
                </div>
                {meeting.momSavedAt && <div className="faint small mom-note-time mom-link-time">{formatLocalDateTime(meeting.momSavedAt)}</div>}
                <a href={legacyRecording} target="_blank" rel="noopener noreferrer" className="small mo-ext-link mom-recording-url">
                  <ExternalLink size={12} aria-hidden />
                  <span>{legacyRecording}</span>
                </a>
              </div>
            )}

            {recordingLinks.length > 0 ? (
              <ul className="mom-collab-list" aria-label="Recording links list">
                {recordingLinks.map((rl) => {
                  const isEditingThis = editingLinkId === rl.id
                  const isEdited = Boolean(rl.updatedAt && rl.createdAt && rl.updatedAt !== rl.createdAt)
                  return (
                    <li key={rl.id} className="mom-note-item">
                      <div className="mom-link-head">
                        <Avatar name={rl.author.name} id={rl.author.id} size={18} decorative />
                        <span className="mom-note-author small mom-link-author">{rl.author.name}</span>
                        <span className="spacer" />
                        {rl.canEdit && !isEditingThis && (
                          <span className="mom-note-actions no-print">
                            <button
                              type="button"
                              className="icon-btn icon-btn-xs"
                              title="Edit link"
                              aria-label={`Edit recording link by ${rl.author.name}`}
                              onClick={() => startEditLink(rl.id, rl.url)}
                            >
                              <Pencil size={12} />
                            </button>
                            <button
                              type="button"
                              className="icon-btn icon-btn-xs"
                              title="Delete link"
                              aria-label={`Delete recording link by ${rl.author.name}`}
                              onClick={() => onRemoveRecording(rl.id)}
                            >
                              <Trash2 size={12} />
                            </button>
                          </span>
                        )}
                      </div>
                      <div className="faint small mom-note-time mom-link-time" title={isEdited ? `Edited ${formatLocalDateTime(rl.updatedAt)}` : undefined}>
                        {formatLocalDateTime(rl.createdAt)}{isEdited ? ' · edited' : ''}
                      </div>
                      {isEditingThis ? (
                        <div className="mom-note-edit no-print">
                          <input
                            type="url"
                            className="input input-sm"
                            value={editingLinkUrl}
                            onChange={(e) => setEditingLinkUrl(e.target.value)}
                            aria-label="Edit recording link URL"
                            placeholder="https://..."
                          />
                          {editLinkErr && <span className="error-text small" role="alert">{editLinkErr}</span>}
                          <div className="mom-note-edit-actions">
                            <button type="button" className="btn btn-sm" disabled={editLinkBusy} onClick={cancelEditLink}>Cancel</button>
                            <button type="button" className="btn btn-sm btn-primary" disabled={editLinkBusy || !editingLinkUrl.trim()} onClick={saveEditedLink}>
                              {editLinkBusy ? 'Saving…' : 'Save'}
                            </button>
                          </div>
                        </div>
                      ) : (
                        <a href={rl.url} target="_blank" rel="noopener noreferrer" className="small mo-ext-link mom-recording-url">
                          <ExternalLink size={12} aria-hidden />
                          <span>{rl.url}</span>
                        </a>
                      )}
                    </li>
                  )
                })}
              </ul>
            ) : (
              !showLegacyRecording && !canContribute && <span className="faint small">No recording link added.</span>
            )}

            {canContribute && (
              <div className="mom-note-composer no-print">
                <input
                  id="mom-recording-input"
                  type="url"
                  className="input mom-compact-input"
                  value={linkDraft}
                  onChange={(e) => setLinkDraft(e.target.value)}
                  placeholder="https://..."
                  aria-label="Add a video recording link"
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      e.preventDefault()
                      addRecordingLink()
                    }
                  }}
                />
                {linkErr && <span className="error-text small" role="alert">{linkErr}</span>}
              </div>
            )}
          </div>

          <div className="mo-block mom-bottom-card mom-attachments-card" aria-label="Attachments">
            <div className="mom-subpanel-head">
              <span className="mom-field-label">
                <Paperclip size={14} aria-hidden /> Attachments ({meeting.attachments.length})
              </span>
              <span className="spacer" />
              {canAttach && (
                <label className={`btn btn-sm mom-secondary-btn no-print ${uploading ? 'disabled' : ''}`}>
                  <Upload size={13} aria-hidden /> {uploading ? t('Uploading…') : 'Upload'}
                  <input type="file" multiple className="mo-sr-file" disabled={uploading} onChange={(e) => { onUpload(e.target.files); e.target.value = '' }} />
                </label>
              )}
            </div>
            {meeting.attachments.length === 0 ? (
              <span className="faint small">No files uploaded yet.</span>
            ) : (
              <ul className="mom-collab-list" aria-label="Uploaded files">
                {meeting.attachments.map((a) => (
                  <li key={a.id} className="mom-note-item mom-att-item">
                    <div className="mom-link-head">
                      {a.uploadedBy && <Avatar name={a.uploadedBy.name} id={a.uploadedBy.id} size={18} decorative />}
                      <span className="mom-note-author small mom-link-author">{a.uploadedBy?.name ?? 'Unknown'}</span>
                      <span className="spacer" />
                      {a.canDelete && (
                        <button
                          type="button"
                          className="icon-btn icon-btn-xs no-print"
                          title="Delete attachment"
                          aria-label={`Remove ${a.name}`}
                          onClick={() => onRemoveAttachment(a.id, a.name)}
                        >
                          <Trash2 size={12} />
                        </button>
                      )}
                    </div>
                    <div className="faint small mom-note-time mom-link-time">{formatLocalDateTime(a.createdAt)}</div>
                    <div className="mom-att-file-row">
                      <Paperclip size={12} aria-hidden />
                      <a href={a.url} download={a.name} className="small mom-att-link">{a.name}</a>
                      <span className="faint small">{formatBytes(a.size)}</span>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>

        {canSaveMom && (
          <div className="mom-save-bar no-print">
            {saveErr && <span className="error-text small" role="alert">{saveErr}</span>}
            {!saveErr && isDirty && <span className="faint small">Unsaved changes</span>}
            <span className="spacer" />
            <button type="submit" className="btn btn-primary mom-save-btn" disabled={saving}>
              {saving ? 'Saving MoM…' : 'Save MoM'}
            </button>
          </div>
        )}
      </form>
    </section>
  )
}
