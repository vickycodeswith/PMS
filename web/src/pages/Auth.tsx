import { t } from '../i18n'
import { useEffect, useRef, useState } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { api, validateStrongPassword } from '../api'
import { Logo, PasswordInput, SignInBrand, useSetup, useToast } from '../ui'
import { SsoButtons, useSignInOptions } from '../components/Sso'
import { PasskeySignIn, SecondStep } from '../components/SignInSteps'

function go(next?: string | null) {
  location.href = next && next.startsWith('/') && !next.startsWith('//') ? next : '/'
}

export function Setup() {
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  return (
    <div className="auth">
      <form
        className="auth-card"
        onSubmit={async (e) => {
          e.preventDefault()
          const fd = new FormData(e.currentTarget)
          setBusy(true)
          setErr('')
          try {
            await api.post('/setup', {
              workspaceName: fd.get('workspace'),
              name: fd.get('name'),
              email: fd.get('email'),
              password: fd.get('password'),
              demo: fd.get('demo') === 'on',
            })
            go('/')
          } catch (e) {
            setErr((e as Error).message)
            setBusy(false)
          }
        }}
      >
        <Logo />
        <h1>{t('Welcome to TaskCraft')}</h1>
        <p className="muted" style={{ marginTop: 0 }}>{t('Set up your workspace. You become its owner.')}</p>
        <div className="field"><label htmlFor="ws">{t('Workspace name')}</label><input id="ws" name="workspace" className="input" required placeholder={t('Acme Inc.')} /></div>
        <div className="field"><label htmlFor="nm">{t('Your name')}</label><input id="nm" name="name" className="input" required autoComplete="name" /></div>
        <div className="field"><label htmlFor="em">{t('E-mail')}</label><input id="em" name="email" type="email" className="input" required autoComplete="email" /></div>
        <div className="field"><label htmlFor="pw">{t('Password')}</label><PasswordInput id="pw" name="password" required minLength={8} autoComplete="new-password" /><span className="field-hint">{t('At least 8 characters')}</span></div>
        <label className="row small" style={{ marginBottom: 14 }}><input type="checkbox" name="demo" defaultChecked /> {t('Add sample projects to explore (you can delete them later)')}</label>
        {err && <p className="error-text" role="alert">{err}</p>}
        <button className="btn btn-primary" style={{ width: '100%' }} disabled={busy}>{busy ? t('Setting up…') : t('Create workspace')}</button>
      </form>
    </div>
  )
}

