import { t } from '../i18n'
import { TransitionProvider } from './Transition'
import { createContext, useCallback, useContext, useEffect, useState } from 'react'
import { Link, NavLink, Outlet, useLocation, useMatch, useNavigate, useSearchParams } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Search, House, FolderKanban, Plus, Moon, Sun, Shield, Menu, LogOut, UserCog, Bell, ListFilter, Timer, Users, Kanban, ListTodo, Table, ChartGantt, Calendar, ChartColumn,
  Package, BookOpen, Settings, Star, X, ExternalLink, LayoutDashboard, Briefcase, Megaphone, TriangleAlert, Building2, NotebookPen, ChevronDown, Check,
} from 'lucide-react'
import { Boxes, FlaskConical } from 'lucide-react'
import { api, ago, type Announcement, type Notification, type SavedView } from '../api'
import { ActiveOrgProvider, Avatar, BotAvatar, Logo, Popover, useActiveOrg, useCustomers, useFeature, useMe, useProject, useProjects, useHotkeys, useToast } from '../ui'
import { ProjectIcon } from '../icons'
import CreateIssue, { type CreateDefaults } from './CreateIssue'
import CommandPalette from './CommandPalette'
import IssueView from './IssueView'
import SidebarResizeHandle from './SidebarResizeHandle'
import { TimerChip } from './Timer'
import { applySidebarAppearance } from '../sidebarAppearance'

const CreateCtx = createContext<(d?: CreateDefaults) => void>(() => {})
/** Opens the "create issue" dialog with defaults (project, status, sprint, …). */
export const useCreateIssue = () => useContext(CreateCtx)

/** Opens an issue in the side panel (keeps the page underneath). */
export function useOpenIssue() {
  const [params, setParams] = useSearchParams()
  return useCallback(
    (key: string | null) => {
      const p = new URLSearchParams(params)
      if (key) p.set('issue', key)
      else p.delete('issue')
      setParams(p, { replace: false })
    },
    [params, setParams],
  )
}

export function toggleTheme() {
  const cur = document.documentElement.dataset.theme
  const isDark = cur !== 'light' && cur !== 'contrast'
  const next = isDark ? 'light' : 'dark'
  document.documentElement.dataset.theme = next
  try {
    localStorage.setItem('tc-theme', next)
  } catch {
    /* ignore */
  }
}

