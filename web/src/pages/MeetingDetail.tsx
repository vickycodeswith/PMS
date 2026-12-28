import { t } from '../i18n'
import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Building2, CalendarDays, ChevronLeft, Clock, Download, FolderKanban, History,
  MapPin, NotebookPen, Paperclip, Pencil, Plus, Printer, Trash2, Users, X,
} from 'lucide-react'
import {
  api, dateTime, shortDate, type MeetingAttendance, type MeetingDetail as MeetingDetailData, type MeetingStatus, type Person,
} from '../api'
import { Avatar, Confirm, Empty, ErrorBox, Loading, Modal, useMe, usePeople, useToast } from '../ui'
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
  'mom.contribution_added': () => 'Added a post-meeting contribution',
  'mom.contribution_updated': () => 'Updated a post-meeting contribution',
  'mom.contribution_deleted': () => 'Removed a post-meeting contribution',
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

// ---- main page ----

type ConfirmTarget =
  | { kind: 'meeting' }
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
          <Link to="/meetings" className="btn btn-sm btn-ghost"><ChevronLeft size={15} /> MoM</Link>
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
          {meeting.organization && (
            <span className="badge">
              <Building2 size={12} /> {meeting.organization.name}
            </span>
          )}
          {meeting.roomNumber && (
            <span className="badge">
              <MapPin size={12} /> Room {meeting.roomNumber}
            </span>
          )}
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
          {meeting.organization && (
            <p className="small"><Building2 size={14} aria-hidden /> Organization: <strong>{meeting.organization.name}</strong></p>
          )}
          {meeting.roomNumber && (
            <p className="small"><MapPin size={14} aria-hidden /> Room: <strong>{meeting.roomNumber}</strong></p>
          )}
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
                              {p.addedAfterMeeting && <span className="badge">Tagged after meeting</span>}
                            </div>
                            <div className="faint small mo-show-sm">{p.email}</div>
                            {(p.designation || p.department) && (
                              <div className="faint small">{[p.designation, p.department].filter(Boolean).join(' · ')}</div>
                            )}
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

      {/* Minutes of Meeting (MoM) */}
      <MomSection
        meeting={meeting}
        onRefresh={refresh}
        onUpload={uploadAttachments}
        uploading={uploading}
        onRemoveAttachment={(attId, name) => setConfirming({ kind: 'attachment', id: attId, name })}
      />

      {/* attachments */}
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