export function Login() {
  const [busy, setBusy] = useState(false)
  // single sign-on comes back with `?error=` when it can't sign someone in
  const [err, setErr] = useState(() => new URLSearchParams(location.search).get('error') ?? '')
  const [email, setEmail] = useState('')
  const setup = useSetup()
  const mail = !!setup.data?.mail
  const registration = setup.data?.registrationEnabled !== false
  const next = new URLSearchParams(location.search).get('next')
  const sso = useSignInOptions()
  // the password form signs in local accounts and directory (LDAP / Active Directory) accounts
  const directory = !!sso.data?.providers.some((p) => p.type === 'ldap')
  const passwordForm = sso.data ? sso.data.passwordLogin || directory : true
  // two-factor authentication: the second step (`?mfa=1`: a reset link or single sign-on left it in a cookie)
  const [step, setStep] = useState<{ token: string; methods: string[] | null } | null>(() => (new URLSearchParams(location.search).get('mfa') ? { token: '', methods: null } : null))
  if (step) return <SecondStep token={step.token} methods={step.methods} next={next} onCancel={() => setStep(null)} />
  return (
    <div className="auth">
      <form
        className="auth-card"
        onSubmit={async (e) => {
          e.preventDefault()
          const fd = new FormData(e.currentTarget)
          setBusy(true)
          setErr('')
          try {
            const r = await api.post<{ mfaRequired?: boolean; mfaToken?: string; methods?: string[] }>('/auth/login', { email: fd.get('email'), password: fd.get('password') })
            if (r?.mfaRequired) {
              setStep({ token: r.mfaToken ?? '', methods: r.methods ?? null })
              setBusy(false)
              return
            }
            go(next)
          } catch (e) {
            setErr((e as Error).message)
            setBusy(false)
          }
        }}
      >
        <SignInBrand />
        <h1>{t('Log in')}</h1>
        {sso.data && <SsoButtons options={sso.data} next={next} passwordForm={passwordForm} />}
        {passwordForm && (
          <>
            <div className="field"><label htmlFor="em">{directory ? t('E-mail or username') : t('E-mail')}</label><input id="em" name="email" type={directory ? 'text' : 'email'} className="input" required autoFocus autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} /></div>
            <div className="field"><label htmlFor="pw">{t('Password')}</label><PasswordInput id="pw" name="password" required autoComplete="current-password" /></div>
          </>
        )}
        {sso.data && !passwordForm && sso.data.providers.length === 0 && <p className="muted">{t('Password sign-in is turned off and no single sign-on is set up. Ask an administrator.')}</p>}
        {err && <p className="error-text" role="alert">{err}</p>}
        {passwordForm && <button className="btn btn-primary" style={{ width: '100%' }} disabled={busy}>{t('Log in')}</button>}
        {sso.data?.passwordLogin !== false && <PasskeySignIn next={next} onError={setErr} />}
        {sso.data?.passwordLogin !== false && (mail ? (
          <p className="small" style={{ marginBottom: 0 }}><Link to="/forgot-password" state={{ email }}>{t('Forgot password?')}</Link></p>
        ) : (
          <p className="faint small" style={{ marginBottom: 0 }}>{t('Forgot your password? Ask an administrator for a reset link.')}</p>
        ))}
        {passwordForm && registration && (
          <p className="small" style={{ marginBottom: 0 }}>
            {t('New to TaskCraft?')} <Link to="/register">{t('Create an account')}</Link>
          </p>
        )}
        {passwordForm && (
          <p className="faint small" style={{ marginBottom: 0 }}>
            {t('Waiting for e-mail verification?')} <Link to="/verify-email">{t('Verify or resend')}</Link>
          </p>
        )}
      </form>
    </div>
  )
}

