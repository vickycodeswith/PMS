import { t, locale } from '../i18n'
import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Building2, CalendarDays, Clock, FolderKanban, ListChecks, MapPin, NotebookPen, Plus, Search, Users, X,
} from 'lucide-react'
import {
  api, qs, type ActionPriority, type ActionStatus, type MeetingAttendance, type MeetingDetail, type MeetingStatus, type MeetingSummary, type MeetingType, type MeetingView,
} from '../api'
import { Avatar, Empty, ErrorBox, Loading, Modal, Tabs, useMe, usePeople, useProjects, useToast } from '../ui'
import './Meetings.css'

// ---- shared labels & formatting ----

export const meetingStatusLabel = (s: string) => {
  switch (s) {
    case 'scheduled':
      return t('Scheduled')
    case 'in_progress':
      return t('In progress')
    case 'completed':
      return t('Completed')
    case 'cancelled':
      return t('Cancelled')
    default:
      return s
  }
}

export const meetingTypeLabel = (v: string) => (v === 'project' ? t('Project meeting') : t('General company meeting'))
export const attendanceLabel = (v: string) => {
  switch (v) {
    case 'invited':
      return t('Invited')
    case 'accepted':
      return t('Accepted')
    case 'declined':
      return t('Declined')
    case 'attended':
      return t('Attended')
    case 'absent':
      return t('Absent')
    default:
      return v
  }
}
export const priorityLabel = (v: string) => {
  switch (v) {
    case 'low':
      return t('Low')
    case 'medium':
      return t('Medium')
    case 'high':
      return t('High')
    case 'urgent':
      return t('Urgent')
    default:
      return v
  }
}
export const actionStatusLabel = (v: string) => {
  switch (v) {
    case 'open':
      return t('Open')
    case 'in_progress':
      return t('In progress')
    case 'completed':
      return t('Completed')
    case 'cancelled':
      return t('Cancelled')
    default:
      return v
  }
}

export const MEETING_STATUSES: { id: string; label: () => string }[] = [
  { id: 'scheduled', label: () => t('Scheduled') },
  { id: 'in_progress', label: () => t('In progress') },
  { id: 'completed', label: () => t('Completed') },
  { id: 'cancelled', label: () => t('Cancelled') },
]
export const ATTENDANCES: MeetingAttendance[] = ['invited', 'accepted', 'declined', 'attended', 'absent']
export const ACTION_PRIORITIES: ActionPriority[] = ['low', 'medium', 'high', 'urgent']
export const ACTION_STATUSES: ActionStatus[] = ['open', 'in_progress', 'completed', 'cancelled']

export function formatDuration(seconds: number): string {
  const mins = Math.max(0, Math.round(seconds / 60))
  const h = Math.floor(mins / 60)
  const m = mins % 60
  if (h > 0 && m > 0) return t('{hours}h {minutes}m', { hours: h, minutes: m })
  if (h > 0) return t('{hours}h', { hours: h })
  return t('{minutes}m', { minutes: m })
}