export default function Layout() {
  const me = useMe()
  const user = me.data?.user
  const qc = useQueryClient()
  const loc = useLocation()
  const [params] = useSearchParams()
  const openIssue = useOpenIssue()
  const [palette, setPalette] = useState(false)
  const [create, setCreate] = useState<CreateDefaults | null>(null)
  const [mobileOpen, setMobileOpen] = useState(false)
  const projectMatch = useMatch('/projects/:key/*')
  const projectKey = projectMatch?.params.key
  const project = useProject(projectKey)
  const projects = useProjects()
  const views = useQuery({ queryKey: ['views'], queryFn: () => api.get<SavedView[]>('/views') })
  const issueKey = params.get('issue')

  useEffect(() => setMobileOpen(false), [loc.pathname])
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setPalette(true)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])
  useHotkeys(
    {
      c: () => setCreate({ projectKey: project.data?.key }),
      '/': () => setPalette(true),
    },
    [project.data?.key],
  )
  const sidebarPrefKey = JSON.stringify(me.data?.preferences?.sidebarAppearance ?? null)
  useEffect(() => {
    applySidebarAppearance(me.data?.preferences?.sidebarAppearance)
  }, [sidebarPrefKey]) // eslint-disable-line react-hooks/exhaustive-deps

  const startCreate = useCallback((d?: CreateDefaults) => setCreate({ projectKey: project.data?.key, ...d }), [project.data?.key])
  const logout = async () => {
    await api.post('/auth/logout')
    applySidebarAppearance(null)
    qc.clear()
    location.href = '/login'
  }
  const isAdmin = user?.role === 'owner' || user?.role === 'admin'
  const timeTracking = useFeature('timeTracking')
  const portal = useFeature('portal')
  const assetsOn = useFeature('assets')
  const testsOn = useFeature('tests')
  const starred = (projects.data ?? []).filter((p) => p.starred && !p.archivedAt)
  const p = project.data
  const pk = p?.key ?? projectKey?.toUpperCase()

  const [theme, setTheme] = useState<'light' | 'dark'>(() => {
    const cur = document.documentElement.dataset.theme
    return cur === 'light' || cur === 'contrast' ? 'light' : 'dark'
  })
  useEffect(() => {
    const obs = new MutationObserver(() => {
      const cur = document.documentElement.dataset.theme
      setTheme(cur === 'light' || cur === 'contrast' ? 'light' : 'dark')
    })
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
    return () => obs.disconnect()
  }, [])
  const onToggleTheme = () => {
    toggleTheme()
    const cur = document.documentElement.dataset.theme
    setTheme(cur === 'dark' ? 'dark' : 'light')
  }

  return (
    <ActiveOrgProvider>
    <CreateCtx.Provider value={startCreate}>
     <TransitionProvider>
      <div className={`shell ${mobileOpen ? 'sidebar-open' : ''}`}>
        <header className="topbar">
          <div className="topbar-left">
            <button className="icon-btn mobile-only topbar-icon-btn" onClick={() => setMobileOpen((o) => !o)} aria-label={t('Menu')}>
              <Menu size={18} />
            </button>
            <Link to="/" className="logo-link" aria-label="PMS">
              <Logo name="PMS" />
            </Link>
          </div>

          <div className="search-wrapper">
            <button type="button" className="search-trigger" onClick={() => setPalette(true)}>
              <Search size={15} aria-hidden />
              <span className="search-label">{t('Search issues, projects, actions…')}</span>
              <span className="spacer" />
              <span className="kbd">Ctrl K</span>
            </button>
          </div>

          <OrgSwitcher
            canCreate={user?.role !== 'guest'}
            workspaceName={me.data?.workspace?.name ?? ''}
            workspaceLogo={me.data?.workspace?.logo ?? null}
          />

          <div className="topbar-actions">
            <button type="button" className="btn btn-primary create-btn" onClick={() => startCreate()} title={t('Create issue (C)')}>
              <Plus size={16} aria-hidden />
              <span className="create-label">{t('Create')}</span>
            </button>
            <TimerChip />
            <Notifications />
            <button
              type="button"
              className="icon-btn topbar-icon-btn theme-btn"
              onClick={onToggleTheme}
              title={theme === 'dark' ? t('Switch to light mode') : t('Switch to dark mode')}
              aria-label={t('Toggle dark mode')}
            >
              {theme === 'dark' ? <Sun size={17} aria-hidden /> : <Moon size={17} aria-hidden />}
            </button>
            {user && <UserMenu name={user.name} id={user.id} email={user.email} isAdmin={isAdmin} onLogout={logout} />}
          </div>
        </header>

        {mobileOpen && <div className="sidebar-backdrop" onClick={() => setMobileOpen(false)} aria-hidden />}

        <aside className="sidebar" id="navigation-sidebar">
          {projectKey ? (
            <>
              <Link to="/projects" className="nav-item faint" style={{ fontSize: 12.5, height: 26 }}>← {t('All projects')}</Link>
              <div className="project-switch">
                <ProjectIcon icon={p?.icon} color={p?.color ?? 'var(--border-strong)'} size={30} />
                <div style={{ minWidth: 0 }}>
                  <div className="sw-name">{p?.name ?? projectKey.toUpperCase()}</div>
                  <div className="sw-kind">{p ? `${p.kind === 'scrum' ? t('Scrum project') : p.kind === 'kanban' ? t('Kanban project') : t('Tracker')} · ${p.key}` : '\u00a0'}</div>
                </div>
              </div>
              {(!p || p.kind === 'scrum') && <ProjectLink to={`/projects/${pk}/backlog`} icon={<ListTodo size={16} />} label={t('Backlog')} />}
              <ProjectLink to={`/projects/${pk}/board`} icon={<Kanban size={16} />} label={p && p.kind !== 'scrum' ? t('Board') : t('Active sprint')} />
              <ProjectLink to={`/projects/${pk}/list`} icon={<Table size={16} />} label={t('List')} />
              {p?.settings.sla && <ProjectLink to={`/projects/${pk}/queue`} icon={<Timer size={16} />} label={t('Queue')} />}
              <ProjectLink to={`/projects/${pk}/timeline`} icon={<ChartGantt size={16} />} label={t('Timeline')} />
              <ProjectLink to={`/projects/${pk}/calendar`} icon={<Calendar size={16} />} label={t('Calendar')} />
              <ProjectLink to={`/projects/${pk}/reports`} icon={<ChartColumn size={16} />} label={t('Reports')} />
              <ProjectLink to={`/projects/${pk}/releases`} icon={<Package size={16} />} label={t('Releases')} />
              {testsOn && <ProjectLink to={`/projects/${pk}/tests`} icon={<FlaskConical size={16} />} label={t('Tests')} />}
              {me.data?.wikicraft?.url && <ProjectLink to={`/projects/${pk}/docs`} icon={<BookOpen size={16} />} label={t('Docs')} />}
              {p?.role === 'admin' && <ProjectLink to={`/projects/${pk}/settings`} icon={<Settings size={16} />} label={t('Project settings')} />}
            </>
          ) : (
            <>
              <NavLink to="/" end className="nav-item"><House size={16} /> <span className="nav-label">{t('My work')}</span></NavLink>
              <NavLink to="/projects" className="nav-item"><FolderKanban size={16} /> <span className="nav-label">{t('Projects')}</span></NavLink>
              <NavLink to="/search" className="nav-item"><ListFilter size={16} /> <span className="nav-label">{t('Filters')}</span></NavLink>
              <NavLink to="/dashboards" className="nav-item"><LayoutDashboard size={16} /> <span className="nav-label">{t('Dashboards')}</span></NavLink>
              <NavLink to="/portfolio" className="nav-item"><Briefcase size={16} /> <span className="nav-label">{t('Portfolio')}</span></NavLink>
              {timeTracking && <NavLink to="/timesheet" className="nav-item"><Timer size={16} /> <span className="nav-label">{t('Timesheet')}</span></NavLink>}
              <NavLink to="/meetings" className="nav-item"><NotebookPen size={16} /> <span className="nav-label">MoM</span></NavLink>
              <NavLink to="/people" className="nav-item"><Users size={16} /> <span className="nav-label">{t('People & teams')}</span></NavLink>
              {assetsOn && user?.role !== 'guest' && <NavLink to="/assets" className="nav-item"><Boxes size={16} /> <span className="nav-label">{t('Assets')}</span></NavLink>}
              {(portal || timeTracking) && user?.role !== 'guest' && <NavLink to="/organizations" className="nav-item"><Building2 size={16} /> <span className="nav-label">{t('Organizations')}</span></NavLink>}
              {isAdmin && <NavLink to="/admin" className="nav-item"><Shield size={16} /> <span className="nav-label">{t('Administration')}</span></NavLink>}
            </>
          )}
          {starred.length > 0 && (
            <>
              <div className="sidebar-section">{t('Starred projects')}</div>
              {starred.map((sp) => (
                <NavLink key={sp.id} to={`/projects/${sp.key}`} className={() => `nav-item ${sp.key === p?.key ? 'active' : ''}`}>
                  <ProjectIcon icon={sp.icon} color={sp.color} size={18} />
                  <span className="nav-label">{sp.name}</span>
                  {!!sp.openCount && <span className="nav-count">{sp.openCount}</span>}
                </NavLink>
              ))}
            </>
          )}
          {(views.data ?? []).some((v) => v.starred) && (
            <>
              <div className="sidebar-section">{t('Saved filters')}</div>
              {(views.data ?? []).filter((v) => v.starred).map((v) => (
                <NavLink key={v.id} to={`/search?view=${v.id}`} className={() => `nav-item ${params.get('view') === v.id ? 'active' : ''}`}>
                  <Star size={14} /> <span className="nav-label">{v.name}</span>
                </NavLink>
              ))}
            </>
          )}
        </aside>
        <SidebarResizeHandle />

        <main className="main" id="main">
          <AnnouncementBar announcement={me.data?.workspace?.announcement} />
          <Outlet />
        </main>

        {issueKey && (
          <>
            <div className="issue-panel-backdrop" onClick={() => openIssue(null)} />
            <IssuePanel issueKey={issueKey} onClose={() => openIssue(null)} onOpen={(k) => openIssue(k)} />
          </>
        )}
        {palette && <CommandPalette onClose={() => setPalette(false)} onCreate={() => { setPalette(false); startCreate() }} />}
        {create && <CreateIssue defaults={create} onClose={() => setCreate(null)} />}
      </div>
     </TransitionProvider>
    </CreateCtx.Provider>
    </ActiveOrgProvider>
  )
}