/** `/register`: self-registration with e-mail verification before the first sign-in. */
export function Register() {
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const [done, setDone] = useState<{ emailed: boolean } | null>(null)
  const [resending, setResending] = useState(false)
  const [resent, setResent] = useState(false)
  const setup = useSetup()
  const mail = !!setup.data?.mail
  const weak = password ? validateStrongPassword(password) : null
  const mismatch = confirm.length > 0 && password !== confirm
  const registration = setup.data?.registrationEnabled !== false
  if (done) {
    return (
      <div className="auth">
        <div className="auth-card" role="status">
          <SignInBrand />
          <h1>{t('Check your e-mail')}</h1>
          <p className="muted" style={{ marginTop: 0 }}>
            {done.emailed
              ? t('We sent a verification link to {email}. Open it to activate your account, then log in.', { email: email.trim() })
              : t('Your registration was saved, but automatic e-mail delivery is not available on this server. Ask an administrator for your verification link, or resend below once e-mail is configured.', { email: email.trim() })}
          </p>
          <p className="faint small">{t('Unverified accounts cannot log in. The verification link works once and expires in 24 hours.')}</p>
          <form
            className="auth-actions"
            onSubmit={async (e) => {
              e.preventDefault()
              setResending(true)
              setResent(false)
              try {
                await api.post('/auth/resend-verification', { email: email.trim() })
                setResent(true)
              } catch (e) {
                setErr((e as Error).message)
              } finally {
                setResending(false)
              }
            }}
          >
            <button className="btn" type="submit" disabled={resending || !email.trim()}>{resending ? t('Sending…') : t('Resend verification e-mail')}</button>
          </form>
          {resent && <p className="small muted" role="status">{t('If the account is waiting for verification, a new link is on its way.')}</p>}
          <p className="small" style={{ marginBottom: 0 }}><Link to="/login">{t('Back to log in')}</Link></p>
        </div>
      </div>
    )
  }
  if (!registration) {
    return (
      <div className="auth">
        <div className="auth-card">
          <SignInBrand />
          <h1>{t('Registration is turned off')}</h1>
          <p className="muted">{t('Ask an administrator of your workspace to add you as a person.')}</p>
          <Link className="btn" to="/login">{t('Back to log in')}</Link>
        </div>
      </div>
    )
  }
  return (
    <div className="auth">
      <form
        className="auth-card"
        onSubmit={async (e) => {
          e.preventDefault()
          setErr('')
          if (!name.trim()) return setErr(t('Your full name is required.'))
          if (!email.trim()) return setErr(t('Your e-mail address is required.'))
          const problem = validateStrongPassword(password)
          if (problem) return setErr(t(problem))
          if (password !== confirm) return setErr(t('The passwords don’t match.'))
          setBusy(true)
          try {
            const r = await api.post<{ ok: boolean; verificationRequired?: boolean; emailed?: boolean }>('/auth/register', {
              name: name.trim(),
              email: email.trim(),
              password,
              confirmPassword: confirm,
            })
            setDone({ emailed: !!r?.emailed })
          } catch (e) {
            setErr((e as Error).message)
          } finally {
            setBusy(false)
          }
        }}
      >
        <SignInBrand />
        <h1>{t('Create your account')}</h1>
        <p className="muted" style={{ marginTop: 0 }}>{t('Register with your e-mail address. Verify it before signing in.')}</p>
        <div className="field">
          <label htmlFor="reg-name">{t('Full name')}</label>
          <input id="reg-name" className="input" required autoFocus autoComplete="name" value={name} onChange={(e) => setName(e.target.value)} />
        </div>
        <div className="field">
          <label htmlFor="reg-email">{t('E-mail')}</label>
          <input id="reg-email" type="email" className="input" required autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} />
        </div>
        <div className="field">
          <label htmlFor="reg-pw">{t('Password')}</label>
          <PasswordInput id="reg-pw" required minLength={8} autoComplete="new-password" value={password} onChange={setPassword} aria-invalid={!!weak} />
          {weak ? <span className="field-hint st-hint-danger">{t(weak)}</span> : <span className="field-hint">{t('At least 8 characters, with letters and numbers or symbols.')}</span>}
        </div>
        <div className="field">
          <label htmlFor="reg-confirm">{t('Confirm password')}</label>
          <PasswordInput id="reg-confirm" required minLength={8} autoComplete="new-password" value={confirm} onChange={setConfirm} aria-invalid={mismatch} />
          {mismatch && <span className="field-hint st-hint-danger">{t('The passwords don’t match.')}</span>}
        </div>
        {err && <p className="error-text" role="alert">{err}</p>}
        <button className="btn btn-primary" style={{ width: '100%' }} disabled={busy || !!weak || mismatch || !name.trim() || !email.trim() || !password || !confirm}>
          {busy ? t('Creating account…') : t('Create account')}
        </button>
        <p className="small" style={{ marginBottom: 0 }}><Link to="/login">{t('Already have an account? Log in')}</Link></p>
        {!mail && <p className="faint small">{t('E-mail delivery is not configured on this server; an administrator can share your verification link.')}</p>}
      </form>
    </div>
  )
}