export function formatLocalDate(date: string): string {
  try {
    const [y, m, d] = date.split('-').map(Number)
    return new Intl.DateTimeFormat(locale(), { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric', timeZone: 'UTC' }).format(new Date(Date.UTC(y, m - 1, d)))
  } catch {
    return date
  }
}

function dayDiff(date: string, endDate: string): number {
  try {
    const [y1, m1, d1] = date.split('-').map(Number)
    const [y2, m2, d2] = endDate.split('-').map(Number)
    return Math.round((Date.UTC(y2, m2 - 1, d2) - Date.UTC(y1, m1 - 1, d1)) / 86_400_000)
  } catch {
    return 0
  }
}

export function formatMeetingWhen(m: { date: string; startTime: string; endTime: string; endDate: string }): string {
  const diff = dayDiff(m.date, m.endDate)
  const suffix = diff > 0 ? ` (${diff === 1 ? t('next day') : t('+{n} days', { n: diff })})` : ''
  return `${formatLocalDate(m.date)} · ${m.startTime}–${m.endTime}${suffix}`
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / (1024 * 1024)).toFixed(1)} MB`
}

function todayIso(): string {
  const d = new Date()
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}

function useDebounced<T>(value: T, ms = 250): T {
  const [v, setV] = useState(value)
  useEffect(() => {
    const h = setTimeout(() => setV(value), ms)
    return () => clearTimeout(h)
  }, [value, ms])
  return v
}

function addDays(date: string, days: number): string {
  const [y, m, d] = date.split('-').map(Number)
  if (!y || !m || !d) return date
  const dt = new Date(Date.UTC(y, m - 1, d + days))
  const p = (n: number) => String(n).padStart(2, '0')
  return `${dt.getUTCFullYear()}-${p(dt.getUTCMonth() + 1)}-${p(dt.getUTCDate())}`
}

/** Computes the duration from local date/time inputs, crossing midnight when needed. */
export function previewDuration(date: string, startTime: string, endTime: string, explicitEndDate?: string): { seconds: number; endDate: string; error?: string } | null {
  if (!date || !startTime || !endTime) return null
  const st = startTime.split(':').map(Number)
  const et = endTime.split(':').map(Number)
  if (st.length < 2 || et.length < 2 || st.some(Number.isNaN) || et.some(Number.isNaN)) return null
  if (et[0] === st[0] && et[1] === st[1] && !explicitEndDate) return { seconds: 0, endDate: date, error: t('The end time must be after the start time.') }
  let endDate = explicitEndDate || date
  const startMs = Date.parse(`${date}T${startTime}:00Z`)
  if (Number.isNaN(startMs)) return null
  let endMs = Date.parse(`${endDate}T${endTime}:00Z`)
  if (Number.isNaN(endMs)) return null
  if (!explicitEndDate && endMs < startMs) {
    endDate = addDays(date, 1)
    endMs = Date.parse(`${endDate}T${endTime}:00Z`)
  }
  if (endMs <= startMs) return { seconds: 0, endDate, error: t('The end time must be after the start time.') }
  const seconds = Math.round((endMs - startMs) / 1000)
  if (seconds > 7 * 24 * 3600) return { seconds, endDate, error: t('A meeting can be at most seven days long.') }
  return { seconds, endDate }
}

export function toLocalInput(iso: string | null | undefined): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`
}

export function fromLocalInput(v: string): string | undefined {
  if (!v) return undefined
  const d = new Date(v)
  return Number.isNaN(d.getTime()) ? undefined : d.toISOString()
}

export function statusBadgeClass(status: string): string {
  switch (status) {
    case 'scheduled':
      return 'badge badge-accent'
    case 'in_progress':
      return 'badge badge-warning'
    case 'completed':
      return 'badge badge-success'
    case 'cancelled':
      return 'badge'
    default:
      return 'badge'
  }
}

export function priorityBadgeClass(priority: string): string {
  switch (priority) {
    case 'urgent':
      return 'mo-prio mo-prio-urgent'
    case 'high':
      return 'mo-prio mo-prio-high'
    case 'medium':
      return 'mo-prio mo-prio-medium'
    default:
      return 'mo-prio mo-prio-low'
  }
}

// ---- meeting editor ----

