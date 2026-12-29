//! Setup, sign-in, the signed-in person (profile, password, preferences, API tokens) and
//! one-time links (invitations, password resets).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::app::{AppState, audit, new_id};
use crate::auth::{
    API_TOKEN_PREFIX, CurrentUser, MaybeUser, SessionUser, create_session, hash_password, random_token, session_cookie, session_token, token_hash,
    verify_password,
};
use crate::error::{ApiError, ApiResult};

pub async fn setup_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let workspace: Option<(String, Value)> =
        sqlx::query_as("SELECT name, settings FROM workspaces ORDER BY created_at LIMIT 1").fetch_optional(&state.db).await?;
    let branding = workspace.as_ref().map(|(name, settings)| json!({"name": name, "favicon": crate::features::favicon_url(settings)}));
    Ok(Json(json!({
        "needsSetup": workspace.is_none(),
        "mail": state.mailer.enabled(),
        "registrationEnabled": state.config.allow_registration,
        "hrmEnabled": crate::hrm::configured(&state.config),
        "branding": branding,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupRequest {
    workspace_name: String,
    name: String,
    email: String,
    password: String,
    /// fill the workspace with sample projects to explore
    #[serde(default)]
    demo: bool,
}

pub fn validate_password(p: &str) -> ApiResult<()> {
    if p.chars().count() < 8 {
        return Err(ApiError::bad("the password must be at least 8 characters"));
    }
    if p.chars().count() > 512 {
        return Err(ApiError::bad("the password is too long"));
    }
    Ok(())
}

/// Strength rule for new passwords (self-registration and admin-set passwords): at least
/// eight characters with letters and either digits or symbols.
pub fn validate_strong_password(p: &str) -> ApiResult<()> {
    validate_password(p)?;
    let has_letter = p.chars().any(|c| c.is_alphabetic());
    let has_digit = p.chars().any(|c| c.is_ascii_digit());
    let has_symbol = p.chars().any(|c| !c.is_alphanumeric() && !c.is_whitespace());
    if !has_letter || !(has_digit || has_symbol) {
        return Err(ApiError::bad("the password must include letters and numbers or symbols"));
    }
    Ok(())
}

pub fn validate_email(e: &str) -> ApiResult<String> {
    let e = e.trim().to_lowercase();
    if e.len() > 254 || !e.contains('@') || e.starts_with('@') || e.ends_with('@') || e.contains(char::is_whitespace) {
        return Err(ApiError::bad("invalid e-mail address"));
    }
    Ok(e)
}

/// First-run setup: the workspace and its owner. Works once.
pub async fn setup(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<SetupRequest>) -> ApiResult<Response> {
    validate_password(&req.password)?;
    let email = validate_email(&req.email)?;
    if req.workspace_name.trim().is_empty() || req.name.trim().is_empty() {
        return Err(ApiError::bad("workspace name and your name are required"));
    }
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces").fetch_one(&state.db).await?;
    if n > 0 {
        return Err(ApiError::Conflict("already set up".into()));
    }
    let hash = hash_password(req.password).await?;
    let mut tx = state.db.begin().await?;
    sqlx::query("LOCK TABLE workspaces IN EXCLUSIVE MODE").execute(&mut *tx).await?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces").fetch_one(&mut *tx).await?;
    if n > 0 {
        return Err(ApiError::Conflict("already set up".into()));
    }
    let ws = new_id();
    sqlx::query("INSERT INTO workspaces (id, name) VALUES ($1, $2)").bind(ws).bind(req.workspace_name.trim()).execute(&mut *tx).await?;
    let uid = new_id();
    sqlx::query("INSERT INTO users (id, workspace_id, email, name, password_hash, role, email_verified_at) VALUES ($1, $2, $3, $4, $5, 'owner', now())")
        .bind(uid)
        .bind(ws)
        .bind(&email)
        .bind(req.name.trim())
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit(&state, ws, Some(uid), "workspace.setup", None, json!({})).await;
    if req.demo
        && let Err(e) = crate::demo::seed(&state, uid).await
    {
        tracing::warn!(error = ?e, "sample data");
    }
    let cookie = create_session(&state, uid, &headers).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response())
}

#[derive(Deserialize)]
pub struct LoginRequest {
    email: String,
    password: String,
}

pub async fn login(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<LoginRequest>) -> ApiResult<Response> {
    // single sign-on: local passwords may be off; directory (LDAP) accounts still sign in here
    if !crate::sso::password_form_enabled(&state) {
        return Err(ApiError::bad("password sign-in is turned off; use single sign-on"));
    }
    let email = req.email.trim().to_lowercase();
    if !crate::auth::login_allowed(&state, &email).await {
        return Err(ApiError::bad("too many failed attempts, try again in 15 minutes"));
    }
    let row: Option<(Uuid, Uuid, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT id, workspace_id, password_hash, status, email_verified_at IS NOT NULL FROM users WHERE lower(email) = $1 ORDER BY created_at LIMIT 1",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;
    static DUMMY: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    let dummy = DUMMY.get_or_try_init(|| hash_password("taskcraft-timing-dummy".into())).await?.clone();
    let (ok, user) = match row {
        Some((id, ws, Some(hash), status, verified)) if status == "active" && verified && crate::sso::passwords_enabled(&state) => {
            (verify_password(req.password.clone(), hash).await, Some((id, ws)))
        }
        _ => {
            let _ = verify_password(req.password.clone(), dummy).await;
            (false, None)
        }
    };
    // single sign-on: directory accounts (LDAP / Active Directory)
    let (ok, user) = if ok { (ok, user) } else { crate::sso::ldap::login(&state, &req.email, &req.password).await?.map_or((false, user), |u| (true, Some(u))) };
    match (ok, user) {
        (true, Some((id, ws))) => {
            crate::auth::clear_login_failures(&state, &email).await;
            // two-factor authentication: no session yet, the second step first
            if let Some(step) = crate::mfa::second_step(&state, id).await? {
                return Ok(Json(step).into_response());
            }
            let cookie = create_session(&state, id, &headers).await?;
            audit(&state, ws, Some(id), "auth.login", None, json!({})).await;
            Ok(([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response())
        }
        _ => {
            crate::auth::record_login_failure(&state, &email).await;
            Err(ApiError::Denied("wrong e-mail or password".into()))
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterRequest {
    name: String,
    email: String,
    password: String,
    confirm_password: String,
}

/// Self-registration: creates a pending account in the workspace and e-mails a verification
/// link. The account cannot sign in until the e-mail address is verified.
pub async fn register(State(state): State<AppState>, Json(req): Json<RegisterRequest>) -> ApiResult<(StatusCode, Json<Value>)> {
    if !state.config.allow_registration {
        return Err(ApiError::Denied("self-registration is turned off; ask an administrator to add you".into()));
    }
    if !crate::sso::passwords_enabled(&state) {
        return Err(ApiError::bad("password sign-in is turned off; sign in with single sign-on or ask an administrator"));
    }
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::bad("your full name is required"));
    }
    let email = validate_email(&req.email)?;
    validate_strong_password(&req.password)?;
    if req.password != req.confirm_password {
        return Err(ApiError::bad("the passwords don't match"));
    }
    let workspace: Option<(Uuid, String)> = sqlx::query_as("SELECT id, name FROM workspaces ORDER BY created_at LIMIT 1").fetch_optional(&state.db).await?;
    let (ws, ws_name) = workspace.ok_or_else(|| ApiError::bad("the workspace hasn't been set up yet"))?;
    let existing: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, status FROM users WHERE workspace_id = $1 AND lower(email) = $2").bind(ws).bind(&email).fetch_optional(&state.db).await?;
    let (id, emailed) = match existing {
        Some((uid, status)) if status == "pending" => {
            let hash = hash_password(req.password.clone()).await?;
            sqlx::query("UPDATE users SET name = $2, password_hash = $3 WHERE id = $1 AND status = 'pending'")
                .bind(uid)
                .bind(name)
                .bind(hash)
                .execute(&state.db)
                .await?;
            let emailed = issue_verification(&state, ws, uid, &email, name).await?;
            (uid, emailed)
        }
        Some(_) => return Err(ApiError::Conflict("someone with this e-mail address already has an account".into())),
        None => {
            let hash = hash_password(req.password.clone()).await?;
            let id = new_id();
            sqlx::query("INSERT INTO users (id, workspace_id, email, name, role, password_hash, status, email_verified_at) VALUES ($1, $2, $3, $4, 'member', $5, 'pending', NULL)")
                .bind(id)
                .bind(ws)
                .bind(&email)
                .bind(name)
                .bind(hash)
                .execute(&state.db)
                .await
                .map_err(|e| match ApiError::from(e) {
                    ApiError::Conflict(_) => ApiError::Conflict("someone with this e-mail address already has an account".into()),
                    other => other,
                })?;
            let emailed = issue_verification(&state, ws, id, &email, name).await?;
            (id, emailed)
        }
    };
    audit(&state, ws, Some(id), "auth.registered", Some(email), json!({"workspace": ws_name, "verificationRequired": true, "emailed": emailed})).await;
    Ok((StatusCode::CREATED, Json(json!({"ok": true, "verificationRequired": true, "emailed": emailed}))))
}

#[derive(Deserialize)]
pub struct VerifyEmailRequest {
    token: String,
}

/// `POST /api/auth/verify-email` — atomically consumes a verification token and activates the
/// pending account.
pub async fn verify_email(State(state): State<AppState>, Json(req): Json<VerifyEmailRequest>) -> ApiResult<Json<Value>> {
    let token = req.token.trim();
    if token.is_empty() {
        return Err(ApiError::bad("this verification link is incomplete"));
    }
    let mut tx = state.db.begin().await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "DELETE FROM user_links l USING users u WHERE l.token_hash = $1 AND l.kind = 'verify' AND l.expires_at > now()
           AND u.id = l.user_id AND u.status = 'pending' RETURNING u.id, u.workspace_id",
    )
    .bind(token_hash(token))
    .fetch_optional(&mut *tx)
    .await?;
    let (id, ws) = row.ok_or_else(|| ApiError::bad("this verification link has expired or was already used"))?;
    sqlx::query("UPDATE users SET status = 'active', email_verified_at = now() WHERE id = $1 AND status = 'pending'").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM user_links WHERE user_id = $1 AND kind = 'verify'").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(&state, ws, Some(id), "auth.email_verified", None, json!({})).await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct ResendVerificationRequest {
    email: String,
}

/// `POST /api/auth/resend-verification` — answers 204 whether or not a pending registration
/// exists (no enumeration), at most three e-mails per address and hour. Refuses cleanly when
/// SMTP isn't configured so an existing valid verification link is never invalidated.
pub async fn resend_verification(State(state): State<AppState>, Json(req): Json<ResendVerificationRequest>) -> ApiResult<StatusCode> {
    if !state.mailer.enabled() {
        return Err(ApiError::bad("e-mail isn't configured on this server; ask an administrator for a verification link"));
    }
    let Ok(email) = validate_email(&req.email) else { return Ok(StatusCode::NO_CONTENT) };
    let row: Option<(Uuid, Uuid, String)> =
        sqlx::query_as("SELECT id, workspace_id, name FROM users WHERE lower(email) = $1 AND status = 'pending' ORDER BY created_at LIMIT 1")
            .bind(&email)
            .fetch_optional(&state.db)
            .await?;
    let Some((id, ws, name)) = row else { return Ok(StatusCode::NO_CONTENT) };
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mail_outbox WHERE lower(to_address) = lower($1) AND purpose = 'verify' AND created_at > now() - interval '1 hour'",
    )
    .bind(&email)
    .fetch_one(&state.db)
    .await?;
    if recent >= 3 {
        return Ok(StatusCode::NO_CONTENT);
    }
    if issue_verification(&state, ws, id, &email, &name).await? {
        audit(&state, ws, Some(id), "auth.verification_resent", None, json!({})).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(t) = session_token(&headers) {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1").bind(token_hash(t)).execute(&state.db).await?;
    }
    Ok(([(header::SET_COOKIE, session_cookie("", 0, state.config.secure_cookies))], StatusCode::NO_CONTENT).into_response())
}

pub async fn me(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    enroll: Option<axum::Extension<crate::mfa::MustEnrollTwoFactor>>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Value>> {
    let Some(user) = user else {
        return Ok(Json(json!({ "user": null, "workspace": null })));
    };
    // the browser's language: e-mails use it when neither the person nor the workspace chose one
    if let Some(lang) = headers
        .get(axum::http::header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split([',', ';']).next())
        .map(|l| l.trim().chars().take(20).collect::<String>())
        .filter(|l| !l.is_empty() && l != "*")
    {
        let _ = sqlx::query(
            "UPDATE users SET preferences = jsonb_set(preferences, '{browserLanguage}', to_jsonb($2::text))
              WHERE id = $1 AND preferences->>'browserLanguage' IS DISTINCT FROM $2",
        )
        .bind(user.id)
        .bind(&lang)
        .execute(&state.db)
        .await;
    }
    let (ws_name, settings): (String, Value) =
        sqlx::query_as("SELECT name, settings FROM workspaces WHERE id = $1").bind(user.workspace_id).fetch_one(&state.db).await?;
    type Profile = (Option<String>, Option<String>, Option<String>, Value, Option<chrono::DateTime<chrono::Utc>>, bool, bool);
    let (title, locale, timezone, prefs, photo_at, must_change_password, verified): Profile =
        sqlx::query_as("SELECT title, locale, timezone, preferences, photo_at, must_change_password, email_verified_at IS NOT NULL FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&state.db)
            .await?;
    let employee_company_grant: bool =
        sqlx::query_scalar("SELECT COALESCE((SELECT can_create_company_meetings FROM employees WHERE user_id = $1 AND workspace_id = $2), false)")
            .bind(user.id)
            .bind(user.workspace_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);
    let meeting_policy = &settings["meetings"];
    let can_create_company_meetings =
        user.is_admin() || (!user.is_guest() && (meeting_policy["allowMemberCompanyMeetings"].as_bool().unwrap_or(true) || employee_company_grant));
    let can_create_project_meetings = user.is_admin() || (!user.is_guest() && meeting_policy["allowMemberProjectMeetings"].as_bool().unwrap_or(true));
    let wiki = crate::wikicraft::conn(&state, &user).await;
    let mut prefs = prefs;
    let personal_wiki = prefs.get("wikicraftToken").and_then(|v| v.as_str()).is_some_and(|t| !t.is_empty());
    if let Some(o) = prefs.as_object_mut() {
        o.remove("wikicraftToken");
    }
    let mut user_json = json!(user);
    user_json["photo"] = crate::photos::url(user.id, photo_at);
    Ok(Json(json!({
        "user": user_json,
        "canCreateProjects": super::projects::can_create_projects(&user, &settings),
        "adminOnlyProjectCreation": settings["adminOnlyProjectCreation"] == json!(true),
        "profile": {"title": title, "locale": locale, "timezone": timezone},
        "mustChangePassword": must_change_password,
        "emailVerified": verified,
        "canCreateCompanyMeetings": can_create_company_meetings,
        "canCreateProjectMeetings": can_create_project_meetings,
        "preferences": prefs,
        "workspace": {
            "id": user.workspace_id, "name": ws_name,
            "accentColor": settings["accentColor"], "defaultLanguage": settings["defaultLanguage"], "weekStart": settings["weekStart"],
            "retention": if user.is_admin() { settings["retention"].clone() } else { Value::Null },
            "uploads": settings["uploads"],
            "timer": {"rounding": crate::timers::settings(&settings).0, "reminderHours": crate::timers::settings(&settings).1},
            "timeZone": settings["timeZone"], "dateFormat": settings["dateFormat"],
            "meetings": settings["meetings"],
            // time: the currency of rates, and the day up to which time is closed (billed)
            "currency": settings["currency"], "timeClosedUntil": settings["timeClosedUntil"],
            "announcement": crate::features::announcement(&settings),
            "features": crate::features::all(&settings),
            "ai": crate::ai::available(&state, user.workspace_id).await,
            "aiSetup": if user.is_admin() { crate::ai::setup_json(&state) } else { Value::Null },
            "logo": crate::features::logo_url(&settings),
            "favicon": crate::features::favicon_url(&settings),
            "virusScanning": user.is_admin() && state.config.clamav_address.as_deref().is_some_and(|a| !a.is_empty()),
            "maxUploadMb": state.config.max_upload_mb,
        },
        "wikicraft": {
            "url": crate::wikicraft::base_url(&state),
            "connected": wiki.is_some(),
            "personal": personal_wiki,
        },
        "baseUrl": state.config.base(),
        // the workspace requires two-factor authentication and this person hasn't set it up
        "mustSetUpTwoFactor": enroll.is_some(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileUpdate {
    name: Option<String>,
    title: Option<String>,
    locale: Option<String>,
    timezone: Option<String>,
}

pub async fn update_profile(State(state): State<AppState>, CurrentUser(user): CurrentUser, Json(req): Json<ProfileUpdate>) -> ApiResult<StatusCode> {
    if let Some(n) = &req.name {
        let n = n.trim();
        if n.is_empty() {
            return Err(ApiError::bad("the name can't be empty"));
        }
        sqlx::query("UPDATE users SET name = $2 WHERE id = $1").bind(user.id).bind(n.chars().take(100).collect::<String>()).execute(&state.db).await?;
    }
    let clean = |s: &Option<String>| s.as_ref().map(|s| s.trim().chars().take(100).collect::<String>()).filter(|s| !s.is_empty());
    if req.title.is_some() {
        sqlx::query("UPDATE users SET title = $2 WHERE id = $1").bind(user.id).bind(clean(&req.title)).execute(&state.db).await?;
    }
    if req.locale.is_some() {
        sqlx::query("UPDATE users SET locale = $2 WHERE id = $1").bind(user.id).bind(clean(&req.locale)).execute(&state.db).await?;
    }
    if req.timezone.is_some() {
        sqlx::query("UPDATE users SET timezone = $2 WHERE id = $1").bind(user.id).bind(clean(&req.timezone)).execute(&state.db).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordChange {
    current: String,
    new_password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    headers: HeaderMap,
    Json(req): Json<PasswordChange>,
) -> ApiResult<StatusCode> {
    if !crate::sso::passwords_enabled(&state) {
        return Err(ApiError::bad("password sign-in is turned off; use single sign-on"));
    }
    validate_strong_password(&req.new_password)?;
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1").bind(user.id).fetch_one(&state.db).await?;
    let key = format!("password:{}", user.id);
    if !crate::auth::login_allowed(&state, &key).await {
        return Err(ApiError::bad("too many wrong passwords, try again in 15 minutes"));
    }
    if !match hash {
        Some(h) => verify_password(req.current, h).await,
        None => false,
    } {
        crate::auth::record_login_failure(&state, &key).await;
        return Err(ApiError::Denied("the current password isn't right".into()));
    }
    let new_hash = hash_password(req.new_password).await?;
    sqlx::query("UPDATE users SET password_hash = $2, must_change_password = false WHERE id = $1").bind(user.id).bind(new_hash).execute(&state.db).await?;
    // other sessions end
    if let Some(t) = session_token(&headers) {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2").bind(user.id).bind(token_hash(t)).execute(&state.db).await?;
    }
    audit(&state, user.workspace_id, Some(user.id), "auth.password_changed", None, json!({})).await;
    Ok(StatusCode::NO_CONTENT)
}

fn is_hex_color(s: &str) -> bool {
    let Some(hex) = s.strip_prefix('#') else { return false };
    (hex.len() == 3 || hex.len() == 6) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

const SIDEBAR_COLOR_KEYS: [&str; 8] = ["bg", "text", "activeBg", "activeText", "icon", "hoverBg", "hoverText", "border"];

fn validate_sidebar_appearance(v: &Value) -> ApiResult<Value> {
    if v.is_null() {
        return Ok(Value::Null);
    }
    let obj = v.as_object().ok_or_else(|| ApiError::bad("sidebarAppearance must be an object or null"))?;
    let mut clean = serde_json::Map::new();
    for (k, val) in obj {
        if !SIDEBAR_COLOR_KEYS.contains(&k.as_str()) {
            return Err(ApiError::bad(format!("unknown sidebarAppearance color key: {k}")));
        }
        if val.is_null() {
            continue;
        }
        let s = val.as_str().map(str::trim).ok_or_else(|| ApiError::bad(format!("sidebarAppearance.{k} must be a hex color")))?;
        if s.is_empty() {
            continue;
        }
        if !is_hex_color(s) {
            return Err(ApiError::bad(format!("sidebarAppearance.{k} must be a hex color like #111315")));
        }
        clean.insert(k.clone(), json!(s.to_ascii_lowercase()));
    }
    if clean.is_empty() { Ok(Value::Null) } else { Ok(Value::Object(clean)) }
}

/// Merges preferences (theme, sidebarAppearance, muted notification kinds, notification e-mails,
/// board options, WikiCraft token).
pub async fn put_preferences(State(state): State<AppState>, CurrentUser(user): CurrentUser, Json(req): Json<Value>) -> ApiResult<StatusCode> {
    let obj = req.as_object().ok_or_else(|| ApiError::bad("preferences must be an object"))?;
    if serde_json::to_string(&req).map(|s| s.len()).unwrap_or(0) > 20_000 {
        return Err(ApiError::bad("too many preferences"));
    }
    if let Some(v) = obj.get("email")
        && !v.is_null()
        && !matches!(v.as_str(), Some("off" | "instant" | "digest"))
    {
        return Err(ApiError::bad("email must be off, instant or digest"));
    }
    if let Some(t) = obj.get("wikicraftToken").and_then(|v| v.as_str())
        && !t.is_empty()
        && !t.starts_with("wct_")
    {
        return Err(ApiError::bad("WikiCraft tokens start with wct_ (create one in WikiCraft under Profile → API tokens)"));
    }
    let validated_sidebar = match obj.get("sidebarAppearance") {
        Some(v) => Some(validate_sidebar_appearance(v)?),
        None => None,
    };
    let mut cur: Value = sqlx::query_scalar("SELECT preferences FROM users WHERE id = $1").bind(user.id).fetch_one(&state.db).await?;
    if let Some(c) = cur.as_object_mut() {
        for (k, v) in obj {
            if k == "sidebarAppearance" {
                continue;
            }
            if v.is_null() {
                c.remove(k);
            } else {
                c.insert(k.clone(), v.clone());
            }
        }
        if let Some(sb) = validated_sidebar {
            if sb.is_null() {
                c.remove("sidebarAppearance");
            } else {
                c.insert("sidebarAppearance".to_string(), sb);
            }
        }
    }
    sqlx::query("UPDATE users SET preferences = $2 WHERE id = $1").bind(user.id).bind(cur).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_tokens(State(state): State<AppState>, SessionUser(user): SessionUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(Uuid, String, String, chrono::DateTime<chrono::Utc>, Option<chrono::DateTime<chrono::Utc>>, Option<chrono::DateTime<chrono::Utc>>)> =
        sqlx::query_as("SELECT id, name, scope, created_at, expires_at, last_used_at FROM api_tokens WHERE user_id = $1 ORDER BY created_at DESC")
            .bind(user.id)
            .fetch_all(&state.db)
            .await?;
    Ok(Json(json!(
        rows.into_iter()
            .map(|(id, name, scope, created, expires, used)| json!({"id": id, "name": name, "scope": scope, "createdAt": created, "expiresAt": expires, "lastUsedAt": used}))
            .collect::<Vec<_>>()
    )))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewToken {
    name: String,
    /// read | write
    scope: Option<String>,
    expires_in_days: Option<i64>,
}

pub async fn create_token(State(state): State<AppState>, SessionUser(user): SessionUser, Json(req): Json<NewToken>) -> ApiResult<(StatusCode, Json<Value>)> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad("give the token a name"));
    }
    let scope = match req.scope.as_deref() {
        None | Some("write") => "write",
        Some("read") => "read",
        _ => return Err(ApiError::bad("scope must be read or write")),
    };
    let token = format!("{API_TOKEN_PREFIX}{}", random_token());
    let id = new_id();
    sqlx::query(
        "INSERT INTO api_tokens (id, user_id, name, token_hash, scope, expires_at) VALUES ($1, $2, $3, $4, $5, CASE WHEN $6::int IS NULL THEN NULL ELSE now() + make_interval(days => $6) END)",
    )
    .bind(id)
    .bind(user.id)
    .bind(name)
    .bind(token_hash(&token))
    .bind(scope)
    .bind(req.expires_in_days.map(|d| d.clamp(1, 3650) as i32))
    .execute(&state.db)
    .await?;
    audit(&state, user.workspace_id, Some(user.id), "token.created", Some(name.to_string()), json!({"scope": scope})).await;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "token": token }))))
}

pub async fn delete_token(State(state): State<AppState>, SessionUser(user): SessionUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    sqlx::query("DELETE FROM api_tokens WHERE id = $1 AND user_id = $2").bind(id).bind(user.id).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Creates a one-time link (invitation or password reset), valid for 7 days.
pub async fn user_link(state: &AppState, user: Uuid, kind: &str) -> ApiResult<String> {
    user_link_valid(state, user, kind, 7 * 24).await
}

/// Creates a one-time link valid for `hours`; it replaces the person's earlier link of that kind.
pub async fn user_link_valid(state: &AppState, user: Uuid, kind: &str, hours: i32) -> ApiResult<String> {
    let mut tx = state.db.begin().await?;
    let url = user_link_tx(&mut tx, state, user, kind, hours).await?;
    tx.commit().await?;
    Ok(url)
}

/// Creates a one-time link valid for `hours` inside an existing transaction.
pub(crate) async fn user_link_tx(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, state: &AppState, user: Uuid, kind: &str, hours: i32) -> ApiResult<String> {
    let token = random_token();
    sqlx::query("DELETE FROM user_links WHERE user_id = $1 AND kind = $2").bind(user).bind(kind).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO user_links (token_hash, user_id, kind, expires_at) VALUES ($1, $2, $3, now() + make_interval(hours => $4))")
        .bind(token_hash(&token))
        .bind(user)
        .bind(kind)
        .bind(hours)
        .execute(&mut **tx)
        .await?;
    Ok(format!("{}/welcome?token={token}", state.config.base()))
}

/// Creates a 24-hour e-mail verification link, replacing any earlier verification link.
pub async fn verification_link(state: &AppState, user: Uuid) -> ApiResult<String> {
    let mut tx = state.db.begin().await?;
    let url = verification_link_tx(&mut tx, state, user).await?;
    tx.commit().await?;
    Ok(url)
}

async fn verification_link_tx(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, state: &AppState, user: Uuid) -> ApiResult<String> {
    let token = random_token();
    sqlx::query("DELETE FROM user_links WHERE user_id = $1 AND kind = 'verify'").bind(user).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO user_links (token_hash, user_id, kind, expires_at) VALUES ($1, $2, 'verify', now() + interval '24 hours')")
        .bind(token_hash(&token))
        .bind(user)
        .execute(&mut **tx)
        .await?;
    Ok(format!("{}/verify-email?token={token}", state.config.base()))
}

/// Replaces the user's verification token and, when SMTP is configured, queues the verification
/// e-mail in the same transaction so the previous link is never lost if queueing fails.
async fn issue_verification(state: &AppState, workspace: Uuid, user: Uuid, email: &str, name: &str) -> ApiResult<bool> {
    let mut tx = state.db.begin().await?;
    let url = verification_link_tx(&mut tx, state, user).await?;
    let queued = if state.mailer.enabled() {
        let mail = super::email::build_verification_mail(state, workspace, email, name, &url).await;
        crate::mail::insert(&mut *tx, &mail, None).await?;
        true
    } else {
        tracing::info!(user = %user, "e-mail not configured; verification link not sent");
        false
    };
    tx.commit().await?;
    Ok(queued)
}

#[derive(Deserialize)]
pub struct LinkQuery {
    token: String,
}

pub async fn link_info(State(state): State<AppState>, Query(q): Query<LinkQuery>) -> ApiResult<Json<Value>> {
    let token = q.token.trim();
    if token.is_empty() {
        return Err(ApiError::bad("this link is incomplete"));
    }
    let row: Option<(String, String, Option<String>, String, String)> = sqlx::query_as(
        "SELECT l.kind, u.name, u.email, w.name, u.role FROM user_links l JOIN users u ON u.id = l.user_id JOIN workspaces w ON w.id = u.workspace_id
          WHERE l.token_hash = $1 AND l.kind IN ('invite', 'reset') AND l.expires_at > now()
            AND u.status <> 'deactivated' AND (l.kind <> 'invite' OR u.status = 'invited')",
    )
    .bind(token_hash(token))
    .fetch_optional(&state.db)
    .await?;
    let (kind, name, email, ws, role) = row.ok_or_else(|| ApiError::bad("this link has expired or was already used"))?;
    Ok(Json(json!({"kind": kind, "name": name, "email": email, "workspace": ws, "role": role})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkAccept {
    token: String,
    password: String,
    confirm_password: Option<String>,
    name: Option<String>,
}

pub async fn link_accept(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<LinkAccept>) -> ApiResult<Response> {
    // single sign-on only: invited people join by signing in with their provider
    if !crate::sso::passwords_enabled(&state) {
        return Err(ApiError::bad("password sign-in is turned off; sign in with single sign-on instead"));
    }
    let token = req.token.trim();
    if token.is_empty() {
        return Err(ApiError::bad("this link is incomplete"));
    }
    validate_strong_password(&req.password)?;
    if let Some(confirm) = req.confirm_password.as_deref()
        && confirm != req.password
    {
        return Err(ApiError::bad("the passwords don't match"));
    }
    let hash = hash_password(req.password).await?;
    let mut tx = state.db.begin().await?;
    let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "DELETE FROM user_links l USING users u WHERE l.token_hash = $1 AND l.kind IN ('invite', 'reset') AND l.expires_at > now()
           AND u.id = l.user_id AND u.status <> 'deactivated' AND (l.kind <> 'invite' OR u.status = 'invited')
         RETURNING u.id, u.workspace_id, l.kind",
    )
    .bind(token_hash(token))
    .fetch_optional(&mut *tx)
    .await?;
    let (uid, ws, kind) = row.ok_or_else(|| ApiError::bad("this link has expired or was already used"))?;
    let updated = sqlx::query(
        "UPDATE users SET password_hash = $2, status = 'active', name = COALESCE(NULLIF($3, ''), name),
                email_verified_at = COALESCE(email_verified_at, now()), must_change_password = false
          WHERE id = $1 AND (status = 'invited' OR $4 = 'reset')",
    )
    .bind(uid)
    .bind(hash)
    .bind(req.name.as_deref().map(str::trim).unwrap_or(""))
    .bind(&kind)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::bad("this link has expired or was already used"));
    }
    sqlx::query("DELETE FROM user_links WHERE user_id = $1 AND kind = $2").bind(uid).bind(&kind).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = $1").bind(uid).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(&state, ws, Some(uid), "auth.link_used", None, json!({"kind": kind})).await;
    // a reset link alone doesn't get past two-factor authentication: the second step follows on /login?mfa=1
    if let Some(step) = crate::mfa::second_step_cookie(&state, uid, None).await? {
        return Ok(([(header::SET_COOKIE, step)], Json(json!({ "mfaRequired": true }))).into_response());
    }
    let cookie = create_session(&state, uid, &headers).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_appearance_validation() {
        assert_eq!(validate_sidebar_appearance(&Value::Null).unwrap(), Value::Null);
        assert_eq!(validate_sidebar_appearance(&json!({})).unwrap(), Value::Null);
        let ok = validate_sidebar_appearance(&json!({"bg": "#0D0D0F", "text": "#fff", "activeBg": "", "border": null})).unwrap();
        assert_eq!(ok, json!({"bg": "#0d0d0f", "text": "#fff"}));
        assert!(validate_sidebar_appearance(&json!("not-an-object")).is_err());
        assert!(validate_sidebar_appearance(&json!({"unknown": "#111111"})).is_err());
        assert!(validate_sidebar_appearance(&json!({"bg": "red"})).is_err());
        assert!(validate_sidebar_appearance(&json!({"bg": "#12345"})).is_err());
        assert!(validate_sidebar_appearance(&json!({"bg": "url(x)"})).is_err());
    }
}