/** `/verify-email?token=…`: activates a pending self-registration. */
export function VerifyEmail() {
  const loc = useLocation()
  const setup = useSetup()
  const mail = setup.data?.mail !== false
  const token = (new URLSearchParams(loc.search).get('token') ?? '').trim()
  const [phase, setPhase] = useState<'idle' | 'verifying' | 'ok' | 'error'>(token ? 'verifying' : 'idle')
  const [err, setErr] = useState('')
  const [email, setEmail] = useState('')
  const [resending, setResending] = useState(false)
  const [resent, setResent] = useState(false)
  const started = useRef(false)
  useEffect(() => {
    if (!token || started.current) return
    started.current = true
    api
      .post('/auth/verify-email', { token })
      .then(() => setPhase('ok'))
      .catch((e) => {
        setErr((e as Error).message)
        setPhase('error')
      })
  }, [token])
  return (
    <div className="auth">
      <div className="auth-card">
        <SignInBrand />
        {phase === 'verifying' && (
          <>
            <h1>{t('Verifying your e-mail…')}</h1>
            <p className="muted">{t('One moment while we activate your account.')}</p>
          </>
        )}
        {phase === 'idle' && (
          <>
            <h1>{t('Verify your e-mail')}</h1>
            <p className="muted">{mail ? t('Open the link from your verification e-mail, or enter your e-mail address below to request a new one.') : t('Automatic e-mail delivery is not configured on this server. Ask an administrator for your verification link.')}</p>
          </>
        )}
        {phase === 'ok' && (
          <>
            <h1>{t('E-mail verified')}</h1>
            <p className="muted" role="status">{t('Your account is active. You can log in now.')}</p>
            <Link className="btn btn-primary" to="/login" style={{ width: '100%' }}>{t('Go to log in')}</Link>
          </>
        )}
        {phase === 'error' && (
          <>
            <h1>{t('This verification link doesn’t work')}</h1>
            <p className="error-text" role="alert">{err}</p>
            <p className="muted">{t('Verification links work once for 24 hours. Enter your e-mail address to ask for a new one.')}</p>
          </>
        )}
        {phase !== 'ok' && mail && (
          <form
            onSubmit={async (e) => {
              e.preventDefault()
              if (!email.trim()) return
              setResending(true)
              setResent(false)
              setErr('')
              try {
                await api.post('/auth/resend-verification', { email: email.trim() })
                setResent(true)
              } catch (e) {
                setErr((e as Error).message)
              } finally {
                setResending(false)
              }
            }}
          >
            <div className="field">
              <label htmlFor="ver-email">{t('E-mail')}</label>
              <input id="ver-email" type="email" className="input" required autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} />
            </div>
            {phase === 'idle' && err && <p className="error-text" role="alert">{err}</p>}
            {resent && <p className="small muted" role="status">{t('If the account is waiting for verification, a new link is on its way.')}</p>}
            <button className="btn" type="submit" disabled={resending || !email.trim()}>{resending ? t('Sending…') : t('Resend verification e-mail')}</button>
          </form>
        )}
        {phase !== 'ok' && !mail && (
          <p className="faint small">{t('E-mail delivery is not configured on this server; an administrator can share your verification link.')}</p>
        )}
        <p className="small" style={{ marginBottom: 0 }}><Link to="/login">{t('Back to log in')}</Link></p>
      </div>
    </div>
  )
}

/** `/forgot-password`: e-mails a link to choose a new password (when the server sends e-mail). */
export function ForgotPassword() {
  const loc = useLocation()
  const [email, setEmail] = useState<string>((loc.state as { email?: string } | null)?.email ?? '')
  const [sent, setSent] = useState(false)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  return (
    <div className="auth">
      <form
        className="auth-card"
        onSubmit={async (e) => {
          e.preventDefault()
          setBusy(true)
          setErr('')
          try {
            await api.post('/auth/forgot', { email: email.trim() })
            setSent(true)
          } catch (e) {
            setErr((e as Error).message)
          } finally {
            setBusy(false)
          }
        }}
      >
        <SignInBrand />
        <h1>{t('Reset your password')}</h1>
        {sent ? (
          <div role="status">
            <p className="muted" style={{ marginTop: 0 }}>{t('If {email} belongs to an account, we’ve sent it a link to choose a new password. The link works once, for an hour.', { email: email.trim() })}</p>
            <p className="faint small">{t('Nothing arrived? Check your spam folder, or ask an administrator for a reset link.')}</p>
          </div>
        ) : (
          <>
            <p className="muted" style={{ marginTop: 0 }}>{t('Enter the e-mail address of your account and we’ll send you a link to choose a new password.')}</p>
            <div className="field"><label htmlFor="fp-em">{t('E-mail')}</label><input id="fp-em" name="email" type="email" className="input" required autoFocus autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} /></div>
            {err && <p className="error-text" role="alert">{err}</p>}
            <button className="btn btn-primary" style={{ width: '100%' }} disabled={busy}>{busy ? t('Sending…') : t('Send reset link')}</button>
          </>
        )}
        <p className="small" style={{ marginBottom: 0 }}><Link to="/login">{t('Back to log in')}</Link></p>
      </form>
    </div>
  )
}

