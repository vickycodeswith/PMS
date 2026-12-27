import { t } from '../i18n'
import { useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Check, Copy, ExternalLink, Mail, Users } from 'lucide-react'
import { api, gmailComposeUrl, validateStrongPassword, type InvitationContent } from '../api'
import { Modal, PasswordInput, useSetup, useToast } from '../ui'
import { CopyField, copyText } from '../pages/Settings'
import { useSignInOptions } from './Sso'
import './AddPerson.css'

const ROLES: { id: 'admin' | 'member' | 'guest'; label: () => string; desc: () => string }[] = [
  { id: 'admin', label: () => t('Admin'), desc: () => t('Admin of every project; manages people, teams and workspace settings.') },
  { id: 'member', label: () => t('Member'), desc: () => t('Works in projects open to the workspace and the ones they’re added to.') },
  { id: 'guest', label: () => t('Guest'), desc: () => t('Sees only projects they’re added to, and no e-mail addresses.') },
]

interface TeamOption {
  id: string
  name: string
  color: string | null
  memberIds: string[]
}

interface CreatedResponse {
  id: string
  inviteUrl?: string | null
  emailed?: boolean
  invitation?: InvitationContent | null
}

function fallbackInvitation(to: string, name: string, workspace: string, role: string, url: string): InvitationContent {
  const roleLabel = role === 'admin' ? t('Admin') : role === 'guest' ? t('Guest') : t('Member')
  const subject = t('You’re invited to join {workspace} on TaskCraft', { workspace })
  const body = [
    t('Hi {name},', { name }),
    '',
    t('You have been invited to join the {workspace} workspace on TaskCraft as {role}.', { workspace, role: roleLabel }),
    '',
    t('Use this link to accept the invitation and choose your password:'),
    url,
    '',
    t('This link works once and expires in 7 days.'),
    '',
    t('Joining instructions:'),
    t('1. Open the invitation link above.'),
    t('2. Choose a strong password and confirm it.'),
    t('3. Sign in with your e-mail address and password.'),
    '',
    t('If you weren’t expecting this invitation, you can ignore this e-mail.'),
  ].join('\n')
  return { to, subject, body, url, role, expiresAt: null }
}

/** Complete invitation content plus manual Gmail compose (never auto-sent). */
export function InvitationResult({
  name,
  email,
  url,
  invitation,
  emailedTo,
  workspace = 'TaskCraft',
}: {
  name: string
  email: string
  url: string
  invitation?: InvitationContent | null
  emailedTo?: string | null
  workspace?: string
}) {
  const toast = useToast()
  const content = invitation ?? fallbackInvitation(email, name, workspace, 'member', url)
  const gmail = gmailComposeUrl(content)
  const [copied, setCopied] = useState(false)
  const fullText = `${t('To')}: ${content.to}\n${t('Subject')}: ${content.subject}\n\n${content.body}`
  return (
    <div className="adm-link inv-result">
      <p>
        {emailedTo
          ? t('This invitation was e-mailed to {email}. You can also send it yourself with Gmail or share the link.', { email: emailedTo })
          : t('Nothing has been sent automatically. Send the invitation from your own Gmail (opens in a new tab) or copy the link and share it with {name}.', { name })}
      </p>
      <div className="inv-actions">
        <a className="btn btn-primary" href={gmail} target="_blank" rel="noopener noreferrer">
          <Mail size={15} /> {t('Open Gmail compose')} <ExternalLink size={13} />
        </a>
        <button
          type="button"
          className="btn"
          onClick={() => {
            navigator.clipboard?.writeText(content.url).then(
              () => toast(t('Invitation link copied')),
              () => undefined,
            )
          }}
        >
          <Copy size={15} /> {t('Copy link')}
        </button>
        <button
          type="button"
          className="btn"
          onClick={() => {
            copyText(fullText).then((ok) => {
              if (ok) {
                setCopied(true)
                toast(t('E-mail text copied'))
              }
            })
          }}
        >
          {copied ? <Check size={15} /> : <Copy size={15} />} {copied ? t('Copied') : t('Copy e-mail text')}
        </button>
      </div>
      <p className="faint small" style={{ margin: 0 }}>
        {t('The Gmail button opens a pre-filled draft in Gmail in a new tab. Review it and click Send in Gmail to deliver it.')}
      </p>
      <CopyField value={url} label={t('Invitation link')} />
      <details className="inv-preview">
        <summary className="small">{t('Preview invitation e-mail')}</summary>
        <dl className="inv-meta">
          <dt>{t('To')}</dt>
          <dd>{content.to}</dd>
          <dt>{t('Subject')}</dt>
          <dd>{content.subject}</dd>
          <dt>{t('Role')}</dt>
          <dd>{content.role}</dd>
        </dl>
        <pre className="inv-body">{content.body}</pre>
      </details>
      <p className="faint small">{t('The secure link works once and expires in 7 days. Creating a new invitation replaces it.')}</p>
    </div>
  )
}

