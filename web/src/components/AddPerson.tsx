import { t } from '../i18n'
import { useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Check, Copy, ExternalLink, Mail } from 'lucide-react'
import { api, gmailComposeUrl, type InvitationContent } from '../api'
import { Modal, useSetup, useToast } from '../ui'
import { CopyField, copyText } from '../pages/Settings'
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
  status?: string
  emailed?: boolean
  expiresAt?: string | null
  mailError?: string | null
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

/** Add a person from Administration → Users or People & teams (invitation e-mail only). */
export function AddPerson({ onClose, onCreated }: { onClose: () => void; onCreated: () => void }) {
  const toast = useToast()
  const setup = useSetup()
  const teams = useQuery({ queryKey: ['teams'], queryFn: () => api.get<TeamOption[]>('/teams'), staleTime: 60_000 })
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [role, setRole] = useState<'admin' | 'member' | 'guest'>('member')
  const [teamIds, setTeamIds] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const [notSent, setNotSent] = useState<{ email: string; message: string } | null>(null)
  const mail = setup.data?.mail !== false
  const toggleTeam = (id: string) => setTeamIds((ids) => (ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id]))
  const submit = async (e?: FormEvent) => {
    e?.preventDefault()
    if (!name.trim() || !email.trim()) return setErr(t('Full name and e-mail address are required.'))
    setBusy(true)
    setErr('')
    try {
      const r = await api.post<CreatedResponse>('/users', {
        name: name.trim(),
        email: email.trim(),
        role,
        teamIds,
      })
      onCreated()
      if (r.emailed) {
        toast(t('Invitation e-mail queued for {email}', { email: email.trim() }))
        onClose()
        return
      }
      setNotSent({
        email: email.trim(),
        message: r.mailError ?? t('E-mail delivery is not configured on this server; configure SMTP and use Resend invitation.'),
      })
    } catch (e) {
      setErr((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  if (notSent) {
    return (
      <Modal
        title={t('Account created — invitation not sent')}
        onClose={onClose}
        width={520}
        footer={<button className="btn btn-primary" onClick={onClose}>{t('Done [[close]]')}</button>}
      >
        <div className="adm-link">
          <p>{t('The account for {email} was created as Invited and cannot sign in until they accept an invitation and set their own password.', { email: notSent.email })}</p>
          <p className="error-text" role="alert">{notSent.message}</p>
          <p className="faint small">{t('Once outgoing e-mail is configured, open the actions menu for this person in Administration → Users and click Resend invitation.')}</p>
        </div>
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
            disabled={busy || !name.trim() || !email.trim()}
          >
            {busy ? t('Sending invitation…') : t('Send invitation')}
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
        <p className={mail ? 'faint small' : 'error-text small'}>
          {mail
            ? t('We will send a secure, single-use invitation link to this e-mail address (valid for 7 days). The person chooses their own password.')
            : t('E-mail delivery is not configured on this server. The account will stay Invited with no password until SMTP is configured and you resend the invitation.')}
        </p>
      </form>
    </Modal>
  )
}