/** Invitation and password-reset links. */
export function Welcome() {
  const token = (new URLSearchParams(location.search).get('token') ?? '').trim()
  const info = useQuery({
    queryKey: ['link', token],
    queryFn: () => api.get<{ kind: 'invite' | 'reset'; name: string; email: string; workspace: string; role: string }>(`/auth/link?token=${encodeURIComponent(token)}`),
    enabled: !!token,
    retry: false,
  })
  const sso = useSignInOptions()
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const weak = password ? validateStrongPassword(password) : null
  const mismatch = confirm.length > 0 && password !== confirm
  const invite = info.data?.kind === 'invite'
  return (
    <div className="auth">
      <form
        className="auth-card"
        onSubmit={async (e) => {
          e.preventDefault()
          setErr('')
          const problem = validateStrongPassword(password)
          if (problem) return setErr(t(problem))
          if (password !== confirm) return setErr(t('The passwords don’t match.'))
          const fd = new FormData(e.currentTarget)
          setBusy(true)
          try {
            const r = await api.post<{ mfaRequired?: boolean }>('/auth/link', {
              token,
              password,
              confirmPassword: confirm,
              name: invite ? String(fd.get('name') ?? '') : undefined,
            })
            // two-factor authentication: the second step follows on the login page
            go(r?.mfaRequired ? '/login?mfa=1' : '/')
          } catch (e) {
            setErr((e as Error).message)
            setBusy(false)
          }
        }}
      >
        <SignInBrand />
        {!token ? (
          <>
            <h1>{t('This link doesn’t work')}</h1>
            <p className="muted">{t('This invitation link is incomplete. Open the full link from your e-mail or ask an administrator to resend it.')}</p>
            <a className="btn" href="/login">{t('Go to log in')}</a>
          </>
        ) : info.error ? (
          <>
            <h1>{t('This link doesn’t work')}</h1>
            <p className="muted">{(info.error as Error).message}</p>
            <a className="btn" href="/login">{t('Go to log in')}</a>
          </>
        ) : info.data && sso.data?.passwordLogin === false ? (
          <>
            {/* single sign-on only: people join by signing in with their provider */}
            <h1>{info.data.kind === 'invite' ? t('Join {workspace}', { workspace: info.data.workspace }) : t('Log in')}</h1>
            <p className="muted">{t('This workspace signs in with single sign-on. Log in with your provider as {email}.', { email: info.data.email })}</p>
            <a className="btn btn-primary" href="/login">{t('Go to log in')}</a>
          </>
        ) : info.data ? (
          <>
            <h1>{invite ? t('Join {workspace}', { workspace: info.data.workspace }) : t('Choose a new password')}</h1>
            <p className="muted" style={{ marginTop: 0 }}>{info.data.email}</p>
            {invite && (
              <>
                <p className="small muted">{t('You’re joining as {role}. Use the invitation link once to set your password.', { role: info.data.role === 'admin' || info.data.role === 'owner' ? t('Admin') : info.data.role === 'guest' ? t('Guest') : t('Member') })}</p>
                <div className="field"><label htmlFor="nm">{t('Your name')}</label><input id="nm" name="name" className="input" required defaultValue={info.data.name} autoComplete="name" /></div>
              </>
            )}
            <div className="field">
              <label htmlFor="pw">{t('Password')}</label>
              <PasswordInput id="pw" required minLength={8} autoFocus autoComplete="new-password" value={password} onChange={setPassword} aria-invalid={!!weak} />
              {weak ? <span className="field-hint st-hint-danger">{t(weak)}</span> : <span className="field-hint">{t('At least 8 characters, with letters and numbers or symbols.')}</span>}
            </div>
            <div className="field">
              <label htmlFor="pw2">{t('Confirm password')}</label>
              <PasswordInput id="pw2" required minLength={8} autoComplete="new-password" value={confirm} onChange={setConfirm} aria-invalid={mismatch} />
              {mismatch && <span className="field-hint st-hint-danger">{t('The passwords don’t match.')}</span>}
            </div>
            {err && <p className="error-text" role="alert">{err}</p>}
            <button className="btn btn-primary" style={{ width: '100%' }} disabled={busy || !!weak || mismatch || !password || !confirm}>{invite ? t('Join') : t('Save password')}</button>
          </>
        ) : null}
      </form>
    </div>
  )
}