/** Admin-created password / reset / verification links. */
export function LinkResult({
  name,
  url,
  invite,
  verify,
  emailedTo,
  invitation,
  role = 'member',
  email,
}: {
  name: string
  url: string
  invite?: boolean
  verify?: boolean
  emailedTo?: string | null
  invitation?: InvitationContent | null
  role?: string
  email?: string | null
}) {
  const setup = useSetup()
  const workspace = setup.data?.branding?.name ?? 'TaskCraft'
  if (invite) {
    return (
      <InvitationResult
        name={name}
        email={email ?? invitation?.to ?? ''}
        url={url}
        invitation={invitation ? { ...invitation, role: invitation.role ?? role } : undefined}
        emailedTo={emailedTo}
        workspace={workspace}
      />
    )
  }
  return (
    <div className="adm-link">
      <p>
        {emailedTo
          ? t('We e-mailed this link to {email}. You can also pass it on yourself: it lets {name} choose a new password and signs them out elsewhere.', { name, email: emailedTo })
          : verify
            ? t('Send this verification link to {name} yourself. Opening it activates the account so they can log in with their password.', { name })
            : t('TaskCraft doesn’t send e-mail. Send this link to {name} yourself: it lets them choose a new password and signs them out elsewhere.', { name })}
      </p>
      <CopyField value={url} label={verify ? t('Verification link') : t('Password-reset link')} />
      <p className="faint small">
        {verify ? t('The link works once and expires in 24 hours.') : t('The link works once and expires in 7 days. Creating a new one replaces it.')}
      </p>
    </div>
  )
}