function OrgBadgeIcon({ logo }: { logo?: string | null }) {
  const [broken, setBroken] = useState<string | null>(null)
  if (logo && broken !== logo) {
    return <img className="org-switcher-logo" src={logo} alt="" onError={() => setBroken(logo)} />
  }
  return <Building2 size={15} aria-hidden />
}

function OrgSwitcher({
  canCreate,
  workspaceName,
  workspaceLogo,
}: {
  canCreate: boolean
  workspaceName: string
  workspaceLogo: string | null
}) {
  const { orgId, setOrgId } = useActiveOrg()
  const orgs = useCustomers()
  const qc = useQueryClient()
  const toast = useToast()
  const [el, setEl] = useState<HTMLButtonElement | null>(null)
  const [open, setOpen] = useState(false)
  const [q, setQ] = useState('')
  const [newName, setNewName] = useState('')
  const [creating, setCreating] = useState(false)
  const list = (orgs.data ?? []).filter((o) => !o.archived)
  const active = list.find((o) => o.id === orgId) ?? null
  useEffect(() => {
    if (orgs.data && orgId && !list.some((o) => o.id === orgId)) {
      setOrgId(null)
    }
  }, [orgs.data, orgId, list, setOrgId])
  const needle = q.trim().toLowerCase()
  const filtered = list.filter((o) => !needle || o.name.toLowerCase().includes(needle))
  const close = useCallback(() => {
    setOpen(false)
    setQ('')
  }, [])
  const createOrg = async () => {
    const name = newName.trim()
    if (!name) return
    setCreating(true)
    try {
      const created = await api.post<{ id: string; name: string }>('/organizations', { name })
      await qc.invalidateQueries({ queryKey: ['organizations'] })
      setOrgId(created.id)
      setNewName('')
      toast(`Organization "${created.name}" created`)
      close()
    } catch (e) {
      toast((e as Error).message)
    } finally {
      setCreating(false)
    }
  }

  // Zero or one organization: display the actual organization name directly without an unnecessary dropdown
  if (list.length === 0) {
    if (!workspaceName) return null
    return (
      <div className="org-switcher-btn org-switcher-static" title={`Organization: ${workspaceName}`}>
        <OrgBadgeIcon logo={workspaceLogo} />
        <span className="sr-only">Organization: </span>
        <span className="org-switcher-name">{workspaceName}</span>
      </div>
    )
  }

  if (list.length === 1) {
    const only = list[0]
    return (
      <div className="org-switcher-btn org-switcher-static" title={`Organization: ${only.name}`}>
        <OrgBadgeIcon logo={only.logo ?? null} />
        <span className="sr-only">Organization: </span>
        <span className="org-switcher-name">{only.name}</span>
      </div>
    )
  }

  const displayName = active ? active.name : (workspaceName || list[0].name)
  const displayLogo = active ? (active.logo ?? null) : workspaceLogo

  return (
    <>
      <button
        ref={setEl}
        type="button"
        className="org-switcher-btn"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        title={`Organization: ${displayName}`}
      >
        <OrgBadgeIcon logo={displayLogo} />
        <span className="sr-only">Organization: </span>
        <span className="org-switcher-name">{displayName}</span>
        <ChevronDown size={14} aria-hidden />
      </button>
      {open && (
        <Popover anchor={el} onClose={close} align="end" width={280}>
          <div className="org-switcher-panel">
            <input
              className="input org-switcher-search"
              placeholder="Search organizations…"
              value={q}
              onChange={(e) => setQ(e.target.value)}
              autoFocus
              aria-label="Search organizations"
            />
            <div className="org-switcher-list" role="listbox" aria-label="Organizations">
              {filtered.map((o) => {
                const selected = orgId === o.id
                return (
                  <button
                    key={o.id}
                    type="button"
                    role="option"
                    aria-selected={selected}
                    className={`org-switcher-item ${selected ? 'active' : ''}`}
                    onClick={() => { setOrgId(selected ? null : o.id); close() }}
                  >
                    <OrgBadgeIcon logo={o.logo ?? null} />
                    <span style={{ flex: 1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{o.name}</span>
                    {selected && <Check size={14} />}
                  </button>
                )
              })}
              {filtered.length === 0 && <div className="menu-empty">No matching organizations</div>}
            </div>
            {canCreate && (
              <div className="org-switcher-create">
                <input
                  className="input org-switcher-search"
                  placeholder="New organization…"
                  value={newName}
                  onChange={(e) => setNewName(e.target.value)}
                  onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); createOrg() } }}
                />
                <button type="button" className="btn btn-primary btn-sm" disabled={creating || !newName.trim()} onClick={createOrg}>
                  Add
                </button>
              </div>
            )}
          </div>
        </Popover>
      )}
    </>
  )
}