/** Blocks the app after an administrator-set password until the person chooses their own. */
export function ForcePasswordChange() {
  const qc = useQueryClient()
  const toast = useToast()
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const weak = next ? validateStrongPassword(next) : null
  const mismatch = confirm.length > 0 && next !== confirm
  const logout = async () => {
    await api.post('/auth/logout')
    qc.clear()
    location.href = '/login'
  }
  return (
    <div className="auth">
      <form
        className="auth-card"
        onSubmit={async (e) => {
          e.preventDefault()
          setErr('')
          if (!current) return setErr(t('Enter your current password.'))
          const problem = validateStrongPassword(next)
          if (problem) return setErr(t(problem))
          if (next !== confirm) return setErr(t('The passwords don’t match.'))
          setBusy(true)
          try {
            await api.put('/me/password', { current, newPassword: next })
            await qc.invalidateQueries({ queryKey: ['me'] })
            toast(t('Password changed'))
          } catch (e) {
            setErr((e as Error).message)
          } finally {
            setBusy(false)
          }
        }}
      >
        <SignInBrand />
        <h1>{t('Choose a new password')}</h1>
        <p className="muted" style={{ marginTop: 0 }}>{t('An administrator set a temporary password for your account. Change it before continuing.')}</p>
        <div className="field">
          <label htmlFor="fpc-cur">{t('Current password')}</label>
          <PasswordInput id="fpc-cur" required autoComplete="current-password" value={current} onChange={setCurrent} />
        </div>
        <div className="field">
          <label htmlFor="fpc-new">{t('New password')}</label>
          <PasswordInput id="fpc-new" required minLength={8} autoComplete="new-password" value={next} onChange={setNext} aria-invalid={!!weak} />
          {weak ? <span className="field-hint st-hint-danger">{t(weak)}</span> : <span className="field-hint">{t('At least 8 characters, with letters and numbers or symbols.')}</span>}
        </div>
        <div className="field">
          <label htmlFor="fpc-confirm">{t('Confirm new password')}</label>
          <PasswordInput id="fpc-confirm" required minLength={8} autoComplete="new-password" value={confirm} onChange={setConfirm} aria-invalid={mismatch} />
          {mismatch && <span className="field-hint st-hint-danger">{t('The passwords don’t match.')}</span>}
        </div>
        {err && <p className="error-text" role="alert">{err}</p>}
        <button className="btn btn-primary" style={{ width: '100%' }} disabled={busy || !current || !!weak || mismatch || !next || !confirm}>{busy ? t('Saving…') : t('Change password')}</button>
        <button className="btn btn-ghost" type="button" style={{ width: '100%', marginTop: 8 }} onClick={logout}>{t('Log out')}</button>
      </form>
    </div>
  )
}