/** Add a person from Administration → Users or People & teams. */
export function AddPerson({ onClose, onCreated }: { onClose: () => void; onCreated: () => void }) {
  const toast = useToast()
  const setup = useSetup()
  const passwords = useSignInOptions().data?.passwordLogin !== false
  const teams = useQuery({ queryKey: ['teams'], queryFn: () => api.get<TeamOption[]>('/teams'), staleTime: 60_000 })
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [role, setRole] = useState<'admin' | 'member' | 'guest'>('member')
  const [teamIds, setTeamIds] = useState<string[]>([])
  const [mode, setMode] = useState<'invite' | 'password'>(passwords ? 'invite' : 'invite')
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const [result, setResult] = useState<{ name: string; email: string; url: string; invitation?: InvitationContent | null; emailed: boolean } | null>(null)
  const weak = password ? validateStrongPassword(password) : null
  const mismatch = confirm.length > 0 && password !== confirm
  const mail = !!setup.data?.mail
  const toggleTeam = (id: string) => setTeamIds((ids) => (ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id]))
  const submit = async (e?: FormEvent) => {
    e?.preventDefault()
    if (!name.trim() || !email.trim()) return setErr(t('Full name and e-mail address are required.'))
    if (mode === 'password') {
      if (!passwords) return setErr(t('Password sign-in is turned off for this workspace.'))
      const problem = validateStrongPassword(password)
      if (problem) return setErr(t(problem))
      if (password !== confirm) return setErr(t('The passwords don’t match.'))
    }
    setBusy(true)
    setErr('')
    try {
      const body: Record<string, unknown> = {
        name: name.trim(),
        email: email.trim(),
        role,
        teamIds,
        // Manual Gmail invitation workflow: never auto-send SMTP from this form
        sendEmail: false,
      }
      if (mode === 'password') {
        body.password = password
        body.confirmPassword = confirm
      }
      const r = await api.post<CreatedResponse>('/users', body)
      onCreated()
      if (mode === 'invite') {
        const url = r.inviteUrl ?? r.invitation?.url ?? ''
        if (!url) {
          toast(t('Invitation created'))
          onClose()
          return
        }
        setResult({ name: name.trim(), email: email.trim(), url, invitation: r.invitation, emailed: !!r.emailed })
      } else {
        toast(t('{name} can sign in now with their e-mail and password. They’ll choose a new password at first sign-in.', { name: name.trim() }))
        onClose()
      }
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  if (result) {
    return (
      <Modal
        title={t('Invitation ready: {name}', { name: result.name })}
        onClose={onClose}
        width={640}
        footer={<button className="btn btn-primary" onClick={onClose}>{t('Done [[close]]')}</button>}
      >
        <InvitationResult
          name={result.name}
          email={result.email}
          url={result.url}
          invitation={result.invitation}
          emailedTo={result.emailed ? result.email : null}
          workspace={setup.data?.branding?.name ?? 'TaskCraft'}
        />
      </Modal>
    )
  }
  return (
    <Modal
      title={t('Add person')}
      onClose={onClose}
      width={620}
      footer={
        <>
          {err && <span className="error-text adm-foot-msg" role="alert">{err}</span>}
          <button className="btn" type="button" onClick={onClose}>{t('Cancel')}</button>
          <button
            className="btn btn-primary"
            type="submit"
            form="add-person-form"
            disabled={busy || !name.trim() || !email.trim() || (mode === 'password' && (!password || !confirm || !!weak || mismatch))}
          >
            {mode === 'invite' ? t('Create invitation') : t('Create account')}
          </button>
        </>
      }
    >
      <form id="add-person-form" onSubmit={submit}>
        <div className="adm-grid2">
          <div className="field">
            <label htmlFor="adm-new-name">{t('Full name')}</label>
            <input id="adm-new-name" className="input" autoFocus value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" required />
          </div>
          <div className="field">
            <label htmlFor="adm-new-email">{t('E-mail address')}</label>
            <input id="adm-new-email" type="email" className="input" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="off" required />
          </div>
        </div>
        <div className="field">
          <span className="field-label" id="adm-new-role">{t('Role')}</span>
          <div className="adm-roles" role="radiogroup" aria-labelledby="adm-new-role">
            {ROLES.map((r) => (
              <button key={r.id} type="button" role="radio" aria-checked={role === r.id} className={`template ${role === r.id ? 'on' : ''}`} onClick={() => setRole(r.id)}>
                <strong>{r.label()}</strong>
                <span className="faint small">{r.desc()}</span>
              </button>
            ))}
          </div>
        </div>
        <div className="field">
          <span className="field-label" id="adm-new-teams">{t('Team (optional)')}</span>
          <div className="adm-team-pick" role="group" aria-labelledby="adm-new-teams">
            {(teams.data ?? []).length === 0 && <span className="faint small">{t('No teams yet. You can assign teams later in People & teams.')}</span>}
            {(teams.data ?? []).map((tm) => (
              <label key={tm.id} className={`adm-team-opt ${teamIds.includes(tm.id) ? 'on' : ''}`}>
                <input type="checkbox" checked={teamIds.includes(tm.id)} onChange={() => toggleTeam(tm.id)} />
                <span className="dot" style={{ background: tm.color ?? 'var(--text-faint)' }} />
                {tm.name}
              </label>
            ))}
          </div>
          <span className="field-hint">{t('Team members get access to projects shared with the team.')}</span>
        </div>
        <div className="field">
          <span className="field-label">{t('How should they join?')}</span>
          <div className="inv-methods" role="radiogroup" aria-label={t('Invitation method')}>
            <button type="button" role="radio" aria-checked={mode === 'invite'} className={`inv-method ${mode === 'invite' ? 'on' : ''}`} onClick={() => setMode('invite')}>
              <strong><Mail size={14} /> {t('Invitation link (send from Gmail)')}</strong>
              <span className="faint small">{t('Creates a secure, single-use link that expires in 7 days. Copy it or open a pre-filled Gmail draft in a new tab and send it yourself. Nothing is sent automatically.')}</span>
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={mode === 'password'}
              className={`inv-method ${mode === 'password' ? 'on' : ''}`}
              disabled={!passwords}
              onClick={() => passwords && setMode('password')}
            >
              <strong><Users size={14} /> {t('Set password now')}</strong>
              <span className="faint small">
                {passwords
                  ? t('The account is active immediately. They sign in with this e-mail and password and must choose a new password at first sign-in.')
                  : t('Password sign-in is turned off for this workspace.')}
              </span>
            </button>
          </div>
        </div>
        {mode === 'password' && (
          <div className="adm-grid2">
            <div className="field">
              <label htmlFor="adm-new-password">{t('Password')}</label>
              <PasswordInput id="adm-new-password" value={password} onChange={setPassword} autoComplete="new-password" required minLength={8} aria-invalid={!!weak} />
              {weak ? <span className="field-hint st-hint-danger">{t(weak)}</span> : <span className="field-hint">{t('At least 8 characters, with letters and numbers or symbols.')}</span>}
            </div>
            <div className="field">
              <label htmlFor="adm-new-confirm">{t('Confirm password')}</label>
              <PasswordInput id="adm-new-confirm" value={confirm} onChange={setConfirm} autoComplete="new-password" required minLength={8} aria-invalid={mismatch} />
              {mismatch && <span className="field-hint st-hint-danger">{t('The passwords don’t match.')}</span>}
            </div>
          </div>
        )}
        {mode === 'invite' && (
          <p className="faint small">
            {mail
              ? t('TaskCraft will not send this invitation automatically from this form: it is shown for the manual Gmail workflow.')
              : t('E-mail delivery is not configured on this server. Use the Gmail compose button or copy the link to invite the person manually.')}
          </p>
        )}
      </form>
    </Modal>
  )
}