function MomSection({
  meeting,
  onRefresh,
  onUpload,
  uploading,
  onRemoveAttachment,
}: {
  meeting: MeetingDetailData
  onRefresh: () => void
  onUpload: (files: FileList | null) => void
  uploading: boolean
  onRemoveAttachment: (id: string, name: string) => void
}) {
  const toast = useToast()
  const people = usePeople()
  const canSaveMom = !!meeting.permissions.canSaveMom
  const canTagMembers = !!meeting.permissions.canTagMembers
  const canContribute = !!meeting.permissions.canContribute
  const canAttach = meeting.permissions.canManageMinutes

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

  const [rows, setRows] = useState<DraftRow[]>(() => buildDrafts(meeting))
  const [notes, setNotes] = useState(meeting.momNotes ?? '')
  const [recordingUrl, setRecordingUrl] = useState(meeting.recordingUrl ?? '')
  const [saving, setSaving] = useState(false)
  const [saveErr, setSaveErr] = useState('')
  const [tagUserIds, setTagUserIds] = useState<string[]>([])
  const [tagPointId, setTagPointId] = useState('')
  const [tagging, setTagging] = useState(false)
  const [contribText, setContribText] = useState('')
  const [contribPointId, setContribPointId] = useState('')
  const [contribBusy, setContribBusy] = useState(false)
  const [editingContrib, setEditingContrib] = useState<{ id: string; content: string } | null>(null)

  useEffect(() => {
    setRows(buildDrafts(meeting))
    setNotes(meeting.momNotes ?? '')
    setRecordingUrl(meeting.recordingUrl ?? '')
  }, [meeting.id, meeting.momSavedAt, meeting.momNotes, meeting.recordingUrl, meeting.discussions.length])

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

  const saveMom = async (e?: FormEvent) => {
    e?.preventDefault()
    setSaveErr('')
    const trimmedRec = recordingUrl.trim()
    if (trimmedRec && !isHttpUrl(trimmedRec)) {
      return setSaveErr('Video recording link must start with http:// or https://')
    }
    const filled = rows.filter((r) => r.text.trim().length > 0)
    if (filled.length === 0) {
      return setSaveErr('Enter at least one discussion point before saving the MoM.')
    }
    setSaving(true)
    try {
      await api.put(`/meetings/${meeting.id}/mom`, {
        notes: notes.trim() || null,
        recordingUrl: trimmedRec || null,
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

  const tagMembers = async () => {
    if (tagUserIds.length === 0) return
    setTagging(true)
    try {
      await api.post(`/meetings/${meeting.id}/mom/members`, {
        userIds: tagUserIds,
        discussionId: tagPointId || null,
      })
      setTagUserIds([])
      setTagPointId('')
      toast('Member(s) tagged and notified')
      onRefresh()
    } catch (err) {
      toast((err as Error).message)
    } finally {
      setTagging(false)
    }
  }

  const addContribution = async (e: FormEvent) => {
    e.preventDefault()
    if (!contribText.trim()) return
    setContribBusy(true)
    try {
      await api.post(`/meetings/${meeting.id}/contributions`, {
        content: contribText.trim(),
        discussionId: contribPointId || null,
      })
      setContribText('')
      setContribPointId('')
      toast('Contribution added')
      onRefresh()
    } catch (err) {
      toast((err as Error).message)
    } finally {
      setContribBusy(false)
    }
  }

  const saveEditedContribution = async () => {
    if (!editingContrib || !editingContrib.content.trim()) return
    try {
      await api.patch(`/meetings/${meeting.id}/contributions/${editingContrib.id}`, { content: editingContrib.content.trim() })
      setEditingContrib(null)
      toast('Contribution updated')
      onRefresh()
    } catch (err) {
      toast((err as Error).message)
    }
  }

  const deleteContribution = async (cid: string) => {
    try {
      await api.del(`/meetings/${meeting.id}/contributions/${cid}`)
      toast('Contribution removed')
      onRefresh()
    } catch (err) {
      toast((err as Error).message)
    }
  }

  const contributions = meeting.contributions ?? []
  const pointNumber = new Map<string, number>()
  meeting.discussions.forEach((d, idx) => pointNumber.set(d.id, idx + 1))

  return (
    <section className="mo-section" aria-labelledby="mo-sec-mom">
      <div className="mo-section-head">
        <h2 id="mo-sec-mom"><NotebookPen size={17} /> Minutes of Meeting (MoM)</h2>
        {meeting.momSavedAt && (
          <span className="badge badge-success">
            Saved {formatLocalDateTime(meeting.momSavedAt)}{meeting.momSavedBy ? ` · ${meeting.momSavedBy.name}` : ''}
          </span>
        )}
      </div>

      <form className="mom-editor-card" onSubmit={saveMom}>
        <div className="mom-table-wrap">
          <table className="mom-table">
            <thead>
              <tr>
                <th className="mom-col-num">List of MoM</th>
                <th>Write down pointers discussed in Meeting</th>
                <th className="mom-col-members">Involved Members</th>
                {canSaveMom && <th className="mom-col-act no-print"><span className="sr-only">Delete</span></th>}
              </tr>
            </thead>
            <tbody>
              {canSaveMom ? (
                rows.map((row, idx) => (
                  <tr key={row.key}>
                    <td className="mom-col-num">{idx + 1}</td>
                    <td>
                      <textarea
                        className="input mom-point-input"
                        rows={2}
                        value={row.text}
                        onChange={(e) => updatePointText(row.key, e.target.value)}
                        placeholder={`Discussion point ${idx + 1}…`}
                        aria-label={`Discussion point ${idx + 1}`}
                      />
                    </td>
                    <td className="mom-col-members">
                      <div className="mom-member-list">
                        {allPeople.map((p) => {
                          const on = row.memberIds.includes(p.id)
                          return (
                            <label key={p.id} className={`mom-member-chip ${on ? 'on' : ''}`}>
                              <input type="checkbox" checked={on} onChange={() => togglePointMember(row.key, p.id)} />
                              <span>{p.name}</span>
                            </label>
                          )
                        })}
                      </div>
                    </td>
                    <td className="mom-col-act no-print">
                      <button
                        type="button"
                        className="icon-btn"
                        title="Remove point"
                        aria-label={`Remove point ${idx + 1}`}
                        onClick={() => removePoint(row.key)}
                      >
                        <Trash2 size={14} />
                      </button>
                    </td>
                  </tr>
                ))
              ) : meeting.discussions.length === 0 ? (
                <tr>
                  <td colSpan={3} className="faint small" style={{ textAlign: 'center', padding: 18 }}>
                    No MoM discussion points saved yet.
                  </td>
                </tr>
              ) : (
                meeting.discussions.map((d, idx) => (
                  <tr key={d.id}>
                    <td className="mom-col-num">{idx + 1}</td>
                    <td className="mo-pre small">{d.details || d.title}</td>
                    <td className="mom-col-members small">
                      {(d.members ?? []).length > 0
                        ? (d.members ?? []).map((m) => m.name).join(', ')
                        : d.responsible?.name ?? '—'}
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>

        {canSaveMom && (
          <div className="mom-actions-bar no-print">
            <button type="button" className="btn btn-sm" onClick={addPoint}>
              <Plus size={14} /> Add Point
            </button>
          </div>
        )}

        <div className="field" style={{ margin: 0 }}>
          <label htmlFor="mom-notes">Notes (if any)</label>
          {canSaveMom ? (
            <textarea
              id="mom-notes"
              className="input"
              rows={3}
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              placeholder="Optional additional meeting notes…"
            />
          ) : (
            <div className="mom-subcard small mo-pre">{meeting.momNotes || '—'}</div>
          )}
        </div>

        <div className="mom-attach-grid">
          <div className="mom-subcard">
            <strong className="small">Video Recording Link</strong>
            {canSaveMom ? (
              <input
                id="mom-recording"
                type="url"
                className="input"
                value={recordingUrl}
                onChange={(e) => setRecordingUrl(e.target.value)}
                placeholder="https://..."
                aria-label="Video recording link"
              />
            ) : null}
            {meeting.recordingUrl ? (
              <a href={meeting.recordingUrl} target="_blank" rel="noopener noreferrer" className="small" style={{ overflowWrap: 'anywhere' }}>
                {meeting.recordingUrl}
              </a>
            ) : (
              !canSaveMom && <span className="faint small">No recording link added.</span>
            )}
          </div>

          <div className="mom-subcard">
            <div className="row">
              <strong className="small">File Attachments ({meeting.attachments.length})</strong>
              <span className="spacer" />
              {canAttach && (
                <label className={`btn btn-sm no-print ${uploading ? 'disabled' : ''}`}>
                  <Paperclip size={13} /> {uploading ? t('Uploading…') : 'Upload file'}
                  <input type="file" multiple className="mo-sr-file" disabled={uploading} onChange={(e) => { onUpload(e.target.files); e.target.value = '' }} />
                </label>
              )}
            </div>
            {meeting.attachments.length === 0 ? (
              <span className="faint small">No files uploaded yet.</span>
            ) : (
              <div className="mo-note-attachments" style={{ marginTop: 0 }}>
                {meeting.attachments.map((a) => (
                  <span key={a.id} className="mo-att-chip">
                    <Paperclip size={12} aria-hidden />
                    <a href={a.url} download={a.name}>{a.name}</a>
                    <span className="faint small">{formatBytes(a.size)}</span>
                    {canAttach && (
                      <button type="button" className="icon-btn icon-btn-xs no-print" aria-label={`Remove ${a.name}`} onClick={() => onRemoveAttachment(a.id, a.name)}>
                        <X size={12} />
                      </button>
                    )}
                  </span>
                ))}
              </div>
            )}
          </div>
        </div>

        {canSaveMom && (
          <div className="mom-actions-bar no-print">
            {saveErr && <span className="error-text small" role="alert">{saveErr}</span>}
            <span className="spacer" />
            <button type="submit" className="btn btn-primary" disabled={saving}>
              {saving ? 'Saving MoM…' : 'Save MoM'}
            </button>
          </div>
        )}
      </form>

      {/* Add Members After the Meeting */}
      {canTagMembers && (
        <div className="mom-tag-row no-print">
          <div className="field" style={{ margin: 0, flex: '2 1 260px' }}>
            <span className="field-label">Add members after the meeting</span>
            <div className="mom-member-list">
              {allPeople.map((p) => {
                const on = tagUserIds.includes(p.id)
                return (
                  <label key={p.id} className={`mom-member-chip ${on ? 'on' : ''}`}>
                    <input
                      type="checkbox"
                      checked={on}
                      onChange={() => setTagUserIds((ids) => (ids.includes(p.id) ? ids.filter((x) => x !== p.id) : [...ids, p.id]))}
                    />
                    <span>{p.name}</span>
                  </label>
                )
              })}
            </div>
          </div>
          <div className="field" style={{ margin: 0, minWidth: 180 }}>
            <label htmlFor="mom-tag-point">Associate with MoM point</label>
            <select id="mom-tag-point" className="select" value={tagPointId} onChange={(e) => setTagPointId(e.target.value)}>
              <option value="">General MoM</option>
              {meeting.discussions.map((d, idx) => (
                <option key={d.id} value={d.id}>#{idx + 1} · {(d.details || d.title).slice(0, 40)}</option>
              ))}
            </select>
          </div>
          <button type="button" className="btn" disabled={tagging || tagUserIds.length === 0} onClick={tagMembers}>
            {tagging ? 'Tagging…' : 'Tag member(s)'}
          </button>
        </div>
      )}

      {/* Post-Meeting Contributions by Involved Members */}
      <div style={{ marginTop: 18 }}>
        <h3 style={{ margin: '0 0 8px', fontSize: 15 }}>Post-Meeting Contributions ({contributions.length})</h3>
        {contributions.length === 0 ? (
          <p className="faint small" style={{ margin: 0 }}>No member contributions yet.</p>
        ) : (
          <div className="mom-contrib-list">
            {contributions.map((c) => {
              const ptNum = c.discussionId ? pointNumber.get(c.discussionId) : undefined
              const isEditing = editingContrib?.id === c.id
              return (
                <article key={c.id} className="mom-contrib-card">
                  <div className="mom-contrib-head">
                    <Avatar name={c.author.name} id={c.author.id} size={22} />
                    <strong className="small">{c.author.name}</strong>
                    {c.author.department && <span className="faint small">{c.author.department}</span>}
                    {ptNum && <span className="badge">MoM #{ptNum}</span>}
                    <span className="faint small">{formatLocalDateTime(c.createdAt)}</span>
                    {c.canEdit && (
                      <span className="mo-row-actions no-print">
                        <button type="button" className="icon-btn" title="Edit contribution" aria-label="Edit contribution" onClick={() => setEditingContrib({ id: c.id, content: c.content })}>
                          <Pencil size={13} />
                        </button>
                        <button type="button" className="icon-btn" title="Delete contribution" aria-label="Delete contribution" onClick={() => deleteContribution(c.id)}>
                          <Trash2 size={13} />
                        </button>
                      </span>
                    )}
                  </div>
                  {isEditing ? (
                    <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                      <textarea className="input" rows={2} value={editingContrib.content} onChange={(e) => setEditingContrib({ ...editingContrib, content: e.target.value })} />
                      <div className="row" style={{ gap: 6 }}>
                        <button type="button" className="btn btn-sm btn-primary" onClick={saveEditedContribution}>Save</button>
                        <button type="button" className="btn btn-sm" onClick={() => setEditingContrib(null)}>Cancel</button>
                      </div>
                    </div>
                  ) : (
                    <p className="mo-pre small" style={{ margin: 0 }}>{c.content}</p>
                  )}
                </article>
              )
            })}
          </div>
        )}

        {canContribute && (
          <form className="mom-contrib-form no-print" onSubmit={addContribution}>
            <div className="row" style={{ gap: 8, flexWrap: 'wrap' }}>
              <label htmlFor="mom-contrib-point" className="small" style={{ fontWeight: 600 }}>Add your contribution / update</label>
              <select id="mom-contrib-point" className="select select-sm" style={{ width: 'auto' }} value={contribPointId} onChange={(e) => setContribPointId(e.target.value)}>
                <option value="">General MoM</option>
                {meeting.discussions.map((d, idx) => (
                  <option key={d.id} value={d.id}>MoM #{idx + 1}</option>
                ))}
              </select>
            </div>
            <textarea
              className="input"
              rows={2}
              value={contribText}
              onChange={(e) => setContribText(e.target.value)}
              placeholder="Add an update, clarification, or additional point…"
              required
            />
            <div className="row">
              <span className="faint small">Original organizer MoM content remains intact.</span>
              <span className="spacer" />
              <button type="submit" className="btn btn-sm btn-primary" disabled={contribBusy || !contribText.trim()}>
                {contribBusy ? 'Posting…' : 'Add Contribution'}
              </button>
            </div>
          </form>
        )}
      </div>
    </section>
  )
}