function ProjectLink({ to, icon, label }: { to: string; icon: React.ReactNode; label: string }) {
  return (
    <NavLink to={to} className="nav-item">
      {icon} <span className="nav-label">{label}</span>
    </NavLink>
  )
}

function IssuePanel({ issueKey, onClose, onOpen }: { issueKey: string; onClose: () => void; onOpen: (k: string) => void }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || document.querySelector('.modal-backdrop, .popover, .suggest-pop')) return
      const el = e.target as HTMLElement
      if (el?.closest('[contenteditable="true"], input, textarea')) return
      onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])
  return (
    <section className="issue-panel" aria-label={issueKey}>
      <div className="issue-panel-head">
        <span className="issue-key">{issueKey}</span>
        <span className="spacer" />
        <Link to={`/issues/${issueKey}`} className="icon-btn" title={t('Open as page')} aria-label={t('Open as page')}><ExternalLink size={15} /></Link>
        <button className="icon-btn" onClick={onClose} aria-label={t('Close')}><X size={16} /></button>
      </div>
      <IssueView key={issueKey} issueKey={issueKey} onOpen={onOpen} inPanel />
    </section>
  )
}

function UserMenu({ name, id, email, isAdmin, onLogout }: { name: string; id: string; email: string | null; isAdmin: boolean; onLogout: () => void }) {
  const [el, setEl] = useState<HTMLButtonElement | null>(null)
  const [open, setOpen] = useState(false)
  const nav = useNavigate()
  const timeTracking = useFeature('timeTracking')
  const close = useCallback(() => setOpen(false), [])
  return (
    <>
      <button ref={setEl} className="icon-btn topbar-icon-btn topbar-avatar-btn" onClick={() => setOpen((o) => !o)} aria-label={t('Account')}>
        <Avatar name={name} id={id} size={32} />
      </button>
      {open && (
        <Popover anchor={el} onClose={close} align="end" width={240}>
          <div style={{ padding: '6px 8px 8px' }}>
            <div style={{ fontWeight: 600 }}>{name}</div>
            <div className="faint small">{email}</div>
          </div>
          <div className="divider" />
          <button className="menu-item" onClick={() => { close(); nav('/settings') }}><UserCog size={15} /> {t('Profile & settings')}</button>
          {timeTracking && <button className="menu-item" onClick={() => { close(); nav('/timesheet') }}><Timer size={15} /> {t('My timesheet')}</button>}
          {isAdmin && <button className="menu-item" onClick={() => { close(); nav('/admin') }}><Shield size={15} /> {t('Administration')}</button>}
          <button className="menu-item" onClick={onLogout}><LogOut size={15} /> {t('Log out')}</button>
        </Popover>
      )}
    </>
  )
}