export function MeetingEditor({
  meeting,
  initialProjectKey,
  initialType,
  onClose,
  onSaved,
}: {
  meeting?: MeetingDetail
  initialProjectKey?: string
  initialType?: MeetingType
  onClose: () => void
  onSaved?: (meeting?: MeetingDetail) => void
}) {
  const me = useMe().data
  const qc = useQueryClient()
  const toast = useToast()
  const projects = useProjects()
  const people = usePeople()
  const role = me?.user?.role
  const isAdmin = role === 'owner' || role === 'admin'
  const canCompany = !!me?.canCreateCompanyMeetings || isAdmin
  const canProject = !!me?.canCreateProjectMeetings || isAdmin || meeting?.meetingType === 'project'
  const wsTz = me?.workspace?.timeZone || 'UTC'
  const defaultType: MeetingType = initialType ?? meeting?.meetingType ?? (initialProjectKey && canProject ? 'project' : canCompany ? 'company' : 'project')
  const [title, setTitle] = useState(meeting?.title ?? '')
  const [meetingType, setMeetingType] = useState<MeetingType>(defaultType)
  const [projectKey, setProjectKey] = useState(meeting?.project?.key ?? initialProjectKey ?? '')
  const [date, setDate] = useState(meeting?.date ?? todayIso())
  const [startTime, setStartTime] = useState(meeting?.startTime ?? '10:00')
  const [endTime, setEndTime] = useState(meeting?.endTime ?? '11:00')
  const [endDate, setEndDate] = useState(meeting && meeting.endDate && meeting.endDate !== meeting.date ? meeting.endDate : '')
  const [location, setLocation] = useState(meeting?.location ?? '')
  const [description, setDescription] = useState(meeting?.description ?? '')
  const [status, setStatus] = useState<MeetingStatus>(meeting?.status ?? 'scheduled')
  const [organizerId, setOrganizerId] = useState(meeting?.organizerId ?? me?.user?.id ?? '')
  const initialParticipantIds = useMemo(
    () => (meeting?.participants ?? []).map((p) => p.userId).filter((id) => id !== meeting?.organizerId),
    [meeting],
  )
  const [selectedIds, setSelectedIds] = useState<string[]>(initialParticipantIds)
  const [personSearch, setPersonSearch] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')

  const projectOptions = useMemo(() => {
    const list = projects.data ?? []
    if (meeting?.project && !list.some((p) => p.key === meeting.project!.key)) {
      return [...list, { id: meeting.project.id, key: meeting.project.key, name: meeting.project.name } as (typeof list)[number]]
    }
    return list
  }, [projects.data, meeting?.project])

  const preview = previewDuration(date, startTime, endTime, endDate || undefined)
  const previewOk = preview && !preview.error && preview.seconds > 0
  const crossesMidnight = !!preview && !endDate && preview.endDate !== date

  const typeDisabled = (v: MeetingType) => (v === 'project' ? !canProject : !canCompany)

  const togglePerson = (id: string) => setSelectedIds((ids) => (ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id]))
  const filteredPeople = (people.data ?? []).filter((p) => {
    if (!personSearch.trim()) return true
    const n = personSearch.trim().toLowerCase()
    return `${p.name} ${p.email ?? ''}`.toLowerCase().includes(n)
  })

  const submit = async (e?: FormEvent) => {
    e?.preventDefault()
    setErr('')
    if (!title.trim()) return setErr(t('A meeting title is required.'))
    if (meetingType === 'project' && !projectKey) return setErr(t('Choose a project for this project meeting.'))
    if (!date || !startTime || !endTime) return setErr(t('Date, start time and end time are required.'))
    if (!preview || preview.error || preview.seconds <= 0) return setErr(preview?.error ?? t('The end time must be after the start time.'))
    setBusy(true)
    try {
      const payload: Record<string, unknown> = {
        title: title.trim(),
        meetingType,
        projectKey: meetingType === 'project' ? projectKey : undefined,
        date,
        startTime,
        endTime,
        endDate: endDate || undefined,
        location: location.trim() || null,
        description: description.trim() || null,
        status,
        organizerId: isAdmin ? organizerId || undefined : undefined,
      }
      if (!meeting) {
        payload.participantIds = Array.from(new Set(selectedIds)).filter((id) => id !== organizerId)
        const created = await api.post<MeetingDetail>('/meetings', payload)
        await qc.invalidateQueries({ queryKey: ['meetings'] })
        toast(t('Meeting created'))
        onSaved?.(created)
        onClose()
        return
      }
      const updated = await api.patch<MeetingDetail>(`/meetings/${meeting.id}`, payload)
      const finalOthers = Array.from(new Set(selectedIds)).filter((id) => id !== (isAdmin ? organizerId : meeting.organizerId ?? organizerId))
      const finalAll = Array.from(new Set([...finalOthers, isAdmin ? organizerId : meeting.organizerId ?? organizerId].filter(Boolean))).sort()
      const beforeAll = Array.from(new Set(meeting.participants.map((p) => p.userId))).sort()
      const participantsChanged = finalAll.join(',') !== beforeAll.join(',')
      if (participantsChanged) {
        await api.put(`/meetings/${meeting.id}/participants`, { userIds: finalOthers })
      }
      await Promise.all([
        qc.invalidateQueries({ queryKey: ['meetings'] }),
        qc.invalidateQueries({ queryKey: ['meeting', meeting.id] }),
      ])
      toast(t('Meeting saved'))
      onSaved?.(updated)
      onClose()
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  const organizerName = meeting?.organizer?.name ?? people.data?.find((p) => p.id === organizerId)?.name ?? me?.user?.name ?? ''

  return (
    <Modal
      title={meeting ? t('Edit meeting') : t('New meeting')}
      onClose={onClose}
      width={720}
      className="mo-modal"
      footer={
        <>
          {err && <span className="error-text adm-foot-msg" role="alert">{err}</span>}
          <button type="button" className="btn" onClick={onClose}>{t('Cancel')}</button>
          <button type="submit" className="btn btn-primary" form="meeting-form" disabled={busy || !title.trim() || !previewOk}>
            {busy ? t('Saving…') : meeting ? t('Save meeting') : t('Create meeting')}
          </button>
        </>
      }
    >
      <form id="meeting-form" onSubmit={submit}>
        <div className="field">
          <label htmlFor="mo-title">{t('Title')}</label>
          <input id="mo-title" className="input" autoFocus value={title} onChange={(e) => setTitle(e.target.value)} placeholder={t('e.g. Weekly product sync')} required maxLength={200} />
        </div>
        <div className="field">
          <span className="field-label">{t('Meeting type')}</span>
          <div className="mo-type-grid" role="radiogroup" aria-label={t('Meeting type')}>
            <button
              type="button"
              role="radio"
              aria-checked={meetingType === 'project'}
              className={`mo-type-card ${meetingType === 'project' ? 'on' : ''}`}
              disabled={typeDisabled('project')}
              onClick={() => setMeetingType('project')}
            >
              <strong><FolderKanban size={15} /> {t('Project meeting')}</strong>
              <span className="faint small">{t('Linked to one project. Visible to people with access to that project.')}</span>
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={meetingType === 'company'}
              className={`mo-type-card ${meetingType === 'company' ? 'on' : ''}`}
              disabled={typeDisabled('company')}
              onClick={() => setMeetingType('company')}
            >
              <strong><Building2 size={15} /> {t('General company meeting')}</strong>
              <span className="faint small">{t('Company-wide meeting with no project required.')}</span>
            </button>
          </div>
          {meetingType === 'project' && !canProject && <span className="field-hint st-hint-danger">{t('Workspace policy does not allow members to create project meetings.')}</span>}
          {meetingType === 'company' && !canCompany && <span className="field-hint st-hint-danger">{t('Workspace policy does not allow members to create general company meetings.')}</span>}
        </div>
        {meetingType === 'project' && (
          <div className="field">
            <label htmlFor="mo-project">{t('Project')}</label>
            <select id="mo-project" className="select" value={projectKey} onChange={(e) => setProjectKey(e.target.value)} required>
              <option value="">{t('Choose a project…')}</option>
              {projectOptions.map((p) => (
                <option key={p.id} value={p.key}>{p.key} · {p.name}</option>
              ))}
            </select>
          </div>
        )}
        <div className="mo-form-row">
          <div className="field">
            <label htmlFor="mo-date">{t('Meeting date')}</label>
            <input id="mo-date" type="date" className="input" value={date} onChange={(e) => setDate(e.target.value)} required />
          </div>
          <div className="field">
            <label htmlFor="mo-start">{t('Start time')}</label>
            <input id="mo-start" type="time" className="input" value={startTime} onChange={(e) => setStartTime(e.target.value)} required />
          </div>
          <div className="field">
            <label htmlFor="mo-end">{t('End time')}</label>
            <input id="mo-end" type="time" className="input" value={endTime} onChange={(e) => setEndTime(e.target.value)} required />
          </div>
        </div>
        <div className="mo-duration-row">
          <Clock size={15} aria-hidden />
          <span className="mo-duration-label">{t('Duration')}</span>
          {preview && !preview.error ? (
            <strong className="mo-duration-value">{formatDuration(preview.seconds)}</strong>
          ) : (
            <span className="error-text small">{preview?.error ?? '—'}</span>
          )}
          {crossesMidnight && preview && (
            <span className="badge">{t('Ends next day ({date})', { date: formatLocalDate(preview.endDate) })}</span>
          )}
          <span className="faint small">{t('Times in {tz}', { tz: wsTz })}</span>
        </div>
        <details className="mo-advanced">
          <summary className="small">{t('End date (for meetings crossing midnight or multi-day)')}</summary>
          <div className="field" style={{ marginTop: 8 }}>
            <label htmlFor="mo-end-date">{t('End date (optional)')}</label>
            <input id="mo-end-date" type="date" className="input" value={endDate} min={date} onChange={(e) => setEndDate(e.target.value)} />
            <span className="field-hint">{t('Leave empty to end on the same day, or the next day when the end time is earlier than the start time.')}</span>
          </div>
        </details>
        <div className="mo-form-row">
          <div className="field">
            <label htmlFor="mo-location">{t('Location or meeting link')}</label>
            <input id="mo-location" className="input" value={location} onChange={(e) => setLocation(e.target.value)} placeholder={t('Meeting room, address or https://…')} />
          </div>
          <div className="field">
            <label htmlFor="mo-status">{t('Status')}</label>
            <select id="mo-status" className="select" value={status} onChange={(e) => setStatus(e.target.value as MeetingStatus)}>
              {MEETING_STATUSES.map((s) => (
                <option key={s.id} value={s.id}>{s.label()}</option>
              ))}
            </select>
          </div>
        </div>
        <div className="field">
          <label htmlFor="mo-description">{t('Description / agenda')}</label>
          <textarea id="mo-description" className="input" rows={3} value={description} onChange={(e) => setDescription(e.target.value)} placeholder={t('Purpose, agenda, preparation notes…')} />
        </div>
        <div className="mo-form-row">
          <div className="field">
            <label htmlFor="mo-organizer">{t('Organizer')}</label>
            {isAdmin ? (
              <select id="mo-organizer" className="select" value={organizerId} onChange={(e) => setOrganizerId(e.target.value)}>
                {(people.data ?? []).map((p) => (
                  <option key={p.id} value={p.id}>{p.name}</option>
                ))}
                {organizerId && !(people.data ?? []).some((p) => p.id === organizerId) && <option value={organizerId}>{organizerName}</option>}
              </select>
            ) : (
              <input id="mo-organizer" className="input" value={organizerName} readOnly disabled />
            )}
          </div>
          <div className="field">
            <span className="field-label">{t('Participants ({count})', { count: selectedIds.length + (organizerId && !selectedIds.includes(organizerId) ? 1 : 0) })}</span>
            <input className="input input-sm" value={personSearch} onChange={(e) => setPersonSearch(e.target.value)} placeholder={t('Find people…')} aria-label={t('Find people')} />
          </div>
        </div>
        <div className="mo-pick-list" role="group" aria-label={t('Participants')}>
          {organizerId && (
            <div className="mo-pick-row mo-pick-organizer">
              <input type="checkbox" checked readOnly disabled aria-label={t('Organizer is always a participant')} />
              <Avatar name={organizerName} id={organizerId} size={24} />
              <span className="mo-pick-name">{organizerName}</span>
              <span className="badge">{t('Organizer')}</span>
            </div>
          )}
          {people.isLoading && <Loading />}
          {filteredPeople.filter((p) => p.id !== organizerId).map((p) => {
            const on = selectedIds.includes(p.id)
            return (
              <label key={p.id} className={`mo-pick-row ${on ? 'on' : ''}`}>
                <input type="checkbox" checked={on} onChange={() => togglePerson(p.id)} />
                <Avatar name={p.name} id={p.id} size={24} />
                <span className="mo-pick-name">{p.name}</span>
                {p.email && <span className="faint small mo-pick-email">{p.email}</span>}
                {p.role === 'guest' && <span className="badge">{t('Guest')}</span>}
              </label>
            )
          })}
          {people.data && filteredPeople.length === 0 && <div className="faint small mo-pick-empty">{t('Nobody matches')}</div>}
        </div>
        <span className="field-hint">{t('Only registered people in this workspace can be invited; the same person is never added twice.')}</span>
      </form>
    </Modal>
  )
}

// ---- meetings list page ----

const VIEWS: MeetingView[] = ['all', 'project', 'company', 'upcoming', 'completed', 'cancelled']

export default function Meetings() {
  const me = useMe().data
  const nav = useNavigate()
  const [params, setParams] = useSearchParams()
  const projects = useProjects()
  const people = usePeople()
  const [view, setView] = useState<MeetingView>(() => {
    const v = params.get('view') as MeetingView | null
    return v && VIEWS.includes(v) ? v : 'all'
  })
  const [search, setSearch] = useState('')
  const [participant, setParticipant] = useState('')
  const [from, setFrom] = useState('')
  const [to, setTo] = useState('')
  const [status, setStatus] = useState('')
  const [creating, setCreating] = useState(false)
  const projectFilter = params.get('project') ?? ''
  const debouncedSearch = useDebounced(search.trim())
  const setProjectFilter = (key: string) => {
    const next = new URLSearchParams(params)
    if (key) next.set('project', key)
    else next.delete('project')
    setParams(next, { replace: true })
  }
  const setViewParam = (v: MeetingView) => {
    setView(v)
    const next = new URLSearchParams(params)
    if (v !== 'all') next.set('view', v)
    else next.delete('view')
    setParams(next, { replace: true })
  }
  const query = qs({ view, search: debouncedSearch, project: projectFilter, participant, from, to, status })
  const list = useQuery({
    queryKey: ['meetings', query],
    queryFn: () => api.get<MeetingSummary[]>(`/meetings${query}`),
  })
  const role = me?.user?.role
  const canCreate = !!me?.user && role !== 'guest' && (!!me?.canCreateCompanyMeetings || !!me?.canCreateProjectMeetings)
  const anyFilter = !!search.trim() || !!projectFilter || !!participant || !!from || !!to || !!status || view !== 'all'
  const clearFilters = () => {
    setSearch('')
    setParticipant('')
    setFrom('')
    setTo('')
    setStatus('')
    setView('all')
    const next = new URLSearchParams(params)
    next.delete('project')
    next.delete('view')
    setParams(next, { replace: true })
  }
  const activeProject = (projects.data ?? []).find((p) => p.key.toLowerCase() === projectFilter.toLowerCase())

  return (
    <div className="page mo-page">
      <div className="page-head">
        <h1><NotebookPen size={20} /> {t('Meetings & minutes')}</h1>
        <span className="spacer" />
        {canCreate && (
          <button className="btn btn-primary" onClick={() => setCreating(true)}>
            <Plus size={15} /> {t('New meeting')}
          </button>
        )}
      </div>
      {activeProject && (
        <div className="mo-context">
          <FolderKanban size={14} aria-hidden /> {t('Project meetings for {project}', { project: `${activeProject.key} · ${activeProject.name}` })}
          <button type="button" className="btn btn-sm btn-ghost" onClick={() => setProjectFilter('')}><X size={13} /> {t('Show all projects')}</button>
        </div>
      )}
      <Tabs
        value={view}
        onChange={setViewParam}
        tabs={[
          { id: 'all' as MeetingView, label: t('All meetings') },
          { id: 'project' as MeetingView, label: t('Project') },
          { id: 'company' as MeetingView, label: t('General company') },
          { id: 'upcoming' as MeetingView, label: t('Upcoming') },
          { id: 'completed' as MeetingView, label: t('Completed') },
          { id: 'cancelled' as MeetingView, label: t('Cancelled') },
        ]}
      />
      <div className="mo-filters">
        <div className="mo-search">
          <Search size={15} aria-hidden />
          <input className="input" value={search} onChange={(e) => setSearch(e.target.value)} placeholder={t('Search title, description, location…')} aria-label={t('Search meetings')} />
        </div>
        <label className="mo-filter-field">
          <span className="sr-only">{t('Project')}</span>
          <select className="select" value={projectFilter} onChange={(e) => setProjectFilter(e.target.value)} aria-label={t('Filter by project')}>
            <option value="">{t('All projects')}</option>
            {(projects.data ?? []).map((p) => (
              <option key={p.id} value={p.key}>{p.key} · {p.name}</option>
            ))}
          </select>
        </label>
        <label className="mo-filter-field">
          <span className="sr-only">{t('Participant')}</span>
          <select className="select" value={participant} onChange={(e) => setParticipant(e.target.value)} aria-label={t('Filter by participant')}>
            <option value="">{t('Any participant')}</option>
            {(people.data ?? []).map((p) => (
              <option key={p.id} value={p.id}>{p.name}</option>
            ))}
          </select>
        </label>
        <label className="mo-filter-field mo-filter-date">
          <span className="small faint">{t('From')}</span>
          <input type="date" className="input" value={from} onChange={(e) => setFrom(e.target.value)} aria-label={t('From date')} />
        </label>
        <label className="mo-filter-field mo-filter-date">
          <span className="small faint">{t('To')}</span>
          <input type="date" className="input" value={to} onChange={(e) => setTo(e.target.value)} aria-label={t('To date')} />
        </label>
        <select className="select mo-status-filter" value={status} onChange={(e) => setStatus(e.target.value)} aria-label={t('Filter by status')}>
          <option value="">{t('Any status')}</option>
          {MEETING_STATUSES.map((s) => (
            <option key={s.id} value={s.id}>{s.label()}</option>
          ))}
        </select>
        {anyFilter && (
          <button type="button" className="btn btn-sm btn-ghost" onClick={clearFilters}><X size={14} /> {t('Clear filters')}</button>
        )}
      </div>
      {list.isLoading && <Loading />}
      {list.error && <ErrorBox error={list.error} />}
      {list.data && list.data.length === 0 && (
        <Empty icon={<NotebookPen size={32} />} title={anyFilter ? t('No meetings match these filters') : t('No meetings yet')}>
          {anyFilter
            ? t('Try clearing filters or choosing another view.')
            : canCreate
              ? t('Create a project meeting or a general company meeting, then capture notes, decisions and action items in its notebook.')
              : t('Meetings you organize or are invited to will appear here.')}
        </Empty>
      )}
      {list.data && list.data.length > 0 && (
        <>
          {list.data.length >= 500 && <p className="faint small">{t('Showing the first 500 meetings. Narrow the filters to see others.')}</p>}
          <div className="mo-list">
            {list.data.map((m) => (
              <Link key={m.id} to={`/meetings/${m.id}`} className="mo-card">
                <div className="mo-card-top">
                  <span className={`badge ${m.meetingType === 'project' ? 'badge-accent' : ''}`}>
                    {m.meetingType === 'project' ? <FolderKanban size={12} /> : <Building2 size={12} />} {meetingTypeLabel(m.meetingType)}
                  </span>
                  <span className={statusBadgeClass(m.status)}>{meetingStatusLabel(m.status)}</span>
                  <span className="spacer" />
                  {m.organizer && (
                    <span className="mo-card-organizer">
                      <Avatar name={m.organizer.name} id={m.organizer.id} size={20} /> {m.organizer.name}
                    </span>
                  )}
                </div>
                <h2 className="mo-card-title">{m.title}</h2>
                {m.project && (
                  <div className="mo-card-project faint small"><FolderKanban size={13} aria-hidden /> {m.project.key} · {m.project.name}</div>
                )}
                <div className="mo-card-meta">
                  <span><CalendarDays size={14} aria-hidden /> {formatMeetingWhen(m)}</span>
                  <span><Clock size={14} aria-hidden /> {formatDuration(m.durationSeconds)}</span>
                  {m.location && <span className="mo-card-loc"><MapPin size={14} aria-hidden /> {m.location}</span>}
                </div>
                <div className="mo-card-foot">
                  <span className="mo-card-stat"><Users size={14} aria-hidden /> {t('{count} participants', { count: m.participantCount })}</span>
                  <span className="mo-card-stat"><ListChecks size={14} aria-hidden /> {t('{done} of {total} action items done', { done: m.actionDone, total: m.actionCount })}</span>
                  {m.actionCount > 0 && (
                    <span className="mo-card-progress progress" aria-hidden>
                      <span className="p-done" style={{ width: `${Math.round((m.actionDone / m.actionCount) * 100)}%` }} />
                    </span>
                  )}
                </div>
              </Link>
            ))}
          </div>
        </>
      )}
      {creating && (
        <MeetingEditor
          initialProjectKey={projectFilter || undefined}
          initialType={projectFilter ? 'project' : undefined}
          onClose={() => setCreating(false)}
          onSaved={(created) => {
            if (created?.id) nav(`/meetings/${created.id}`)
          }}
        />
      )}
    </div>
  )
}