function Notifications() {
  const [el, setEl] = useState<HTMLButtonElement | null>(null)
  const [open, setOpen] = useState(false)
  const qc = useQueryClient()
  const nav = useNavigate()
  const openIssue = useOpenIssue()
  const n = useQuery({ queryKey: ['notifications'], queryFn: () => api.get<{ unread: number; items: Notification[] }>('/notifications'), refetchInterval: 120_000 })
  const close = useCallback(() => setOpen(false), [])
  const text = (x: Notification) => {
    const who = x.actor?.name ?? x.data?.by ?? t('Automation')
    switch (x.kind) {
      case 'assigned':
        return t('{who} assigned you', { who })
      case 'mentioned':
        return t('{who} mentioned you', { who })
      case 'commented':
        return t('{who} commented', { who })
      case 'status':
        return t('{who} moved it to {to}', { who, to: x.data.to ?? '' })
      case 'meeting_invited':
        return `${who} invited you to a meeting`
      case 'meeting_updated':
        return `${who} updated a meeting`
      case 'meeting_tagged':
        return `${who} tagged you on MoM`
      case 'mom_contribution':
        return `${who} added a MoM contribution`
      case 'automation':
        return x.data.message || t('A rule needs your attention')
      case 'sla':
        if (x.data.for) return t('Goal missed for {name}, who is away: you substitute', { name: x.data.for })
        return x.data.goal === 'response' ? t('First-response goal missed') : t('Resolution goal missed')
      case 'substitute':
        return t('{who} assigned {name}, who is away: you substitute', { who, name: x.data.for ?? '' })
      case 'approval':
        return x.data.for ? t('Your approval is needed, in place of {name}', { name: x.data.for }) : t('Your approval is needed ({step})', { step: x.data.step ?? '' })
      case 'approvalResult':
        return x.data.result === 'approved' ? t('The approval you asked for was given') : t('The approval you asked for was rejected')
      case 'timer':
        return x.data.stopped ? t('Your timer stopped after 24 hours: the time waits as a draft') : t('Your timer has been running for {hours} hours', { hours: x.data.hours ?? '' })
      default:
        return who
    }
  }
  const unread = n.data?.unread ?? 0
  return (
    <>
      <button ref={setEl} className="icon-btn topbar-icon-btn" style={{ position: 'relative' }} onClick={() => setOpen((o) => !o)} aria-label={unread ? t('Notifications: {n} unread', { n: unread > 99 ? '99+' : unread }) : t('Notifications')} title={t('Notifications')}>
        <Bell size={17} />
        {unread > 0 && <span className="notif-dot" data-count={unread > 99 ? '99+' : unread} aria-hidden />}
      </button>
      {open && (
        <Popover anchor={el} onClose={close} align="end" width={380}>
          <div className="row" style={{ padding: '6px 8px' }}>
            <strong>{t('Notifications')}</strong>
            <span className="spacer" />
            {unread > 0 && (
              <button className="btn btn-ghost btn-sm" onClick={async () => { await api.post('/notifications/read', { all: true }); qc.invalidateQueries({ queryKey: ['notifications'] }) }}>{t('Mark all read')}</button>
            )}
          </div>
          <div className="divider" />
          {(n.data?.items ?? []).length === 0 && <div className="menu-empty" style={{ padding: 20, textAlign: 'center' }}>{t('Nothing new. Assignments, mentions and changes to issues you watch show up here.')}</div>}
          {(n.data?.items ?? []).slice(0, 40).map((x) => (
            <button
              key={x.id}
              className="menu-item"
              style={{ alignItems: 'flex-start', opacity: x.read ? 0.7 : 1 }}
              onClick={async () => {
                close()
                if (!x.read) {
                  await api.post('/notifications/read', { ids: [x.id] })
                  qc.invalidateQueries({ queryKey: ['notifications'] })
                }
                if (x.data.meetingId) {
                  nav(x.data.url || `/meetings/${x.data.meetingId}`)
                } else if (x.data.key) {
                  openIssue(x.data.key)
                }
              }}
            >
              {x.actor ? <Avatar name={x.actor.name} id={x.actor.id} size={26} /> : <BotAvatar size={26} />}
              <span style={{ flex: 1, minWidth: 0 }}>
                <div style={{ fontWeight: x.read ? 400 : 600 }}>{text(x)}</div>
                <div className="small" style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                  {x.data.key && <span className="issue-key">{x.data.key} </span>}{x.data.title}
                </div>
                {x.data.meetingId && (
                  <div className="mi-desc">
                    {[x.data.date, x.data.startTime && x.data.endTime ? `${x.data.startTime}–${x.data.endTime}` : null, x.data.roomNumber ? `Room ${x.data.roomNumber}` : null, x.data.organization].filter(Boolean).join(' · ')}
                  </div>
                )}
                {(x.data.excerpt || (x.data.meetingId && x.data.message)) && (
                  <div className="mi-desc" style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                    {x.data.excerpt ?? x.data.message}
                  </div>
                )}
                <div className="mi-desc">{ago(x.createdAt)}</div>
              </span>
              {!x.read && <span className="dot" style={{ background: 'var(--accent)', marginTop: 8 }} />}
            </button>
          ))}
        </Popover>
      )}
    </>
  )
}

const DISMISSED = 'tc-announcement-closed'

/** The workspace's announcement, until it's over or this person closes it. */
function AnnouncementBar({ announcement: a }: { announcement?: Announcement | null }) {
  const [closed, setClosed] = useState<string | null>(() => {
    try {
      return localStorage.getItem(DISMISSED)
    } catch {
      return null
    }
  })
  if (!a || closed === a.id) return null
  const close = () => {
    setClosed(a.id)
    try {
      localStorage.setItem(DISMISSED, a.id)
    } catch { /* closed for this visit */ }
  }
  return (
    <div className={`announcement announcement-${a.tone}`} role="region" aria-label={t('Announcement')}>
      {a.tone === 'warning' ? <TriangleAlert size={16} aria-hidden /> : <Megaphone size={16} aria-hidden />}
      <p>{a.text}</p>
      <button className="icon-btn" onClick={close} aria-label={t('Close the announcement')} title={t('Close')}><X size={15} /></button>
    </div>
  )
}
