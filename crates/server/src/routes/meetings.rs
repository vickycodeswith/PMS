//! Meeting Minutes (MoM): general company meetings and project meetings with a notebook of
//! discussions, decisions, action items, participants, attachments and an audit trail.
//!
//! API timestamps are returned both as UTC (`startAt` / `endAt`) and in the workspace's time zone
//! (`date`, `startTime`, `endTime`, `endDate`). Input accepts the local fields so a meeting entered
//! as 10:00–11:30 stays 10:00–11:30 across daylight-saving changes. `endTime < startTime` means
//! the meeting crosses midnight into the next day unless an explicit `endDate` says otherwise.

use std::collections::HashSet;

use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Days, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use object_store::ObjectStoreExt;
use object_store::path::Path as ObjPath;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::access::{self, Role};
use crate::app::{AppState, audit, new_id};
use crate::auth::{CurrentUser, User};
use crate::error::{ApiError, ApiResult};

const MEETING_COLS: &str = "id, project_id, organization_id, meeting_type, title, description, location, room_number, start_at, end_at, organizer_id, status, mom_notes, recording_url, mom_saved_at, mom_saved_by, created_by, created_at, updated_at";

#[derive(Debug, Clone, sqlx::FromRow)]
struct MeetingRow {
    id: Uuid,
    project_id: Option<Uuid>,
    organization_id: Option<Uuid>,
    meeting_type: String,
    title: String,
    description: Option<String>,
    location: Option<String>,
    room_number: Option<String>,
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
    organizer_id: Option<Uuid>,
    status: String,
    mom_notes: Option<String>,
    recording_url: Option<String>,
    mom_saved_at: Option<DateTime<Utc>>,
    mom_saved_by: Option<Uuid>,
    created_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Workspace policy for meeting creation and minute editing, stored under `settings.meetings`.
#[derive(Debug, Clone, Copy)]
struct MeetingPolicy {
    allow_member_company: bool,
    allow_member_project: bool,
    allow_participant_minutes: bool,
}

fn parse_policy(settings: &Value) -> MeetingPolicy {
    let m = &settings["meetings"];
    MeetingPolicy {
        allow_member_company: m.get("allowMemberCompanyMeetings").and_then(Value::as_bool).unwrap_or(true),
        allow_member_project: m.get("allowMemberProjectMeetings").and_then(Value::as_bool).unwrap_or(true),
        allow_participant_minutes: m.get("allowParticipantMinutes").and_then(Value::as_bool).unwrap_or(true),
    }
}

/// Validates `settings.meetings` as sent by an administrator.
pub fn check_settings(v: &Value) -> ApiResult<Value> {
    let o = v.as_object().ok_or_else(|| ApiError::bad("meetings must be an object"))?;
    let mut out = Map::new();
    for (k, val) in o {
        if !["allowMemberCompanyMeetings", "allowMemberProjectMeetings", "allowParticipantMinutes"].contains(&k.as_str()) {
            return Err(ApiError::bad(format!("unknown meeting policy {k}")));
        }
        let b = val.as_bool().ok_or_else(|| ApiError::bad(format!("{k} is true or false")))?;
        out.insert(k.clone(), json!(b));
    }
    Ok(Value::Object(out))
}

async fn workspace_tz(state: &AppState, workspace: Uuid) -> Tz {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT settings->>'timeZone' FROM workspaces WHERE id = $1").bind(workspace).fetch_optional(&state.db).await.ok().flatten();
    raw.and_then(|s| s.parse::<Tz>().ok()).unwrap_or(chrono_tz::UTC)
}

fn parse_date_value(v: Option<&Value>, field: &str) -> ApiResult<Option<NaiveDate>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => {
            NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map(Some).map_err(|_| ApiError::bad(format!("{field} must be a date (YYYY-MM-DD)")))
        }
        Some(_) => Err(ApiError::bad(format!("{field} must be a date (YYYY-MM-DD)"))),
    }
}

fn parse_clock_value(v: Option<&Value>, field: &str) -> ApiResult<Option<NaiveTime>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => {
            let parts: Vec<&str> = s.trim().split(':').collect();
            if parts.len() < 2 || parts.len() > 3 {
                return Err(ApiError::bad(format!("{field} must be a time (HH:MM)")));
            }
            let h: u32 = parts[0].parse().map_err(|_| ApiError::bad(format!("{field} must be a time (HH:MM)")))?;
            let m: u32 = parts[1].parse().map_err(|_| ApiError::bad(format!("{field} must be a time (HH:MM)")))?;
            let sec: u32 =
                parts.get(2).map(|p| p.parse::<u32>().map_err(|_| ApiError::bad(format!("{field} must be a time (HH:MM)")))).transpose()?.unwrap_or(0);
            NaiveTime::from_hms_opt(h, m, sec).map(Some).ok_or_else(|| ApiError::bad(format!("{field} must be a valid time (HH:MM)")))
        }
        Some(_) => Err(ApiError::bad(format!("{field} must be a time (HH:MM)"))),
    }
}

fn parse_ts_value(v: Option<&Value>, field: &str) -> ApiResult<Option<DateTime<Utc>>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => DateTime::parse_from_rfc3339(s.trim())
            .map(|d| Some(d.with_timezone(&Utc)))
            .map_err(|_| ApiError::bad(format!("{field} must be a date and time (RFC 3339)"))),
        Some(_) => Err(ApiError::bad(format!("{field} must be a date and time (RFC 3339)"))),
    }
}

fn local_to_utc(tz: Tz, date: NaiveDate, time: NaiveTime, what: &str) -> ApiResult<DateTime<Utc>> {
    let naive = date.and_time(time);
    match tz.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => Ok(dt.with_timezone(&Utc)),
        chrono::LocalResult::Ambiguous(a, b) => Ok(a.min(b).with_timezone(&Utc)),
        chrono::LocalResult::None => {
            Err(ApiError::bad(format!("the {what} time does not exist in the workspace time zone on that day (daylight saving change)")))
        }
    }
}

fn validate_duration(start_at: DateTime<Utc>, end_at: DateTime<Utc>) -> ApiResult<()> {
    if end_at <= start_at {
        return Err(ApiError::bad("the end time must be after the start time"));
    }
    if (end_at - start_at).num_seconds() > 7 * 24 * 3600 {
        return Err(ApiError::bad("a meeting can be at most seven days long"));
    }
    Ok(())
}

fn normalize_meeting_type(v: &str) -> ApiResult<String> {
    match v.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "project" | "project_meeting" => Ok("project".into()),
        "company" | "general" | "general_company" | "general_company_meeting" | "company_meeting" => Ok("company".into()),
        other => Err(ApiError::bad(format!("meetingType must be Project Meeting or General Company Meeting, not {other}"))),
    }
}

fn normalize_status(v: &str) -> ApiResult<String> {
    match v.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "scheduled" | "planned" | "upcoming" => Ok("scheduled".into()),
        "in_progress" | "inprogress" | "ongoing" => Ok("in_progress".into()),
        "completed" | "done" => Ok("completed".into()),
        "cancelled" | "canceled" => Ok("cancelled".into()),
        other => Err(ApiError::bad(format!("status must be Scheduled, In progress, Completed or Cancelled, not {other}"))),
    }
}

fn normalize_attendance(v: &str) -> ApiResult<String> {
    match v.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "invited" => Ok("invited".into()),
        "accepted" => Ok("accepted".into()),
        "declined" => Ok("declined".into()),
        "attended" => Ok("attended".into()),
        "absent" => Ok("absent".into()),
        other => Err(ApiError::bad(format!("attendance must be Invited, Accepted, Declined, Attended or Absent, not {other}"))),
    }
}

fn normalize_priority(v: &str) -> ApiResult<String> {
    match v.trim().to_ascii_lowercase().as_str() {
        "low" | "medium" | "high" | "urgent" => Ok(v.trim().to_ascii_lowercase()),
        other => Err(ApiError::bad(format!("priority must be low, medium, high or urgent, not {other}"))),
    }
}

fn normalize_action_status(v: &str) -> ApiResult<String> {
    match v.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "open" | "todo" => Ok("open".into()),
        "in_progress" | "inprogress" => Ok("in_progress".into()),
        "completed" | "done" => Ok("completed".into()),
        "cancelled" | "canceled" => Ok("cancelled".into()),
        other => Err(ApiError::bad(format!("action status must be Open, In progress, Completed or Cancelled, not {other}"))),
    }
}

fn clean_opt_text(v: Option<&Value>, field: &str, max: usize) -> ApiResult<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.chars().count() > max {
                return Err(ApiError::bad(format!("{field} is {max} characters at most")));
            }
            Ok(if t.is_empty() { None } else { Some(t.to_string()) })
        }
        Some(_) => Err(ApiError::bad(format!("{field} must be text"))),
    }
}

fn required_title(v: Option<&Value>, field: &str) -> ApiResult<String> {
    let t = v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| ApiError::bad(format!("{field} is required")))?;
    if t.chars().count() > 300 {
        return Err(ApiError::bad(format!("{field} is 300 characters at most")));
    }
    Ok(t.to_string())
}

fn parse_uuid_opt(v: Option<&Value>, field: &str) -> ApiResult<Option<Uuid>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => s.trim().parse::<Uuid>().map(Some).map_err(|_| ApiError::bad(format!("{field} must be an id"))),
        Some(_) => Err(ApiError::bad(format!("{field} must be an id"))),
    }
}

fn parse_uuid_list(v: Option<&Value>, field: &str) -> ApiResult<Vec<Uuid>> {
    let Some(v) = v else { return Ok(Vec::new()) };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let arr = v.as_array().ok_or_else(|| ApiError::bad(format!("{field} must be a list of ids")))?;
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = HashSet::new();
    for item in arr {
        let id = item.as_str().and_then(|s| s.parse::<Uuid>().ok()).ok_or_else(|| ApiError::bad(format!("{field} must be a list of ids")))?;
        if seen.insert(id) {
            out.push(id);
        }
    }
    Ok(out)
}

async fn validate_user_ids(state: &AppState, workspace: Uuid, ids: &[Uuid]) -> ApiResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let found: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE workspace_id = $1 AND status = 'active' AND id = ANY($2)")
        .bind(workspace)
        .bind(ids)
        .fetch_all(&state.db)
        .await?;
    if found.len() != ids.len() {
        return Err(ApiError::bad("one of the selected people isn't an active member of this workspace"));
    }
    Ok(())
}

async fn validate_user(state: &AppState, workspace: Uuid, id: Uuid) -> ApiResult<()> {
    validate_user_ids(state, workspace, &[id]).await
}

fn validate_recording_url(v: Option<&Value>) -> ApiResult<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.chars().count() > 1000 {
                return Err(ApiError::bad("recordingUrl is 1000 characters at most"));
            }
            let parsed = reqwest::Url::parse(trimmed).map_err(|_| ApiError::bad("recordingUrl must be a valid http:// or https:// URL"))?;
            if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none_or(str::is_empty) {
                return Err(ApiError::bad("recordingUrl must be a valid http:// or https:// URL"));
            }
            Ok(Some(trimmed.to_string()))
        }
        Some(_) => Err(ApiError::bad("recordingUrl must be a URL")),
    }
}

async fn validate_organization(state: &AppState, workspace: Uuid, org_id: Uuid, require_active: bool) -> ApiResult<()> {
    let row: Option<(bool,)> = sqlx::query_as("SELECT archived_at IS NOT NULL FROM organizations WHERE id = $1 AND workspace_id = $2")
        .bind(org_id)
        .bind(workspace)
        .fetch_optional(&state.db)
        .await?;
    match row {
        None => Err(ApiError::bad("the selected organization doesn't exist in this workspace")),
        Some((true,)) if require_active => Err(ApiError::bad("the selected organization is archived")),
        Some(_) => Ok(()),
    }
}

async fn lock_meeting_schedule(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, workspace: Uuid) -> ApiResult<()> {
    let key = (workspace.as_u128() ^ (workspace.as_u128() >> 64)) as i64;
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(key).execute(&mut **tx).await?;
    Ok(())
}

async fn check_room_conflict(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace: Uuid,
    tz: Tz,
    room: Option<&str>,
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
    exclude: Option<Uuid>,
) -> ApiResult<()> {
    let Some(room) = room.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(()) };
    let conflict: Option<(String, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT title, start_at, end_at FROM meetings
          WHERE workspace_id = $1 AND status <> 'cancelled' AND lower(COALESCE(room_number, '')) = lower($2)
            AND ($3::uuid IS NULL OR id <> $3)
            AND start_at < $5 AND end_at > $4
          ORDER BY start_at LIMIT 1",
    )
    .bind(workspace)
    .bind(room)
    .bind(exclude)
    .bind(start_at)
    .bind(end_at)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some((title, s, e)) = conflict {
        let sl = s.with_timezone(&tz);
        let el = e.with_timezone(&tz);
        return Err(ApiError::Conflict(format!(
            "Room {room} is already booked for \"{title}\" ({}–{} on {})",
            sl.format("%H:%M"),
            el.format("%H:%M"),
            sl.format("%Y-%m-%d")
        )));
    }
    Ok(())
}

async fn check_participant_conflicts(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace: Uuid,
    tz: Tz,
    user_ids: &[Uuid],
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
    exclude: Option<Uuid>,
) -> ApiResult<()> {
    if user_ids.is_empty() {
        return Ok(());
    }
    let conflict: Option<(String, String, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT u.name, m.title, m.start_at, m.end_at
           FROM meeting_participants mp
           JOIN meetings m ON m.id = mp.meeting_id
           JOIN users u ON u.id = mp.user_id
          WHERE m.workspace_id = $1 AND m.status <> 'cancelled'
            AND mp.user_id = ANY($2)
            AND mp.added_after_meeting = false
            AND ($3::uuid IS NULL OR m.id <> $3)
            AND m.start_at < $5 AND m.end_at > $4
          ORDER BY lower(u.name), m.start_at LIMIT 1",
    )
    .bind(workspace)
    .bind(user_ids)
    .bind(exclude)
    .bind(start_at)
    .bind(end_at)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some((name, title, s, e)) = conflict {
        let sl = s.with_timezone(&tz);
        let el = e.with_timezone(&tz);
        return Err(ApiError::Conflict(format!(
            "{name} is already in \"{title}\" ({}–{} on {})",
            sl.format("%H:%M"),
            el.format("%H:%M"),
            sl.format("%Y-%m-%d")
        )));
    }
    Ok(())
}

fn safe_meeting_url(base: &str, data: &Value) -> String {
    let base = base.trim_end_matches('/');
    if let Some(id) = data["meetingId"].as_str().and_then(|s| Uuid::parse_str(s.trim()).ok()) {
        return format!("{base}/meetings/{id}");
    }
    if let Some(path) = data["url"].as_str().map(str::trim)
        && let Some(raw_id) = path.strip_prefix("/meetings/")
        && let Ok(id) = Uuid::parse_str(raw_id)
    {
        return format!("{base}/meetings/{id}");
    }
    format!("{base}/meetings")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MuteDecision {
    Notify,
    SkipAll,
    SkipEmail,
}

fn classify_mute_lookup<E>(result: Result<Option<bool>, E>) -> MuteDecision {
    match result {
        Ok(Some(false)) => MuteDecision::Notify,
        Ok(Some(true)) => MuteDecision::SkipAll,
        Ok(None) | Err(_) => MuteDecision::SkipEmail,
    }
}

async fn notify_meeting_users(state: &AppState, workspace: Uuid, actor: Uuid, recipients: impl IntoIterator<Item = Uuid>, kind: &str, data: Value) {
    let mut seen = HashSet::new();
    let should_email = state.mailer.enabled() && matches!(kind, "meeting_invited" | "meeting_updated" | "meeting_tagged");
    let (actor_name, ws_name): (String, String) = if should_email {
        let a = match sqlx::query_scalar::<_, String>("SELECT name FROM users WHERE id = $1").bind(actor).fetch_optional(&state.db).await {
            Ok(Some(name)) if !name.trim().is_empty() => name,
            Ok(_) => {
                tracing::warn!(actor = %actor, workspace = %workspace, kind = %kind, "meeting notification actor name missing; using fallback");
                "PMS".into()
            }
            Err(err) => {
                tracing::warn!(actor = %actor, workspace = %workspace, kind = %kind, error = %err, "failed to look up meeting notification actor name");
                "PMS".into()
            }
        };
        let w = match sqlx::query_scalar::<_, String>("SELECT name FROM workspaces WHERE id = $1").bind(workspace).fetch_optional(&state.db).await {
            Ok(Some(name)) if !name.trim().is_empty() => name,
            Ok(_) => {
                tracing::warn!(workspace = %workspace, kind = %kind, "meeting notification workspace name missing; using fallback");
                "PMS".into()
            }
            Err(err) => {
                tracing::warn!(workspace = %workspace, kind = %kind, error = %err, "failed to look up meeting notification workspace name");
                "PMS".into()
            }
        };
        (a, w)
    } else {
        (String::new(), String::new())
    };
    for uid in recipients {
        if uid == actor || !seen.insert(uid) {
            continue;
        }
        let mute_res = sqlx::query_scalar::<_, bool>("SELECT COALESCE((preferences->'muted') ? $2, false) FROM users WHERE id = $1 AND workspace_id = $3")
            .bind(uid)
            .bind(kind)
            .bind(workspace)
            .fetch_optional(&state.db)
            .await;
        if let Err(ref err) = mute_res {
            tracing::warn!(user = %uid, workspace = %workspace, kind = %kind, error = %err, "failed to check meeting notification mute preference; skipping email");
        }
        let allow_email = match classify_mute_lookup(mute_res) {
            MuteDecision::Notify => true,
            MuteDecision::SkipAll => continue,
            MuteDecision::SkipEmail => false,
        };
        let ok = sqlx::query("INSERT INTO notifications (id, user_id, issue_id, actor_id, kind, data, emailed_at) VALUES ($1, $2, NULL, $3, $4, $5, now())")
            .bind(new_id())
            .bind(uid)
            .bind(actor)
            .bind(kind)
            .bind(&data)
            .execute(&state.db)
            .await
            .is_ok();
        if ok {
            let mut e = crate::events::Event::new(workspace, "notification");
            e.user_id = Some(uid);
            crate::events::publish(state, e).await;

            if should_email && allow_email {
                let row: Option<(String, Option<String>, Option<String>, String)> =
                    match sqlx::query_as("SELECT name, email, preferences->>'email', status FROM users WHERE id = $1 AND workspace_id = $2")
                        .bind(uid)
                        .bind(workspace)
                        .fetch_optional(&state.db)
                        .await
                    {
                        Ok(r) => r,
                        Err(err) => {
                            tracing::warn!(user = %uid, workspace = %workspace, kind = %kind, error = %err, "failed to look up meeting email recipient");
                            None
                        }
                    };
                if let Some((r_name, Some(r_email), pref_email, status)) = row
                    && status == "active"
                    && !r_email.trim().is_empty()
                    && pref_email.as_deref() != Some("off")
                {
                    let title = data["title"].as_str().unwrap_or("Meeting");
                    let date = data["date"].as_str().unwrap_or("");
                    let start = data["startTime"].as_str().unwrap_or("");
                    let end = data["endTime"].as_str().unwrap_or("");
                    let room = data["roomNumber"].as_str();
                    let org = data["organization"].as_str();
                    let msg = data["message"].as_str();
                    let full_url = safe_meeting_url(state.config.base(), &data);
                    let (subject, text, html) =
                        crate::mail::meeting_mail(kind, &r_name, &actor_name, &ws_name, title, date, start, end, room, org, msg, &full_url);
                    let mail = crate::mail::Mail { to: r_email, subject, text, html, purpose: "notification" };
                    if let Err(err) = crate::mail::queue(state, &mail).await {
                        tracing::warn!(user = %uid, workspace = %workspace, kind = %kind, error = %err, "failed to queue meeting email");
                    }
                }
            }
        }
    }
}

async fn meeting_notification_payload(
    state: &AppState,
    tz: Tz,
    id: Uuid,
    title: &str,
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
    room_number: Option<&str>,
    org_id: Option<Uuid>,
    extra: Option<&str>,
) -> Value {
    let org_name: Option<String> = match org_id {
        Some(oid) => sqlx::query_scalar("SELECT name FROM organizations WHERE id = $1").bind(oid).fetch_optional(&state.db).await.ok().flatten(),
        None => None,
    };
    let s = start_at.with_timezone(&tz);
    let e = end_at.with_timezone(&tz);
    let mut d = json!({
        "meetingId": id,
        "title": title,
        "date": s.format("%Y-%m-%d").to_string(),
        "startTime": s.format("%H:%M").to_string(),
        "endTime": e.format("%H:%M").to_string(),
        "roomNumber": room_number,
        "organization": org_name,
        "url": format!("/meetings/{id}"),
    });
    if let Some(msg) = extra {
        d["message"] = json!(msg);
    }
    d
}

pub(crate) async fn record_event(state: &AppState, meeting: Uuid, actor: Option<Uuid>, action: &str, data: Value) {
    let _ = sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(meeting)
        .bind(actor)
        .bind(action)
        .bind(data)
        .execute(&state.db)
        .await;
}

struct Access {
    row: MeetingRow,
    participant: bool,
    policy: MeetingPolicy,
    can_manage: bool,
    can_minutes: bool,
    can_contribute: bool,
}

fn can_user_contribute(role: &str, status: &str, has_meeting_access: bool) -> bool {
    status == "active" && matches!(role, "owner" | "admin" | "member") && has_meeting_access
}

fn can_modify_contribution(can_contribute: bool, author_id: Uuid, user_id: Uuid) -> bool {
    can_contribute && author_id == user_id
}

async fn meeting_access(state: &AppState, user: &User, id: Uuid) -> ApiResult<Access> {
    let row: Option<MeetingRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {MEETING_COLS} FROM meetings WHERE id = $1 AND workspace_id = $2")))
        .bind(id)
        .bind(user.workspace_id)
        .fetch_optional(&state.db)
        .await?;
    let row = row.ok_or(ApiError::NotFound("meeting"))?;
    let settings: Value = sqlx::query_scalar("SELECT settings FROM workspaces WHERE id = $1").bind(user.workspace_id).fetch_one(&state.db).await?;
    let policy = parse_policy(&settings);
    let participant: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM meeting_participants WHERE meeting_id = $1 AND user_id = $2)")
        .bind(row.id)
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
    let project_role = match row.project_id {
        Some(pid) => access::role(state, user, pid).await?,
        None => Role::None,
    };
    let is_owner = row.organizer_id == Some(user.id) || row.created_by == Some(user.id);
    let visible = if user.is_admin() {
        true
    } else if user.is_guest() {
        if row.meeting_type == "company" { participant } else { participant || project_role >= Role::Viewer }
    } else {
        row.meeting_type == "company" || project_role >= Role::Viewer || participant || is_owner
    };
    if !visible {
        return Err(ApiError::NotFound("meeting"));
    }
    let can_manage = user.is_admin() || is_owner;
    let can_minutes =
        can_manage || (policy.allow_participant_minutes && participant && !user.is_guest() && (row.meeting_type == "company" || project_role >= Role::Viewer));
    let can_contribute = can_user_contribute(&user.role, &user.status, visible);
    Ok(Access { row, participant, policy, can_manage, can_minutes, can_contribute })
}

fn meeting_time_fields(start_at: DateTime<Utc>, end_at: DateTime<Utc>, tz: Tz) -> (String, String, String, String, i64, i64) {
    let s = start_at.with_timezone(&tz);
    let e = end_at.with_timezone(&tz);
    let seconds = (end_at - start_at).num_seconds();
    (
        s.date_naive().format("%Y-%m-%d").to_string(),
        s.time().format("%H:%M").to_string(),
        e.time().format("%H:%M").to_string(),
        e.date_naive().format("%Y-%m-%d").to_string(),
        seconds,
        seconds / 60,
    )
}

fn add_local_times(v: &mut serde_json::Map<String, Value>, start_at: DateTime<Utc>, end_at: DateTime<Utc>, tz: Tz) {
    let (date, start, end, end_date, seconds, minutes) = meeting_time_fields(start_at, end_at, tz);
    v.insert("date".into(), json!(date));
    v.insert("startTime".into(), json!(start));
    v.insert("endTime".into(), json!(end));
    v.insert("endDate".into(), json!(end_date));
    v.insert("durationSeconds".into(), json!(seconds));
    v.insert("durationMinutes".into(), json!(minutes));
    v.insert("startAt".into(), json!(start_at));
    v.insert("endAt".into(), json!(end_at));
}

async fn create_in_project(state: &AppState, user: &User, title: String, description: String, project_ref: &str) -> ApiResult<(Uuid, String, String)> {
    let mut map = Map::new();
    map.insert("projectKey".into(), json!(project_ref));
    map.insert("title".into(), json!(title));
    if !description.trim().is_empty() {
        map.insert("descriptionMarkdown".into(), json!(description));
    }
    let (_, Json(summary)) = super::issues::create(State(state.clone()), CurrentUser(user.clone()), Json(map)).await?;
    Ok((summary.id, summary.key, summary.title))
}

fn project_ref_from_body(req: &Value) -> Option<String> {
    req.get("projectKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| req.get("projectId").and_then(Value::as_str).and_then(|s| s.trim().parse::<Uuid>().ok()).map(|u| u.to_string()))
}

async fn employee_company_grant(state: &AppState, user: Uuid) -> bool {
    sqlx::query_scalar("SELECT COALESCE((SELECT can_create_company_meetings FROM employees WHERE user_id = $1), false)")
        .bind(user)
        .fetch_one(&state.db)
        .await
        .unwrap_or(false)
}

async fn resolve_project_for_meeting(state: &AppState, user: &User, project_ref: &str) -> ApiResult<Uuid> {
    let (p, _) = super::projects::by_key(state, user, project_ref, Role::Member).await?;
    Ok(p.id)
}

async fn check_company_create(state: &AppState, user: &User, policy: MeetingPolicy) -> ApiResult<()> {
    if user.is_admin() {
        return Ok(());
    }
    if user.is_guest() {
        return Err(ApiError::Denied("guests can't create meetings; ask an administrator to invite you to one".into()));
    }
    if !policy.allow_member_company && !employee_company_grant(state, user.id).await {
        return Err(ApiError::Denied("members can't create general company meetings in this workspace; ask an administrator".into()));
    }
    Ok(())
}

async fn check_project_create(user: &User, policy: MeetingPolicy) -> ApiResult<()> {
    if user.is_admin() {
        return Ok(());
    }
    if user.is_guest() {
        return Err(ApiError::Denied("guests can't create meetings; ask an administrator to invite you to one".into()));
    }
    if !policy.allow_member_project {
        return Err(ApiError::Denied("members can't create project meetings in this workspace; ask an administrator".into()));
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AvailabilityQuery {
    date: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    end_date: Option<String>,
    exclude_meeting_id: Option<String>,
}

/// `GET /meetings/availability` — lists active workspace employees (enriched from HR/employees)
/// with their availability status and room bookings for the requested meeting slot.
pub async fn availability(State(state): State<AppState>, CurrentUser(user): CurrentUser, Query(q): Query<AvailabilityQuery>) -> ApiResult<Json<Value>> {
    let tz = workspace_tz(&state, user.workspace_id).await;
    let date = parse_date_value(q.date.as_ref().map(|s| Value::String(s.clone())).as_ref(), "date")?;
    let start_time = parse_clock_value(q.start_time.as_ref().map(|s| Value::String(s.clone())).as_ref(), "startTime")?;
    let end_time = parse_clock_value(q.end_time.as_ref().map(|s| Value::String(s.clone())).as_ref(), "endTime")?;
    let exclude = match q.exclude_meeting_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(s.parse::<Uuid>().map_err(|_| ApiError::bad("excludeMeetingId must be an id"))?),
        None => None,
    };
    let window = match (date, start_time, end_time) {
        (Some(d), Some(st), Some(et)) => {
            let end_date = match parse_date_value(q.end_date.as_ref().map(|s| Value::String(s.clone())).as_ref(), "endDate")? {
                Some(ed) => ed,
                None if et < st => d.checked_add_days(Days::new(1)).ok_or_else(|| ApiError::bad("the meeting date is too far in the future"))?,
                None => d,
            };
            if end_date < d {
                return Err(ApiError::bad("the meeting can't end before the day it starts"));
            }
            let s = local_to_utc(tz, d, st, "start")?;
            let e = local_to_utc(tz, end_date, et, "end")?;
            validate_duration(s, e)?;
            Some((s, e))
        }
        _ => None,
    };

    #[derive(sqlx::FromRow)]
    struct EmpRow {
        id: Uuid,
        name: String,
        email: Option<String>,
        role: String,
        employee_number: Option<String>,
        department: Option<String>,
        designation: Option<String>,
        employment_status: Option<String>,
        has_profile: bool,
        hrm_external_id: Option<String>,
    }
    let people: Vec<EmpRow> = sqlx::query_as(
        "SELECT u.id, u.name, u.email, u.role,
                e.employee_number, e.department, e.designation, e.status AS employment_status,
                (e.id IS NOT NULL) AS has_profile, e.hrm_external_id
           FROM users u
           LEFT JOIN employees e ON e.user_id = u.id AND e.workspace_id = u.workspace_id
          WHERE u.workspace_id = $1 AND u.status = 'active' AND NOT (u.preferences ? 'removed')
          ORDER BY lower(u.name)",
    )
    .bind(user.workspace_id)
    .fetch_all(&state.db)
    .await?;

    let mut conflicts: std::collections::HashMap<Uuid, (Uuid, String, DateTime<Utc>, DateTime<Utc>, Option<String>)> = std::collections::HashMap::new();
    let mut booked_rooms: Vec<Value> = Vec::new();
    if let Some((start_at, end_at)) = window {
        let rows: Vec<(Uuid, Uuid, String, DateTime<Utc>, DateTime<Utc>, Option<String>)> = sqlx::query_as(
            "SELECT mp.user_id, m.id, m.title, m.start_at, m.end_at, m.room_number
               FROM meeting_participants mp
               JOIN meetings m ON m.id = mp.meeting_id
              WHERE m.workspace_id = $1 AND m.status <> 'cancelled' AND mp.added_after_meeting = false
                AND ($2::uuid IS NULL OR m.id <> $2)
                AND m.start_at < $4 AND m.end_at > $3
              ORDER BY m.start_at",
        )
        .bind(user.workspace_id)
        .bind(exclude)
        .bind(start_at)
        .bind(end_at)
        .fetch_all(&state.db)
        .await?;
        for (uid, mid, title, s, e, room) in rows {
            conflicts.entry(uid).or_insert((mid, title, s, e, room));
        }

        let rooms: Vec<(String, Uuid, String, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
            "SELECT room_number, id, title, start_at, end_at FROM meetings
              WHERE workspace_id = $1 AND status <> 'cancelled' AND room_number IS NOT NULL AND btrim(room_number) <> ''
                AND ($2::uuid IS NULL OR id <> $2)
                AND start_at < $4 AND end_at > $3
              ORDER BY lower(room_number), start_at",
        )
        .bind(user.workspace_id)
        .bind(exclude)
        .bind(start_at)
        .bind(end_at)
        .fetch_all(&state.db)
        .await?;
        booked_rooms = rooms
            .into_iter()
            .map(|(rn, mid, title, s, e)| {
                let sl = s.with_timezone(&tz);
                let el = e.with_timezone(&tz);
                json!({
                    "roomNumber": rn,
                    "meetingId": mid,
                    "title": title,
                    "date": sl.format("%Y-%m-%d").to_string(),
                    "startTime": sl.format("%H:%M").to_string(),
                    "endTime": el.format("%H:%M").to_string(),
                })
            })
            .collect();
    }

    let hide_email = user.is_guest();
    let employees: Vec<Value> = people
        .into_iter()
        .map(|p| {
            let emp_status = p.employment_status.as_deref().unwrap_or("active");
            let conflict = conflicts.get(&p.id);
            let (available, reason, conflict_json) = if emp_status == "terminated" {
                (false, Some("Terminated (HRM)".to_string()), Value::Null)
            } else if emp_status == "on_leave" {
                (false, Some("On leave (HRM)".to_string()), Value::Null)
            } else if let Some((mid, title, s, e, room)) = conflict {
                let sl = s.with_timezone(&tz);
                let el = e.with_timezone(&tz);
                let r = format!("Busy: \"{title}\" ({}–{})", sl.format("%H:%M"), el.format("%H:%M"));
                (
                    false,
                    Some(r),
                    json!({
                        "id": mid, "title": title, "date": sl.format("%Y-%m-%d").to_string(),
                        "startTime": sl.format("%H:%M").to_string(), "endTime": el.format("%H:%M").to_string(),
                        "roomNumber": room,
                    }),
                )
            } else {
                (true, None, Value::Null)
            };
            json!({
                "id": p.id, "userId": p.id, "name": p.name, "email": if hide_email { None } else { p.email },
                "role": p.role, "employeeNumber": p.employee_number, "department": p.department,
                "designation": p.designation, "employmentStatus": emp_status,
                "hasEmployeeProfile": p.has_profile, "hrmSynced": p.hrm_external_id.is_some(),
                "available": available, "reason": reason, "conflictMeeting": conflict_json,
            })
        })
        .collect();

    Ok(Json(json!({ "timeZone": tz.name(), "employees": employees, "bookedRooms": booked_rooms })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    view: Option<String>,
    search: Option<String>,
    project: Option<String>,
    organization: Option<String>,
    participant: Option<String>,
    room: Option<String>,
    has_mom: Option<String>,
    sort: Option<String>,
    from: Option<String>,
    to: Option<String>,
    status: Option<String>,
}

/// `GET /meetings` — accessible meetings with search, filters and date range.
pub async fn list(State(state): State<AppState>, CurrentUser(user): CurrentUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    let tz = workspace_tz(&state, user.workspace_id).await;
    let view = q.view.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("all");
    if !["all", "project", "company", "upcoming", "completed", "cancelled"].contains(&view) {
        return Err(ApiError::bad("view must be all, project, company, upcoming, completed or cancelled"));
    }
    let meeting_type = match view {
        "project" => Some("project"),
        "company" => Some("company"),
        _ => None,
    };
    let status = match q.status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(normalize_status(s)?),
        None => None,
    };
    let from_date = parse_date_value(q.from.as_ref().map(|s| Value::String(s.clone())).as_ref(), "from")?;
    let to_date = parse_date_value(q.to.as_ref().map(|s| Value::String(s.clone())).as_ref(), "to")?;
    if let (Some(a), Some(b)) = (from_date, to_date)
        && a > b
    {
        return Err(ApiError::bad("the date range starts after it ends"));
    }
    let from_ts = match from_date {
        Some(d) => Some(local_to_utc(tz, d, NaiveTime::MIN, "from")?),
        None => None,
    };
    let to_ts = match to_date {
        Some(d) => {
            let next = d.checked_add_days(Days::new(1)).ok_or_else(|| ApiError::bad("the date range ends too far in the future"))?;
            Some(local_to_utc(tz, next, NaiveTime::MIN, "to")?)
        }
        None => None,
    };
    let project_id: Option<Uuid> = match q.project.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(reference) => {
            let row: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM projects WHERE workspace_id = $1 AND (lower(key) = lower($2) OR id::text = $2
                    OR id IN (SELECT project_id FROM project_key_aliases WHERE workspace_id = $1 AND lower(key) = lower($2))) LIMIT 1",
            )
            .bind(user.workspace_id)
            .bind(reference)
            .fetch_optional(&state.db)
            .await?;
            match row {
                Some(id) => Some(id),
                None => return Ok(Json(json!([]))),
            }
        }
        None => None,
    };
    let participant_id = match q.participant.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(s.parse::<Uuid>().map_err(|_| ApiError::bad("participant must be a person's id"))?),
        None => None,
    };
    let org_id = match q.organization.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(s.parse::<Uuid>().map_err(|_| ApiError::bad("organization must be an id"))?),
        None => None,
    };
    let room_filter = q.room.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
    let has_mom: Option<bool> = match q.has_mom.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some("true" | "1" | "yes") => Some(true),
        Some("false" | "0" | "no") => Some(false),
        Some(_) => return Err(ApiError::bad("hasMom must be true or false")),
        None => None,
    };
    let oldest_first = match q.sort.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("latest" | "desc" | "newest") => false,
        Some("oldest" | "asc") => true,
        Some(_) => return Err(ApiError::bad("sort must be latest or oldest")),
    };
    let search = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);

    #[derive(sqlx::FromRow)]
    struct ListRow {
        id: Uuid,
        project_id: Option<Uuid>,
        organization_id: Option<Uuid>,
        organization_name: Option<String>,
        meeting_type: String,
        title: String,
        description: Option<String>,
        location: Option<String>,
        room_number: Option<String>,
        start_at: DateTime<Utc>,
        end_at: DateTime<Utc>,
        organizer_id: Option<Uuid>,
        organizer_name: Option<String>,
        status: String,
        mom_saved_at: Option<DateTime<Utc>>,
        recording_url: Option<String>,
        created_by: Option<Uuid>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
        project_key: Option<String>,
        project_name: Option<String>,
        participant_count: i64,
        action_count: i64,
        action_done: i64,
        discussion_count: i64,
        contribution_count: i64,
    }
    let order = if oldest_first { "m.start_at ASC, m.created_at ASC" } else { "m.start_at DESC, m.created_at DESC" };
    let sql = format!(
        "SELECT m.id, m.project_id, m.organization_id, org.name AS organization_name, m.meeting_type, m.title, m.description, m.location, m.room_number,
                m.start_at, m.end_at, m.organizer_id, o.name AS organizer_name, m.status, m.mom_saved_at, m.recording_url,
                m.created_by, m.created_at, m.updated_at, p.key AS project_key, p.name AS project_name,
                (SELECT count(*) FROM meeting_participants mp WHERE mp.meeting_id = m.id) AS participant_count,
                (SELECT count(*) FROM meeting_action_items ai WHERE ai.meeting_id = m.id) AS action_count,
                (SELECT count(*) FROM meeting_action_items ai WHERE ai.meeting_id = m.id AND ai.status = 'completed') AS action_done,
                (SELECT count(*) FROM meeting_discussions md WHERE md.meeting_id = m.id) AS discussion_count,
                (SELECT count(*) FROM meeting_contributions mc WHERE mc.meeting_id = m.id) AS contribution_count
           FROM meetings m
           LEFT JOIN projects p ON p.id = m.project_id
           LEFT JOIN organizations org ON org.id = m.organization_id
           LEFT JOIN users o ON o.id = m.organizer_id
          WHERE m.workspace_id = $1
            AND (
                $2::boolean
                OR ($3::boolean AND (
                    EXISTS (SELECT 1 FROM tc_project_roles($4) r WHERE r.project_id = m.project_id AND r.rank >= 1)
                    OR EXISTS (SELECT 1 FROM meeting_participants mp WHERE mp.meeting_id = m.id AND mp.user_id = $4)
                ))
                OR (NOT $3::boolean AND (
                    m.meeting_type = 'company'
                    OR EXISTS (SELECT 1 FROM tc_project_roles($4) r WHERE r.project_id = m.project_id AND r.rank >= 1)
                    OR EXISTS (SELECT 1 FROM meeting_participants mp WHERE mp.meeting_id = m.id AND mp.user_id = $4)
                    OR m.organizer_id = $4 OR m.created_by = $4
                ))
            )
            AND ($5::text IS NULL OR m.meeting_type = $5)
            AND ($6::timestamptz IS NULL OR m.start_at >= $6)
            AND ($7::timestamptz IS NULL OR m.start_at < $7)
            AND ($8::uuid IS NULL OR EXISTS (SELECT 1 FROM meeting_participants mp WHERE mp.meeting_id = m.id AND mp.user_id = $8))
            AND ($9::uuid IS NULL OR m.project_id = $9)
            AND ($10::text IS NULL OR strpos(lower(m.title), $10) > 0 OR strpos(lower(COALESCE(m.description, '')), $10) > 0 OR strpos(lower(COALESCE(m.location, '')), $10) > 0 OR strpos(lower(COALESCE(m.room_number, '')), $10) > 0 OR strpos(lower(COALESCE(org.name, '')), $10) > 0)
            AND ($11::text IS NULL OR m.status = $11)
            AND ($13::uuid IS NULL OR m.organization_id = $13)
            AND ($14::text IS NULL OR strpos(lower(COALESCE(m.room_number, '')), $14) > 0)
            AND ($15::boolean IS NULL OR (($15::boolean) = (m.mom_saved_at IS NOT NULL OR EXISTS (SELECT 1 FROM meeting_discussions md WHERE md.meeting_id = m.id))))
            AND (CASE $12::text
                    WHEN 'project' THEN m.meeting_type = 'project'
                    WHEN 'company' THEN m.meeting_type = 'company'
                    WHEN 'upcoming' THEN m.start_at >= now() AND m.status IN ('scheduled', 'in_progress')
                    WHEN 'completed' THEN m.status = 'completed'
                    WHEN 'cancelled' THEN m.status = 'cancelled'
                    ELSE true
                 END)
          ORDER BY {order}
          LIMIT 500"
    );
    let rows: Vec<ListRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(user.workspace_id)
        .bind(user.is_admin())
        .bind(user.is_guest())
        .bind(user.id)
        .bind(meeting_type)
        .bind(from_ts)
        .bind(to_ts)
        .bind(participant_id)
        .bind(project_id)
        .bind(search)
        .bind(status)
        .bind(view)
        .bind(org_id)
        .bind(room_filter)
        .bind(has_mom)
        .fetch_all(&state.db)
        .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let mut m = Map::new();
            m.insert("id".into(), json!(r.id));
            m.insert("meetingType".into(), json!(r.meeting_type));
            m.insert("title".into(), json!(r.title));
            m.insert("description".into(), json!(r.description));
            m.insert("location".into(), json!(r.location));
            m.insert("roomNumber".into(), json!(r.room_number));
            m.insert("status".into(), json!(r.status));
            m.insert("momSavedAt".into(), json!(r.mom_saved_at));
            m.insert("recordingUrl".into(), json!(r.recording_url));
            m.insert("organizerId".into(), json!(r.organizer_id));
            m.insert("organizer".into(), json!(r.organizer_id.map(|id| json!({"id": id, "name": r.organizer_name}))));
            m.insert(
                "organization".into(),
                match (r.organization_id, r.organization_name.clone()) {
                    (Some(id), Some(name)) => json!({"id": id, "name": name}),
                    _ => Value::Null,
                },
            );
            m.insert(
                "project".into(),
                match (r.project_id, r.project_key.clone(), r.project_name.clone()) {
                    (Some(id), Some(key), Some(name)) => json!({"id": id, "key": key, "name": name}),
                    _ => Value::Null,
                },
            );
            m.insert("participantCount".into(), json!(r.participant_count));
            m.insert("actionCount".into(), json!(r.action_count));
            m.insert("actionDone".into(), json!(r.action_done));
            m.insert("discussionCount".into(), json!(r.discussion_count));
            m.insert("contributionCount".into(), json!(r.contribution_count));
            m.insert("canManage".into(), json!(user.is_admin() || r.organizer_id == Some(user.id) || r.created_by == Some(user.id)));
            m.insert("createdAt".into(), json!(r.created_at));
            m.insert("updatedAt".into(), json!(r.updated_at));
            add_local_times(&mut m, r.start_at, r.end_at, tz);
            Value::Object(m)
        })
        .collect();
    Ok(Json(json!(items)))
}

/// `POST /meetings` — creates a project meeting or a general company meeting.
pub async fn create(State(state): State<AppState>, CurrentUser(user): CurrentUser, Json(req): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    if !req.is_object() {
        return Err(ApiError::bad("a meeting must be a JSON object"));
    }
    let tz = workspace_tz(&state, user.workspace_id).await;
    let settings: Value = sqlx::query_scalar("SELECT settings FROM workspaces WHERE id = $1").bind(user.workspace_id).fetch_one(&state.db).await?;
    let policy = parse_policy(&settings);
    let title = required_title(req.get("title"), "title")?;
    let description = clean_opt_text(req.get("description"), "description", 20000)?;
    let location = clean_opt_text(req.get("location"), "location", 1000)?;
    let room_number = clean_opt_text(req.get("roomNumber"), "roomNumber", 100)?;
    let explicit_org = parse_uuid_opt(req.get("organizationId"), "organizationId")?;
    if let Some(oid) = explicit_org {
        validate_organization(&state, user.workspace_id, oid, true).await?;
    }

    let project_ref = project_ref_from_body(&req);
    let type_value = req.get("meetingType").or_else(|| req.get("type"));
    let meeting_type = match type_value.and_then(Value::as_str) {
        Some(s) => normalize_meeting_type(s)?,
        None => {
            if project_ref.is_some() {
                "project".into()
            } else {
                "company".into()
            }
        }
    };
    let project_id = if meeting_type == "project" {
        check_project_create(&user, policy).await?;
        let reference = project_ref.ok_or_else(|| ApiError::bad("project meetings need a project"))?;
        Some(resolve_project_for_meeting(&state, &user, &reference).await?)
    } else {
        if project_ref.is_some() {
            return Err(ApiError::bad("general company meetings can't be linked to a project"));
        }
        check_company_create(&state, &user, policy).await?;
        None
    };

    let date = parse_date_value(req.get("date"), "date")?.ok_or_else(|| ApiError::bad("date is required"))?;
    let start_time = parse_clock_value(req.get("startTime"), "startTime")?.ok_or_else(|| ApiError::bad("startTime is required"))?;
    let end_time = parse_clock_value(req.get("endTime"), "endTime")?.ok_or_else(|| ApiError::bad("endTime is required"))?;
    let end_date = match parse_date_value(req.get("endDate"), "endDate")? {
        Some(d) => d,
        None => {
            if end_time < start_time {
                date.checked_add_days(Days::new(1)).ok_or_else(|| ApiError::bad("the meeting date is too far in the future"))?
            } else {
                date
            }
        }
    };
    if end_date < date {
        return Err(ApiError::bad("the meeting can't end before the day it starts"));
    }
    let start_at = local_to_utc(tz, date, start_time, "start")?;
    let end_at = local_to_utc(tz, end_date, end_time, "end")?;
    validate_duration(start_at, end_at)?;

    let organizer_id = match parse_uuid_opt(req.get("organizerId"), "organizerId")? {
        Some(id) => {
            if id != user.id && !user.is_admin() {
                return Err(ApiError::Denied("only administrators can choose another organizer".into()));
            }
            validate_user(&state, user.workspace_id, id).await?;
            id
        }
        None => user.id,
    };
    let participant_ids = parse_uuid_list(req.get("participantIds").or_else(|| req.get("participants")), "participantIds")?;
    validate_user_ids(&state, user.workspace_id, &participant_ids).await?;
    let status = match req.get("status").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(s) => normalize_status(s)?,
        None => "scheduled".into(),
    };

    let organization_id = match (explicit_org, project_id) {
        (Some(oid), _) => Some(oid),
        (None, Some(pid)) => sqlx::query_scalar("SELECT customer_id FROM projects WHERE id = $1").bind(pid).fetch_optional(&state.db).await?.flatten(),
        (None, None) => None,
    };
    let id = new_id();
    let mut tx = state.db.begin().await?;
    lock_meeting_schedule(&mut tx, user.workspace_id).await?;
    if status != "cancelled" {
        check_room_conflict(&mut tx, user.workspace_id, tz, room_number.as_deref(), start_at, end_at, None).await?;
        let mut everyone = participant_ids.clone();
        if !everyone.contains(&organizer_id) {
            everyone.push(organizer_id);
        }
        check_participant_conflicts(&mut tx, user.workspace_id, tz, &everyone, start_at, end_at, None).await?;
    }
    sqlx::query(
        "INSERT INTO meetings (id, workspace_id, project_id, organization_id, meeting_type, title, description, location, room_number, start_at, end_at, organizer_id, status, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(id)
    .bind(user.workspace_id)
    .bind(project_id)
    .bind(organization_id)
    .bind(&meeting_type)
    .bind(&title)
    .bind(&description)
    .bind(&location)
    .bind(&room_number)
    .bind(start_at)
    .bind(end_at)
    .bind(organizer_id)
    .bind(&status)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO meeting_participants (meeting_id, user_id, attendance) VALUES ($1, $2, 'accepted') ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(organizer_id)
        .execute(&mut *tx)
        .await?;
    for pid in &participant_ids {
        sqlx::query("INSERT INTO meeting_participants (meeting_id, user_id, attendance) VALUES ($1, $2, 'invited') ON CONFLICT DO NOTHING")
            .bind(id)
            .bind(pid)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let mut notify_list = participant_ids.clone();
    notify_list.push(organizer_id);
    let payload = meeting_notification_payload(&state, tz, id, &title, start_at, end_at, room_number.as_deref(), organization_id, None).await;
    notify_meeting_users(&state, user.workspace_id, user.id, notify_list, "meeting_invited", payload).await;
    record_event(
        &state,
        id,
        Some(user.id),
        "meeting.created",
        json!({"title": title, "meetingType": meeting_type, "projectId": project_id, "organizationId": organization_id, "roomNumber": room_number, "participantCount": participant_ids.len() + 1}),
    )
    .await;
    audit(
        &state,
        user.workspace_id,
        Some(user.id),
        "meeting.created",
        Some(id.to_string()),
        json!({"title": title, "meetingType": meeting_type, "organizationId": organization_id, "roomNumber": room_number}),
    )
    .await;
    let access = meeting_access(&state, &user, id).await?;
    let detail = detail_json(&state, &user, &access).await?;
    Ok((StatusCode::CREATED, Json(detail)))
}

/// `GET /meetings/{id}` — full meeting detail, notebook, decisions, actions and history.
pub async fn get(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let access = meeting_access(&state, &user, id).await?;
    Ok(Json(detail_json(&state, &user, &access).await?))
}

/// `PATCH /meetings/{id}` — edit meeting details, timing, status, organizer or project link.
pub async fn update(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<Uuid>, Json(req): Json<Value>) -> ApiResult<Json<Value>> {
    if !req.is_object() {
        return Err(ApiError::bad("a meeting must be a JSON object"));
    }
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_manage {
        return Err(ApiError::Denied("only the organizer or an administrator can edit this meeting".into()));
    }
    let existing = &access.row;
    let tz = workspace_tz(&state, user.workspace_id).await;

    let title = match req.get("title") {
        Some(v) => required_title(Some(v), "title")?,
        None => existing.title.clone(),
    };
    let description =
        if req.get("description").is_some() { clean_opt_text(req.get("description"), "description", 20000)? } else { existing.description.clone() };
    let location = if req.get("location").is_some() { clean_opt_text(req.get("location"), "location", 1000)? } else { existing.location.clone() };
    let room_number = if req.get("roomNumber").is_some() { clean_opt_text(req.get("roomNumber"), "roomNumber", 100)? } else { existing.room_number.clone() };
    let organization_id = if req.get("organizationId").is_some() {
        let oid = parse_uuid_opt(req.get("organizationId"), "organizationId")?;
        if let Some(o) = oid {
            validate_organization(&state, user.workspace_id, o, false).await?;
        }
        oid
    } else {
        existing.organization_id
    };

    let type_present = req.get("meetingType").is_some() || req.get("type").is_some();
    let project_present = req.get("projectKey").is_some() || req.get("projectId").is_some();
    let mut meeting_type = existing.meeting_type.clone();
    let mut project_id = existing.project_id;
    if type_present || project_present {
        if type_present {
            let raw = req.get("meetingType").or_else(|| req.get("type")).and_then(Value::as_str).unwrap_or("");
            meeting_type = normalize_meeting_type(raw)?;
        } else if project_present {
            let new_ref = project_ref_from_body(&req);
            meeting_type = if new_ref.is_some() { "project".into() } else { "company".into() };
        }
        if meeting_type == "project" {
            let reference = if project_present {
                project_ref_from_body(&req).ok_or_else(|| ApiError::bad("project meetings need a project"))?
            } else {
                existing.project_id.map(|p| p.to_string()).ok_or_else(|| ApiError::bad("project meetings need a project"))?
            };
            let resolved = resolve_project_for_meeting(&state, &user, &reference).await?;
            // Editing a meeting that is already a meeting of this same project doesn't create a
            // new project meeting, so the workspace policy only applies when the type or project changes.
            if existing.meeting_type != "project" || existing.project_id != Some(resolved) {
                check_project_create(&user, access.policy).await?;
            }
            project_id = Some(resolved);
        } else {
            if project_ref_from_body(&req).is_some() {
                return Err(ApiError::bad("general company meetings can't be linked to a project"));
            }
            if existing.meeting_type != "company" {
                check_company_create(&state, &user, access.policy).await?;
            }
            project_id = None;
        }
    }

    let start_existing = existing.start_at.with_timezone(&tz);
    let end_existing = existing.end_at.with_timezone(&tz);
    let has_date = req.get("date").is_some();
    let has_start = req.get("startTime").is_some();
    let has_end = req.get("endTime").is_some();
    let has_end_date = req.get("endDate").is_some();
    let date =
        if has_date { parse_date_value(req.get("date"), "date")?.ok_or_else(|| ApiError::bad("date is required"))? } else { start_existing.date_naive() };
    let start_time = if has_start {
        parse_clock_value(req.get("startTime"), "startTime")?.ok_or_else(|| ApiError::bad("startTime is required"))?
    } else {
        start_existing.time()
    };
    let end_time =
        if has_end { parse_clock_value(req.get("endTime"), "endTime")?.ok_or_else(|| ApiError::bad("endTime is required"))? } else { end_existing.time() };
    let end_date = if has_end_date {
        parse_date_value(req.get("endDate"), "endDate")?.ok_or_else(|| ApiError::bad("endDate is required"))?
    } else if has_date || has_start || has_end {
        if end_time < start_time {
            date.checked_add_days(Days::new(1)).ok_or_else(|| ApiError::bad("the meeting date is too far in the future"))?
        } else {
            date
        }
    } else {
        end_existing.date_naive()
    };
    if end_date < date {
        return Err(ApiError::bad("the meeting can't end before the day it starts"));
    }
    let start_at = local_to_utc(tz, date, start_time, "start")?;
    let end_at = local_to_utc(tz, end_date, end_time, "end")?;
    validate_duration(start_at, end_at)?;

    let organizer_id = if req.get("organizerId").is_some() {
        match parse_uuid_opt(req.get("organizerId"), "organizerId")? {
            Some(oid) => {
                if oid != existing.organizer_id.unwrap_or(user.id) && !user.is_admin() {
                    return Err(ApiError::Denied("only administrators can choose another organizer".into()));
                }
                validate_user(&state, user.workspace_id, oid).await?;
                Some(oid)
            }
            None => existing.organizer_id,
        }
    } else {
        existing.organizer_id
    };
    let status = match req.get("status").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(s) => normalize_status(s)?,
        None => existing.status.clone(),
    };

    let time_changed = start_at != existing.start_at || end_at != existing.end_at;
    let room_changed = room_number != existing.room_number;
    let reactivated = existing.status == "cancelled" && status != "cancelled";
    let mut tx = state.db.begin().await?;
    lock_meeting_schedule(&mut tx, user.workspace_id).await?;
    if status != "cancelled" && (time_changed || room_changed || reactivated) {
        check_room_conflict(&mut tx, user.workspace_id, tz, room_number.as_deref(), start_at, end_at, Some(id)).await?;
    }
    if status != "cancelled" && (time_changed || reactivated) {
        let current_participants: Vec<Uuid> =
            sqlx::query_scalar("SELECT user_id FROM meeting_participants WHERE meeting_id = $1 AND added_after_meeting = false")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        check_participant_conflicts(&mut tx, user.workspace_id, tz, &current_participants, start_at, end_at, Some(id)).await?;
    }
    sqlx::query(
        "UPDATE meetings SET project_id = $2, organization_id = $3, meeting_type = $4, title = $5, description = $6, location = $7, room_number = $8,
                start_at = $9, end_at = $10, organizer_id = $11, status = $12, updated_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(project_id)
    .bind(organization_id)
    .bind(&meeting_type)
    .bind(&title)
    .bind(&description)
    .bind(&location)
    .bind(&room_number)
    .bind(start_at)
    .bind(end_at)
    .bind(organizer_id)
    .bind(&status)
    .execute(&mut *tx)
    .await?;
    if let Some(oid) = organizer_id {
        sqlx::query("INSERT INTO meeting_participants (meeting_id, user_id, attendance) VALUES ($1, $2, 'accepted') ON CONFLICT DO NOTHING")
            .bind(id)
            .bind(oid)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let important_change = title != existing.title || time_changed || room_changed || status != existing.status || organization_id != existing.organization_id;
    if important_change {
        let recipients: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM meeting_participants WHERE meeting_id = $1").bind(id).fetch_all(&state.db).await?;
        let summary = match (time_changed, room_changed, status != existing.status) {
            (true, _, _) => Some("Meeting time updated"),
            (_, true, _) => Some("Meeting room updated"),
            (_, _, true) => Some("Meeting status updated"),
            _ => Some("Meeting details updated"),
        };
        let payload = meeting_notification_payload(&state, tz, id, &title, start_at, end_at, room_number.as_deref(), organization_id, summary).await;
        notify_meeting_users(&state, user.workspace_id, user.id, recipients, "meeting_updated", payload).await;
    }
    record_event(
        &state,
        id,
        Some(user.id),
        "meeting.updated",
        json!({"title": title, "status": status, "projectChanged": project_id != existing.project_id, "timeChanged": time_changed, "roomChanged": room_changed}),
    )
    .await;
    let access = meeting_access(&state, &user, id).await?;
    Ok(Json(detail_json(&state, &user, &access).await?))
}

/// `DELETE /meetings/{id}` — deletes a meeting and its notebook (audit log keeps a record).
pub async fn delete(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;

    if !access.can_manage {
        return Err(ApiError::Denied("only the organizer or an administrator can delete this meeting".into()));
    }

    // Lock the meeting row to serialize deletion against attachment uploads.
    let mut tx = state.db.begin().await?;

    let meeting_exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM meetings
         WHERE id = $1 AND workspace_id = $2
         FOR UPDATE",
    )
    .bind(id)
    .bind(user.workspace_id)
    .fetch_optional(&mut *tx)
    .await?;

    if meeting_exists.is_none() {
        return Err(ApiError::NotFound("meeting"));
    }

    // Collect attachment blobs before deleting the meeting.
    let storage_keys: Vec<String> =
        sqlx::query_scalar("SELECT storage_key FROM meeting_attachments WHERE meeting_id = $1").bind(id).fetch_all(&mut *tx).await?;

    // Delete blobs first. Missing blobs are already in the desired state.
    for key in storage_keys {
        match state.blobs.delete(&ObjPath::from(key)).await {
            Ok(()) => {}
            Err(object_store::Error::NotFound { .. }) => {}
            Err(e) => {
                return Err(ApiError::Internal(anyhow::anyhow!("failed to delete meeting attachment: {e}")));
            }
        }
    }

    let deleted = sqlx::query("DELETE FROM meetings WHERE id = $1 AND workspace_id = $2").bind(id).bind(user.workspace_id).execute(&mut *tx).await?;

    if deleted.rows_affected() != 1 {
        return Err(ApiError::NotFound("meeting"));
    }

    tx.commit().await?;

    // Preserve the workspace-level audit record after the meeting is deleted.
    audit(
        &state,
        user.workspace_id,
        Some(user.id),
        "meeting.deleted",
        Some(id.to_string()),
        json!({
            "title": access.row.title,
            "meetingType": access.row.meeting_type
        }),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /meetings/{id}/participants` — sets the participant list (keeps existing attendance).
pub async fn set_participants(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_manage {
        return Err(ApiError::Denied("only the organizer or an administrator can change participants".into()));
    }
    let requested = parse_uuid_list(req.get("userIds").or_else(|| req.get("participantIds")), "userIds")?;
    validate_user_ids(&state, user.workspace_id, &requested).await?;
    let mut keep = requested.clone();
    if let Some(organizer) = access.row.organizer_id
        && !keep.contains(&organizer)
    {
        keep.push(organizer);
    }
    let mut tx = state.db.begin().await?;
    lock_meeting_schedule(&mut tx, user.workspace_id).await?;
    let existing_ids: HashSet<Uuid> = sqlx::query_scalar::<_, Uuid>("SELECT user_id FROM meeting_participants WHERE meeting_id = $1")
        .bind(id)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
    let newly_added: Vec<Uuid> = keep.iter().copied().filter(|uid| !existing_ids.contains(uid)).collect();
    if access.row.status != "cancelled" && !newly_added.is_empty() {
        let tz = workspace_tz(&state, user.workspace_id).await;
        check_participant_conflicts(&mut tx, user.workspace_id, tz, &newly_added, access.row.start_at, access.row.end_at, Some(id)).await?;
    }
    for uid in &keep {
        sqlx::query("INSERT INTO meeting_participants (meeting_id, user_id, attendance) VALUES ($1, $2, 'invited') ON CONFLICT DO NOTHING")
            .bind(id)
            .bind(uid)
            .execute(&mut *tx)
            .await?;
    }
    if keep.is_empty() {
        sqlx::query("DELETE FROM meeting_participants WHERE meeting_id = $1").bind(id).execute(&mut *tx).await?;
    } else {
        sqlx::query("DELETE FROM meeting_participants WHERE meeting_id = $1 AND NOT (user_id = ANY($2))").bind(id).bind(&keep).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if !newly_added.is_empty() {
        let tz = workspace_tz(&state, user.workspace_id).await;
        let payload = meeting_notification_payload(
            &state,
            tz,
            id,
            &access.row.title,
            access.row.start_at,
            access.row.end_at,
            access.row.room_number.as_deref(),
            access.row.organization_id,
            None,
        )
        .await;
        notify_meeting_users(&state, user.workspace_id, user.id, newly_added, "meeting_invited", payload).await;
    }
    record_event(&state, id, Some(user.id), "participants.updated", json!({"userIds": keep})).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `PATCH /meetings/{id}/participants/{user_id}` — attendance. People can answer for themselves;
/// the organizer and admins can set anyone's.
pub async fn set_attendance(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, target)): Path<(Uuid, Uuid)>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if target != user.id && !access.can_manage {
        return Err(ApiError::Denied("only the organizer or an administrator can change someone else's attendance".into()));
    }
    let attendance = normalize_attendance(req.get("attendance").and_then(Value::as_str).unwrap_or(""))?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM meeting_participants WHERE meeting_id = $1 AND user_id = $2)")
        .bind(id)
        .bind(target)
        .fetch_one(&state.db)
        .await?;
    if !exists {
        return Err(ApiError::NotFound("participant"));
    }
    if (target == user.id && access.participant) || access.can_manage {
        sqlx::query("UPDATE meeting_participants SET attendance = $3 WHERE meeting_id = $1 AND user_id = $2")
            .bind(id)
            .bind(target)
            .bind(&attendance)
            .execute(&state.db)
            .await?;
    } else {
        return Err(ApiError::Denied("you are not a participant of this meeting".into()));
    }
    record_event(&state, id, Some(user.id), "participant.attendance", json!({"userId": target, "attendance": attendance})).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---- discussions ----

#[derive(sqlx::FromRow)]
struct DiscussionDb {
    title: String,
    details: String,
    responsible_id: Option<Uuid>,
    discussion_at: DateTime<Utc>,
}

async fn discussion_belongs(state: &AppState, meeting: Uuid, id: Uuid) -> ApiResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM meeting_discussions WHERE id = $1 AND meeting_id = $2)")
        .bind(id)
        .bind(meeting)
        .fetch_one(&state.db)
        .await?)
}

/// `POST /meetings/{id}/discussions` — adds a notebook entry.
pub async fn create_discussion(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to add discussion entries to this meeting".into()));
    }

    let title = required_title(req.get("title"), "title")?;
    let details = req.get("details").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if details.chars().count() > 20000 {
        return Err(ApiError::bad("details are 20000 characters at most"));
    }

    let responsible_id = parse_uuid_opt(req.get("responsibleId"), "responsibleId")?;
    if let Some(uid) = responsible_id {
        validate_user(&state, user.workspace_id, uid).await?;
    }

    let discussion_at = parse_ts_value(req.get("discussionAt"), "discussionAt")?.unwrap_or_else(Utc::now);
    let did = new_id();

    let mut tx = state.db.begin().await?;

    sqlx::query("SELECT id FROM meetings WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await?;

    let next: f64 =
        sqlx::query_scalar("SELECT COALESCE(max(position), 0) + 1 FROM meeting_discussions WHERE meeting_id = $1").bind(id).fetch_one(&mut *tx).await?;

    sqlx::query(
        "INSERT INTO meeting_discussions (id, meeting_id, title, details, responsible_id, discussion_at, position, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(did)
    .bind(id)
    .bind(&title)
    .bind(&details)
    .bind(responsible_id)
    .bind(discussion_at)
    .bind(next)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    record_event(&state, id, Some(user.id), "discussion.created", json!({"discussionId": did, "title": title})).await;
    Ok((StatusCode::CREATED, Json(json!({"id": did}))))
}

// ---- structured MoM, post-meeting tagging, and member contributions ----

/// `PUT /meetings/{id}/mom` — saves the structured Minutes of Meeting (MoM) table atomically:
/// ordered discussion points with multiple involved members, optional notes, and recording link.
pub async fn save_mom(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<Uuid>, Json(req): Json<Value>) -> ApiResult<Json<Value>> {
    if !req.is_object() {
        return Err(ApiError::bad("MoM payload must be a JSON object"));
    }
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_manage {
        return Err(ApiError::Denied("only the organizer or an administrator can save the main MoM".into()));
    }
    let notes = if req.get("notes").is_some() { clean_opt_text(req.get("notes"), "notes", 20000)? } else { access.row.mom_notes.clone() };
    let recording_url = if req.get("recordingUrl").is_some() { validate_recording_url(req.get("recordingUrl"))? } else { access.row.recording_url.clone() };
    let points_val = req.get("points").and_then(Value::as_array).ok_or_else(|| ApiError::bad("points must be a list"))?;
    if points_val.len() > 200 {
        return Err(ApiError::bad("at most 200 MoM discussion points are allowed"));
    }

    struct ParsedPoint {
        id: Option<Uuid>,
        text: String,
        title: String,
        member_ids: Vec<Uuid>,
    }
    let mut all_members: Vec<Uuid> = Vec::new();
    let mut seen_members: HashSet<Uuid> = HashSet::new();
    let mut points: Vec<ParsedPoint> = Vec::with_capacity(points_val.len());
    for (idx, item) in points_val.iter().enumerate() {
        let obj = item.as_object().ok_or_else(|| ApiError::bad("each MoM point must be an object"))?;
        let pid = parse_uuid_opt(obj.get("id"), "id")?;
        let raw_text = obj.get("text").or_else(|| obj.get("details")).and_then(Value::as_str).unwrap_or("").trim();
        let raw_title = obj.get("title").and_then(Value::as_str).unwrap_or("").trim();
        let text = if !raw_text.is_empty() { raw_text } else { raw_title };
        if text.is_empty() {
            return Err(ApiError::bad(format!("MoM point {} cannot be empty", idx + 1)));
        }
        if text.chars().count() > 20000 {
            return Err(ApiError::bad("each MoM point is 20000 characters at most"));
        }
        let title_derived = if !raw_title.is_empty() {
            raw_title.chars().take(300).collect::<String>()
        } else {
            text.lines().next().unwrap_or(text).chars().take(120).collect::<String>()
        };
        let member_ids = parse_uuid_list(obj.get("memberIds"), "memberIds")?;
        for &mid in &member_ids {
            if seen_members.insert(mid) {
                all_members.push(mid);
            }
        }
        points.push(ParsedPoint { id: pid, text: text.to_string(), title: title_derived, member_ids });
    }
    validate_user_ids(&state, user.workspace_id, &all_members).await?;

    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT id FROM meetings WHERE id = $1 AND workspace_id = $2 FOR UPDATE").bind(id).bind(user.workspace_id).fetch_one(&mut *tx).await?;
    sqlx::query("UPDATE meetings SET mom_notes = $2, recording_url = $3, mom_saved_at = now(), mom_saved_by = $4, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&notes)
        .bind(&recording_url)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;

    let existing_ids: HashSet<Uuid> =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM meeting_discussions WHERE meeting_id = $1").bind(id).fetch_all(&mut *tx).await?.into_iter().collect();
    let mut kept_ids: Vec<Uuid> = Vec::with_capacity(points.len());
    for (idx, p) in points.iter().enumerate() {
        let pos = (idx + 1) as f64;
        let first_member = p.member_ids.first().copied();
        let did = match p.id {
            Some(eid) if existing_ids.contains(&eid) => {
                sqlx::query("UPDATE meeting_discussions SET title = $3, details = $4, responsible_id = $5, position = $6, updated_at = now() WHERE id = $1 AND meeting_id = $2")
                    .bind(eid)
                    .bind(id)
                    .bind(&p.title)
                    .bind(&p.text)
                    .bind(first_member)
                    .bind(pos)
                    .execute(&mut *tx)
                    .await?;
                eid
            }
            _ => {
                let nid = new_id();
                sqlx::query(
                    "INSERT INTO meeting_discussions (id, meeting_id, title, details, responsible_id, discussion_at, position, created_by)
                     VALUES ($1, $2, $3, $4, $5, now(), $6, $7)",
                )
                .bind(nid)
                .bind(id)
                .bind(&p.title)
                .bind(&p.text)
                .bind(first_member)
                .bind(pos)
                .bind(user.id)
                .execute(&mut *tx)
                .await?;
                nid
            }
        };
        sqlx::query("DELETE FROM meeting_discussion_members WHERE discussion_id = $1").bind(did).execute(&mut *tx).await?;
        for mid in &p.member_ids {
            sqlx::query("INSERT INTO meeting_discussion_members (discussion_id, user_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
                .bind(did)
                .bind(mid)
                .bind(user.id)
                .execute(&mut *tx)
                .await?;
        }
        kept_ids.push(did);
    }
    if kept_ids.is_empty() {
        sqlx::query("DELETE FROM meeting_discussions WHERE meeting_id = $1").bind(id).execute(&mut *tx).await?;
    } else {
        sqlx::query("DELETE FROM meeting_discussions WHERE meeting_id = $1 AND NOT (id = ANY($2))").bind(id).bind(&kept_ids).execute(&mut *tx).await?;
    }
    tx.commit().await?;

    record_event(
        &state,
        id,
        Some(user.id),
        "mom.saved",
        json!({"pointCount": kept_ids.len(), "hasNotes": notes.is_some(), "hasRecording": recording_url.is_some()}),
    )
    .await;
    audit(&state, user.workspace_id, Some(user.id), "mom.saved", Some(id.to_string()), json!({"pointCount": kept_ids.len()})).await;
    let access = meeting_access(&state, &user, id).await?;
    Ok(Json(detail_json(&state, &user, &access).await?))
}

/// `POST /meetings/{id}/mom/members` — tags additional people after a meeting without modifying
/// original meeting attendance records. Optionally associates them with a discussion point.
pub async fn tag_mom_members(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<Json<Value>> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_manage {
        return Err(ApiError::Denied("only the organizer or an administrator can tag members after the meeting".into()));
    }
    let user_ids = parse_uuid_list(req.get("userIds"), "userIds")?;
    if user_ids.is_empty() {
        return Err(ApiError::bad("select at least one person to tag"));
    }
    validate_user_ids(&state, user.workspace_id, &user_ids).await?;
    let discussion_id = parse_uuid_opt(req.get("discussionId"), "discussionId")?;
    if let Some(did) = discussion_id
        && !discussion_belongs(&state, id, did).await?
    {
        return Err(ApiError::bad("the discussion point doesn't belong to this meeting"));
    }

    let mut tx = state.db.begin().await?;
    let mut newly_tagged: Vec<Uuid> = Vec::new();
    for uid in &user_ids {
        // Never overwrite an existing participant's attendance record.
        let added = sqlx::query(
            "INSERT INTO meeting_participants (meeting_id, user_id, attendance, added_after_meeting, added_by)
             VALUES ($1, $2, 'invited', true, $3) ON CONFLICT (meeting_id, user_id) DO NOTHING",
        )
        .bind(id)
        .bind(uid)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        let mut tagged_point = false;
        if let Some(did) = discussion_id {
            let p_added = sqlx::query("INSERT INTO meeting_discussion_members (discussion_id, user_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
                .bind(did)
                .bind(uid)
                .bind(user.id)
                .execute(&mut *tx)
                .await?;
            tagged_point = p_added.rows_affected() > 0;
        }
        if added.rows_affected() > 0 || tagged_point {
            newly_tagged.push(*uid);
        }
    }
    tx.commit().await?;

    if !newly_tagged.is_empty() {
        let tz = workspace_tz(&state, user.workspace_id).await;
        let payload = meeting_notification_payload(
            &state,
            tz,
            id,
            &access.row.title,
            access.row.start_at,
            access.row.end_at,
            access.row.room_number.as_deref(),
            access.row.organization_id,
            Some("You were tagged on the Minutes of Meeting (MoM)"),
        )
        .await;
        notify_meeting_users(&state, user.workspace_id, user.id, newly_tagged.clone(), "meeting_tagged", payload).await;
    }
    record_event(&state, id, Some(user.id), "mom.members_tagged", json!({"userIds": user_ids, "discussionId": discussion_id})).await;
    audit(&state, user.workspace_id, Some(user.id), "mom.members_tagged", Some(id.to_string()), json!({"userIds": user_ids, "discussionId": discussion_id}))
        .await;
    let access = meeting_access(&state, &user, id).await?;
    Ok(Json(detail_json(&state, &user, &access).await?))
}

/// `POST /meetings/{id}/recording-links` — lets authorized active workspace members (Owner, Admin,
/// Member with access to the meeting) add their own video recording link without overwriting anyone else's.
pub async fn create_recording_link(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_contribute {
        return Err(ApiError::Denied("only active workspace members with access to this meeting can add recording links".into()));
    }
    let url = validate_recording_url(req.get("url"))?.ok_or_else(|| ApiError::bad("url is required"))?;
    let lid = new_id();
    let mut tx = state.db.begin().await?;
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM meetings WHERE id = $1 AND workspace_id = $2 FOR SHARE")
        .bind(id)
        .bind(user.workspace_id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound("meeting"));
    }
    sqlx::query("INSERT INTO meeting_recording_links (id, meeting_id, author_id, url) VALUES ($1, $2, $3, $4)")
        .bind(lid)
        .bind(id)
        .bind(user.id)
        .bind(&url)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(id)
        .bind(user.id)
        .bind("mom.recording_added")
        .bind(json!({"recordingLinkId": lid}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({"id": lid, "url": url}))))
}

/// `PATCH /meetings/{id}/recording-links/{link_id}` — link author only.
pub async fn update_recording_link(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, lid)): Path<(Uuid, Uuid)>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    let url = validate_recording_url(req.get("url"))?.ok_or_else(|| ApiError::bad("url is required"))?;
    let mut tx = state.db.begin().await?;
    let author_id: Option<Uuid> = sqlx::query_scalar("SELECT author_id FROM meeting_recording_links WHERE id = $1 AND meeting_id = $2 FOR UPDATE")
        .bind(lid)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let author_id = author_id.ok_or(ApiError::NotFound("recording link"))?;
    if !can_modify_contribution(access.can_contribute, author_id, user.id) {
        return Err(ApiError::Denied("you can only edit your own recording links".into()));
    }
    sqlx::query("UPDATE meeting_recording_links SET url = $3, updated_at = now() WHERE id = $1 AND meeting_id = $2")
        .bind(lid)
        .bind(id)
        .bind(&url)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(id)
        .bind(user.id)
        .bind("mom.recording_updated")
        .bind(json!({"recordingLinkId": lid}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /meetings/{id}/recording-links/{link_id}` — link author only.
pub async fn delete_recording_link(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, lid)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    let mut tx = state.db.begin().await?;
    let author_id: Option<Uuid> = sqlx::query_scalar("SELECT author_id FROM meeting_recording_links WHERE id = $1 AND meeting_id = $2 FOR UPDATE")
        .bind(lid)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let author_id = author_id.ok_or(ApiError::NotFound("recording link"))?;
    if !can_modify_contribution(access.can_contribute, author_id, user.id) {
        return Err(ApiError::Denied("you can only delete your own recording links".into()));
    }
    sqlx::query("DELETE FROM meeting_recording_links WHERE id = $1 AND meeting_id = $2").bind(lid).bind(id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(id)
        .bind(user.id)
        .bind("mom.recording_deleted")
        .bind(json!({"recordingLinkId": lid}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /meetings/{id}/contributions` — lets authorized active workspace members (Owner, Admin,
/// Member with access to the meeting) append their own independent contribution without overwriting
/// anyone else's content.
pub async fn create_contribution(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_contribute {
        return Err(ApiError::Denied("only active workspace members with access to this meeting can add contributions".into()));
    }
    let content = req.get("content").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| ApiError::bad("content is required"))?;
    if content.chars().count() > 5000 {
        return Err(ApiError::bad("a contribution is 5000 characters at most"));
    }
    let discussion_id = parse_uuid_opt(req.get("discussionId"), "discussionId")?;
    if let Some(did) = discussion_id
        && !discussion_belongs(&state, id, did).await?
    {
        return Err(ApiError::bad("the discussion point doesn't belong to this meeting"));
    }
    let cid = new_id();
    let mut tx = state.db.begin().await?;
    // FOR SHARE ensures the meeting still exists without serializing concurrent contributions.
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM meetings WHERE id = $1 AND workspace_id = $2 FOR SHARE")
        .bind(id)
        .bind(user.workspace_id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound("meeting"));
    }
    sqlx::query("INSERT INTO meeting_contributions (id, meeting_id, discussion_id, author_id, content) VALUES ($1, $2, $3, $4, $5)")
        .bind(cid)
        .bind(id)
        .bind(discussion_id)
        .bind(user.id)
        .bind(content)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(id)
        .bind(user.id)
        .bind("mom.contribution_added")
        .bind(json!({"contributionId": cid, "discussionId": discussion_id}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let mut recipients: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM meeting_participants WHERE meeting_id = $1").bind(id).fetch_all(&state.db).await?;
    if let Some(oid) = access.row.organizer_id {
        recipients.push(oid);
    }
    let tz = workspace_tz(&state, user.workspace_id).await;
    let payload = meeting_notification_payload(
        &state,
        tz,
        id,
        &access.row.title,
        access.row.start_at,
        access.row.end_at,
        access.row.room_number.as_deref(),
        access.row.organization_id,
        Some("New contribution added to Minutes of Meeting (MoM)"),
    )
    .await;
    notify_meeting_users(&state, user.workspace_id, user.id, recipients, "mom_contribution", payload).await;
    Ok((StatusCode::CREATED, Json(json!({"id": cid}))))
}

/// `PATCH /meetings/{id}/contributions/{cid}` — contribution author only.
pub async fn update_contribution(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, cid)): Path<(Uuid, Uuid)>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    let content = req.get("content").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| ApiError::bad("content is required"))?;
    if content.chars().count() > 5000 {
        return Err(ApiError::bad("a contribution is 5000 characters at most"));
    }
    let mut tx = state.db.begin().await?;
    let author_id: Option<Uuid> = sqlx::query_scalar("SELECT author_id FROM meeting_contributions WHERE id = $1 AND meeting_id = $2 FOR UPDATE")
        .bind(cid)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let author_id = author_id.ok_or(ApiError::NotFound("contribution"))?;
    if !can_modify_contribution(access.can_contribute, author_id, user.id) {
        return Err(ApiError::Denied("you can only edit your own contributions".into()));
    }
    sqlx::query("UPDATE meeting_contributions SET content = $3, updated_at = now() WHERE id = $1 AND meeting_id = $2")
        .bind(cid)
        .bind(id)
        .bind(content)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(id)
        .bind(user.id)
        .bind("mom.contribution_updated")
        .bind(json!({"contributionId": cid}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /meetings/{id}/contributions/{cid}` — contribution author only.
pub async fn delete_contribution(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path((id, cid)): Path<(Uuid, Uuid)>) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    let mut tx = state.db.begin().await?;
    let author_id: Option<Uuid> = sqlx::query_scalar("SELECT author_id FROM meeting_contributions WHERE id = $1 AND meeting_id = $2 FOR UPDATE")
        .bind(cid)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let author_id = author_id.ok_or(ApiError::NotFound("contribution"))?;
    if !can_modify_contribution(access.can_contribute, author_id, user.id) {
        return Err(ApiError::Denied("you can only delete your own contributions".into()));
    }
    sqlx::query("DELETE FROM meeting_contributions WHERE id = $1 AND meeting_id = $2").bind(cid).bind(id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(id)
        .bind(user.id)
        .bind("mom.contribution_deleted")
        .bind(json!({"contributionId": cid}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PATCH /meetings/{id}/discussions/{discussion_id}`.
pub async fn update_discussion(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, discussion_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to edit discussion entries in this meeting".into()));
    }
    let existing: Option<DiscussionDb> =
        sqlx::query_as("SELECT title, details, responsible_id, discussion_at FROM meeting_discussions WHERE id = $1 AND meeting_id = $2")
            .bind(discussion_id)
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let existing = existing.ok_or(ApiError::NotFound("discussion"))?;
    let title = match req.get("title") {
        Some(v) => required_title(Some(v), "title")?,
        None => existing.title,
    };
    let details = match req.get("details") {
        Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            if s.chars().count() > 20000 {
                return Err(ApiError::bad("details are 20000 characters at most"));
            }
            s.trim().to_string()
        }
        Some(_) => return Err(ApiError::bad("details must be text")),
        None => existing.details,
    };
    let responsible_id = if req.get("responsibleId").is_some() {
        let rid = parse_uuid_opt(req.get("responsibleId"), "responsibleId")?;
        if let Some(uid) = rid {
            validate_user(&state, user.workspace_id, uid).await?;
        }
        rid
    } else {
        existing.responsible_id
    };
    let discussion_at = if req.get("discussionAt").is_some() {
        parse_ts_value(req.get("discussionAt"), "discussionAt")?.ok_or_else(|| ApiError::bad("discussionAt can't be empty"))?
    } else {
        existing.discussion_at
    };
    sqlx::query(
        "UPDATE meeting_discussions SET title = $3, details = $4, responsible_id = $5, discussion_at = $6, updated_at = now()
          WHERE id = $1 AND meeting_id = $2",
    )
    .bind(discussion_id)
    .bind(id)
    .bind(&title)
    .bind(&details)
    .bind(responsible_id)
    .bind(discussion_at)
    .execute(&state.db)
    .await?;
    record_event(&state, id, Some(user.id), "discussion.updated", json!({"discussionId": discussion_id, "title": title})).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /meetings/{id}/discussions/{discussion_id}`.
pub async fn delete_discussion(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, discussion_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to delete discussion entries in this meeting".into()));
    }

    let mut tx = state.db.begin().await?;

    sqlx::query("SELECT id FROM meetings WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await?;

    let deleted = sqlx::query("DELETE FROM meeting_discussions WHERE id = $1 AND meeting_id = $2").bind(discussion_id).bind(id).execute(&mut *tx).await?;

    if deleted.rows_affected() == 0 {
        return Err(ApiError::NotFound("discussion"));
    }

    tx.commit().await?;

    record_event(&state, id, Some(user.id), "discussion.deleted", json!({"discussionId": discussion_id})).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /meetings/{id}/discussions/order` — reorders notebook entries.
pub async fn order_discussions(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to reorder discussion entries in this meeting".into()));
    }

    let ids = parse_uuid_list(req.get("ids"), "ids")?;
    if ids.is_empty() {
        return Err(ApiError::bad("ids is required"));
    }

    let mut unique_ids = ids.clone();
    unique_ids.sort_unstable();
    unique_ids.dedup();

    if unique_ids.len() != ids.len() {
        return Err(ApiError::bad("ids must not contain duplicates"));
    }

    let mut tx = state.db.begin().await?;

    sqlx::query("SELECT id FROM meetings WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await?;

    let mut existing_ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM meeting_discussions WHERE meeting_id = $1").bind(id).fetch_all(&mut *tx).await?;

    existing_ids.sort_unstable();

    if unique_ids != existing_ids {
        return Err(ApiError::bad("ids must contain every discussion in this meeting exactly once"));
    }

    for (index, did) in ids.iter().enumerate() {
        sqlx::query(
            "UPDATE meeting_discussions
             SET position = $3, updated_at = now()
             WHERE id = $1 AND meeting_id = $2",
        )
        .bind(did)
        .bind(id)
        .bind(index as f64)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    record_event(&state, id, Some(user.id), "discussion.reordered", json!({"ids": ids})).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---- decisions ----

#[derive(sqlx::FromRow)]
struct DecisionDb {
    title: String,
    details: String,
    related_discussion_id: Option<Uuid>,
    decided_at: DateTime<Utc>,
}

/// `POST /meetings/{id}/decisions`.
pub async fn create_decision(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to add decisions to this meeting".into()));
    }
    let title = required_title(req.get("title"), "title")?;
    let details = req.get("details").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if details.chars().count() > 20000 {
        return Err(ApiError::bad("details are 20000 characters at most"));
    }
    let related = parse_uuid_opt(req.get("relatedDiscussionId"), "relatedDiscussionId")?;
    if let Some(did) = related
        && !discussion_belongs(&state, id, did).await?
    {
        return Err(ApiError::bad("the related discussion doesn't belong to this meeting"));
    }
    let decided_at = parse_ts_value(req.get("decidedAt"), "decidedAt")?.unwrap_or_else(Utc::now);
    let dec_id = new_id();
    sqlx::query(
        "INSERT INTO meeting_decisions (id, meeting_id, title, details, related_discussion_id, decided_at, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(dec_id)
    .bind(id)
    .bind(&title)
    .bind(&details)
    .bind(related)
    .bind(decided_at)
    .bind(user.id)
    .execute(&state.db)
    .await?;
    record_event(&state, id, Some(user.id), "decision.created", json!({"decisionId": dec_id, "title": title})).await;
    Ok((StatusCode::CREATED, Json(json!({"id": dec_id}))))
}

/// `PATCH /meetings/{id}/decisions/{decision_id}`.
pub async fn update_decision(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, decision_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to edit decisions in this meeting".into()));
    }
    let existing: Option<DecisionDb> =
        sqlx::query_as("SELECT title, details, related_discussion_id, decided_at FROM meeting_decisions WHERE id = $1 AND meeting_id = $2")
            .bind(decision_id)
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let existing = existing.ok_or(ApiError::NotFound("decision"))?;
    let title = match req.get("title") {
        Some(v) => required_title(Some(v), "title")?,
        None => existing.title,
    };
    let details = match req.get("details") {
        Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            if s.chars().count() > 20000 {
                return Err(ApiError::bad("details are 20000 characters at most"));
            }
            s.trim().to_string()
        }
        Some(_) => return Err(ApiError::bad("details must be text")),
        None => existing.details,
    };
    let related = if req.get("relatedDiscussionId").is_some() {
        let rid = parse_uuid_opt(req.get("relatedDiscussionId"), "relatedDiscussionId")?;
        if let Some(did) = rid
            && !discussion_belongs(&state, id, did).await?
        {
            return Err(ApiError::bad("the related discussion doesn't belong to this meeting"));
        }
        rid
    } else {
        existing.related_discussion_id
    };
    let decided_at = if req.get("decidedAt").is_some() {
        parse_ts_value(req.get("decidedAt"), "decidedAt")?.ok_or_else(|| ApiError::bad("decidedAt can't be empty"))?
    } else {
        existing.decided_at
    };
    sqlx::query(
        "UPDATE meeting_decisions SET title = $3, details = $4, related_discussion_id = $5, decided_at = $6, updated_at = now()
          WHERE id = $1 AND meeting_id = $2",
    )
    .bind(decision_id)
    .bind(id)
    .bind(&title)
    .bind(&details)
    .bind(related)
    .bind(decided_at)
    .execute(&state.db)
    .await?;
    record_event(&state, id, Some(user.id), "decision.updated", json!({"decisionId": decision_id, "title": title})).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /meetings/{id}/decisions/{decision_id}`.
pub async fn delete_decision(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, decision_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to delete decisions in this meeting".into()));
    }
    let deleted = sqlx::query("DELETE FROM meeting_decisions WHERE id = $1 AND meeting_id = $2").bind(decision_id).bind(id).execute(&state.db).await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::NotFound("decision"));
    }
    record_event(&state, id, Some(user.id), "decision.deleted", json!({"decisionId": decision_id})).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---- action items ----

#[derive(sqlx::FromRow)]
struct ActionDb {
    title: String,
    description: String,
    assignee_id: Uuid,
    due_date: Option<NaiveDate>,
    priority: String,
    status: String,
    related_discussion_id: Option<Uuid>,
    issue_id: Option<Uuid>,
    completed_at: Option<DateTime<Utc>>,
}

/// Resolves an `issueId` or `issueKey` body field to a visible issue.
async fn resolve_issue_field(state: &AppState, user: &User, req: &Value) -> ApiResult<Option<Uuid>> {
    if let Some(v) = req.get("issueId") {
        match v {
            Value::Null => return Ok(None),
            Value::String(s) if s.trim().is_empty() => return Ok(None),
            Value::String(s) => {
                let id = s.trim().parse::<Uuid>().map_err(|_| ApiError::bad("issueId must be an issue id"))?;
                let (resolved, _, _) = super::issues::issue_for(state, user, &id.to_string(), Role::Viewer).await?;
                return Ok(Some(resolved));
            }
            _ => return Err(ApiError::bad("issueId must be an issue id")),
        }
    }
    if let Some(v) = req.get("issueKey") {
        match v {
            Value::Null => return Ok(None),
            Value::String(s) if s.trim().is_empty() => return Ok(None),
            Value::String(s) => {
                let (resolved, _, _) = super::issues::issue_for(state, user, s.trim(), Role::Viewer).await?;
                return Ok(Some(resolved));
            }
            _ => return Err(ApiError::bad("issueKey must be an issue key like WEB-12")),
        }
    }
    Ok(None)
}

/// `POST /meetings/{id}/actions` — adds an action item; can link an existing task or create one.
pub async fn create_action(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to add action items to this meeting".into()));
    }
    let title = required_title(req.get("title"), "title")?;
    let description = req.get("description").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if description.chars().count() > 20000 {
        return Err(ApiError::bad("description is 20000 characters at most"));
    }
    let assignee_id = parse_uuid_opt(req.get("assigneeId"), "assigneeId")?.ok_or_else(|| ApiError::bad("assigneeId is required"))?;
    validate_user(&state, user.workspace_id, assignee_id).await?;
    let due_date = parse_date_value(req.get("dueDate"), "dueDate")?;
    let priority = match req.get("priority").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(p) => normalize_priority(p)?,
        None => "medium".into(),
    };
    let status = match req.get("status").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(s) => normalize_action_status(s)?,
        None => "open".into(),
    };
    let related = parse_uuid_opt(req.get("relatedDiscussionId"), "relatedDiscussionId")?;
    if let Some(did) = related
        && !discussion_belongs(&state, id, did).await?
    {
        return Err(ApiError::bad("the related discussion doesn't belong to this meeting"));
    }
    let linked_issue = resolve_issue_field(&state, &user, &req).await?;
    let completed_at = if status == "completed" { Some(Utc::now()) } else { None };
    let aid = new_id();
    sqlx::query(
        "INSERT INTO meeting_action_items (id, meeting_id, title, description, assignee_id, due_date, priority, status, issue_id, created_by, completed_at, discussion_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(aid)
    .bind(id)
    .bind(&title)
    .bind(&description)
    .bind(assignee_id)
    .bind(due_date)
    .bind(&priority)
    .bind(&status)
    .bind(linked_issue)
    .bind(user.id)
    .bind(completed_at)
    .bind(related)
    .execute(&state.db)
    .await?;

    let want_create = req.get("createIssue").and_then(Value::as_bool).unwrap_or(false) || req.get("createTask").and_then(Value::as_bool).unwrap_or(false);
    let mut created_issue: Option<Value> = None;
    if want_create {
        if linked_issue.is_some() {
            sqlx::query("DELETE FROM meeting_action_items WHERE id = $1").bind(aid).execute(&state.db).await?;
            return Err(ApiError::Conflict("link an existing task or create a new one, not both".into()));
        }
        let project_ref = match project_ref_from_body(&req) {
            Some(r) => r,
            None => match access.row.project_id {
                Some(pid) => sqlx::query_scalar("SELECT key FROM projects WHERE id = $1").bind(pid).fetch_one(&state.db).await?,
                None => {
                    sqlx::query("DELETE FROM meeting_action_items WHERE id = $1").bind(aid).execute(&state.db).await?;
                    return Err(ApiError::bad("choose a project to create the task in"));
                }
            },
        };
        match create_in_project(&state, &user, title.clone(), description.clone(), &project_ref).await {
            Ok((issue_id, key, issue_title)) => {
                sqlx::query("UPDATE meeting_action_items SET issue_id = $2, updated_at = now() WHERE id = $1")
                    .bind(aid)
                    .bind(issue_id)
                    .execute(&state.db)
                    .await?;
                created_issue = Some(json!({"id": issue_id, "key": key, "title": issue_title}));
            }
            Err(e) => {
                let _ = sqlx::query("DELETE FROM meeting_action_items WHERE id = $1").bind(aid).execute(&state.db).await;
                return Err(e);
            }
        }
    }
    record_event(&state, id, Some(user.id), "action.created", json!({"actionId": aid, "title": title, "assigneeId": assignee_id, "issue": created_issue}))
        .await;
    Ok((StatusCode::CREATED, Json(json!({"id": aid, "issue": created_issue}))))
}

/// `PATCH /meetings/{id}/actions/{action_id}`.
pub async fn update_action(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, action_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<Value>,
) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to edit action items in this meeting".into()));
    }
    let existing: Option<ActionDb> = sqlx::query_as(
        "SELECT title, description, assignee_id, due_date, priority, status, discussion_id AS related_discussion_id, issue_id, completed_at
           FROM meeting_action_items WHERE id = $1 AND meeting_id = $2",
    )
    .bind(action_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let existing = existing.ok_or(ApiError::NotFound("action item"))?;
    let title = match req.get("title") {
        Some(v) => required_title(Some(v), "title")?,
        None => existing.title,
    };
    let description = match req.get("description") {
        Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            if s.chars().count() > 20000 {
                return Err(ApiError::bad("description is 20000 characters at most"));
            }
            s.trim().to_string()
        }
        Some(_) => return Err(ApiError::bad("description must be text")),
        None => existing.description,
    };
    let assignee_id = if req.get("assigneeId").is_some() {
        let uid = parse_uuid_opt(req.get("assigneeId"), "assigneeId")?.ok_or_else(|| ApiError::bad("assigneeId is required"))?;
        validate_user(&state, user.workspace_id, uid).await?;
        uid
    } else {
        existing.assignee_id
    };
    let due_date = if req.get("dueDate").is_some() { parse_date_value(req.get("dueDate"), "dueDate")? } else { existing.due_date };
    let priority = match req.get("priority").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(p) => normalize_priority(p)?,
        None => existing.priority,
    };
    let status = match req.get("status").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(s) => normalize_action_status(s)?,
        None => existing.status.clone(),
    };
    let related = if req.get("relatedDiscussionId").is_some() {
        let rid = parse_uuid_opt(req.get("relatedDiscussionId"), "relatedDiscussionId")?;
        if let Some(did) = rid
            && !discussion_belongs(&state, id, did).await?
        {
            return Err(ApiError::bad("the related discussion doesn't belong to this meeting"));
        }
        rid
    } else {
        existing.related_discussion_id
    };
    let issue_id =
        if req.get("issueId").is_some() || req.get("issueKey").is_some() { resolve_issue_field(&state, &user, &req).await? } else { existing.issue_id };
    let completed_at = if status == "completed" { existing.completed_at.or_else(|| Some(Utc::now())) } else { None };
    sqlx::query(
        "UPDATE meeting_action_items SET title = $3, description = $4, assignee_id = $5, due_date = $6, priority = $7, status = $8,
                discussion_id = $9, issue_id = $10, completed_at = $11, updated_at = now()
          WHERE id = $1 AND meeting_id = $2",
    )
    .bind(action_id)
    .bind(id)
    .bind(&title)
    .bind(&description)
    .bind(assignee_id)
    .bind(due_date)
    .bind(&priority)
    .bind(&status)
    .bind(related)
    .bind(issue_id)
    .bind(completed_at)
    .execute(&state.db)
    .await?;
    record_event(&state, id, Some(user.id), "action.updated", json!({"actionId": action_id, "status": status, "assigneeId": assignee_id})).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /meetings/{id}/actions/{action_id}`.
pub async fn delete_action(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path((id, action_id)): Path<(Uuid, Uuid)>) -> ApiResult<StatusCode> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to delete action items in this meeting".into()));
    }
    let deleted = sqlx::query("DELETE FROM meeting_action_items WHERE id = $1 AND meeting_id = $2").bind(action_id).bind(id).execute(&state.db).await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::NotFound("action item"));
    }
    record_event(&state, id, Some(user.id), "action.deleted", json!({"actionId": action_id})).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /meetings/{id}/actions/{action_id}/issue` — creates a project task for an action item
/// and links it. Refuses when the action item already has a task (no duplicate tasks).
pub async fn create_action_issue(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, action_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_minutes {
        return Err(ApiError::Denied("you don't have permission to create tasks for action items in this meeting".into()));
    }

    // Lock the action item to prevent concurrent duplicate task creation.
    let mut tx = state.db.begin().await?;

    let row: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT title, description, issue_id
             FROM meeting_action_items
             WHERE id = $1 AND meeting_id = $2
             FOR UPDATE",
    )
    .bind(action_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;

    let (title, description, issue_id) = row.ok_or(ApiError::NotFound("action item"))?;

    if issue_id.is_some() {
        return Err(ApiError::Conflict("this action item is already linked to a task".into()));
    }

    let project_ref = match project_ref_from_body(&req) {
        Some(r) => r,
        None => match access.row.project_id {
            Some(pid) => sqlx::query_scalar("SELECT key FROM projects WHERE id = $1").bind(pid).fetch_one(&state.db).await?,
            None => {
                return Err(ApiError::bad("choose a project to create the task in"));
            }
        },
    };

    let (created_id, key, issue_title) = create_in_project(&state, &user, title, description, &project_ref).await?;

    let updated = sqlx::query(
        "UPDATE meeting_action_items
         SET issue_id = $2, updated_at = now()
         WHERE id = $1 AND meeting_id = $3 AND issue_id IS NULL",
    )
    .bind(action_id)
    .bind(created_id)
    .bind(id)
    .execute(&mut *tx)
    .await?;

    if updated.rows_affected() != 1 {
        return Err(ApiError::Conflict("the action item could not be linked to the created task".into()));
    }

    tx.commit().await?;

    record_event(
        &state,
        id,
        Some(user.id),
        "action.task_created",
        json!({
            "actionId": action_id,
            "issueId": created_id,
            "issueKey": key
        }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "issue": {
                "id": created_id,
                "key": key,
                "title": issue_title
            }
        })),
    ))
}

// ---- attachments ----

/// `POST /meetings/{id}/attachments` — uploads meeting files (multipart; optional `discussionId`).
pub async fn upload_attachment(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
    mut mp: Multipart,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let access = meeting_access(&state, &user, id).await?;
    if !access.can_contribute {
        return Err(ApiError::Denied("only active workspace members with access to this meeting can attach files".into()));
    }

    let max = state.config.max_upload_mb.saturating_mul(1024 * 1024);
    let mut discussion_id: Option<Uuid> = None;
    let mut files: Vec<(String, String, Vec<u8>)> = Vec::new();

    while let Some(field) = mp.next_field().await.map_err(|e| ApiError::bad(format!("upload: {e}")))? {
        if field.name() == Some("discussionId") {
            if let Ok(text) = field.text().await {
                let t = text.trim();
                if !t.is_empty() {
                    discussion_id = Some(t.parse::<Uuid>().map_err(|_| ApiError::bad("discussionId must be an id"))?);
                }
            }
            continue;
        }

        let Some(name) = field.file_name().map(|n| n.replace(['/', '\\', '\0'], "_")).filter(|n| !n.trim().is_empty()) else {
            continue;
        };

        let name: String = name.chars().take(200).collect();
        let mime = field.content_type().map(str::to_string).unwrap_or_else(|| mime_guess::from_path(&name).first_or_octet_stream().to_string());

        let mut data = Vec::new();
        let mut field = field;

        while let Some(chunk) = field.chunk().await.map_err(|e| ApiError::bad(format!("upload: {e}")))? {
            data.extend_from_slice(&chunk);
            if data.len() as u64 > max {
                return Err(ApiError::TooLarge);
            }
        }

        files.push((name, mime, data));
    }

    if files.is_empty() {
        return Err(ApiError::bad("no file in the upload"));
    }

    if let Some(did) = discussion_id
        && !discussion_belongs(&state, id, did).await?
    {
        return Err(ApiError::bad("the discussion doesn't belong to this meeting"));
    }

    for (name, _, data) in &files {
        crate::files::check(&state, user.workspace_id, name, data).await?;
    }

    // Keep database changes together and track blobs for cleanup on failure.
    let mut tx = state.db.begin().await?;

    // Lock the meeting row to serialize uploads against meeting deletion.
    let meeting_exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM meetings
         WHERE id = $1 AND workspace_id = $2
         FOR UPDATE",
    )
    .bind(id)
    .bind(user.workspace_id)
    .fetch_optional(&mut *tx)
    .await?;

    if meeting_exists.is_none() {
        return Err(ApiError::NotFound("meeting"));
    }

    let mut uploaded_keys: Vec<String> = Vec::new();
    let mut created: Vec<(Uuid, String, String, i64)> = Vec::new();
    let mut out = Vec::new();

    for (name, mime, data) in files {
        let aid = new_id();
        let key = format!("meeting-attachments/{id}/{aid}");
        let size = data.len() as i64;

        if let Err(e) = state.blobs.put(&ObjPath::from(key.clone()), data.into()).await {
            let _ = tx.rollback().await;
            for uploaded_key in &uploaded_keys {
                let _ = state.blobs.delete(&ObjPath::from(uploaded_key.clone())).await;
            }
            return Err(ApiError::Internal(anyhow::anyhow!("storage: {e}")));
        }

        uploaded_keys.push(key.clone());

        let insert = sqlx::query(
            "INSERT INTO meeting_attachments (id, meeting_id, name, mime, size, storage_key, uploaded_by, discussion_id) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(aid)
        .bind(id)
        .bind(&name)
        .bind(&mime)
        .bind(size)
        .bind(&key)
        .bind(user.id)
        .bind(discussion_id)
        .execute(&mut *tx)
        .await;

        if let Err(e) = insert {
            let _ = tx.rollback().await;
            for uploaded_key in &uploaded_keys {
                let _ = state.blobs.delete(&ObjPath::from(uploaded_key.clone())).await;
            }
            return Err(e.into());
        }

        created.push((aid, name.clone(), key, size));
        out.push(json!({
            "id": aid,
            "name": name,
            "mime": mime,
            "size": size,
            "discussionId": discussion_id,
            "uploadedBy": {"id": user.id, "name": user.name},
            "canDelete": true,
            "url": format!("/api/meeting-attachments/{aid}")
        }));
    }

    tx.commit().await?;

    for (aid, name, _, _) in created {
        record_event(&state, id, Some(user.id), "attachment.added", json!({"attachmentId": aid, "name": name})).await;
    }

    Ok((StatusCode::CREATED, Json(json!(out))))
}

async fn meeting_attachment(state: &AppState, id: Uuid) -> ApiResult<(Uuid, String, String, String, i64, Option<Uuid>)> {
    sqlx::query_as("SELECT meeting_id, name, mime, storage_key, size, uploaded_by FROM meeting_attachments WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::NotFound("attachment"))
}

/// `GET /meeting-attachments/{id}`.
pub async fn download_attachment(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<Uuid>) -> ApiResult<Response> {
    let (meeting, name, mime, key, size, _) = meeting_attachment(&state, id).await?;
    meeting_access(&state, &user, meeting).await?;
    super::attachments::serve(&state, &name, mime, key, size).await
}

/// `DELETE /meeting-attachments/{id}` — uploader only.
pub async fn delete_attachment(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    let (meeting, name, _, key, _, uploaded_by) = meeting_attachment(&state, id).await?;
    let access = meeting_access(&state, &user, meeting).await?;

    if !uploaded_by.is_some_and(|author_id| can_modify_contribution(access.can_contribute, author_id, user.id)) {
        return Err(ApiError::Denied("you can only delete your own attachments".into()));
    }

    // Lock the database row inside a transaction while verifying author ownership before removing the blob.
    let mut tx = state.db.begin().await?;
    let locked: Option<(Option<Uuid>, String)> =
        sqlx::query_as("SELECT uploaded_by, storage_key FROM meeting_attachments WHERE id = $1 AND meeting_id = $2 FOR UPDATE")
            .bind(id)
            .bind(meeting)
            .fetch_optional(&mut *tx)
            .await?;
    let (locked_author, locked_key) = locked.ok_or(ApiError::NotFound("attachment"))?;
    if !locked_author.is_some_and(|author_id| can_modify_contribution(access.can_contribute, author_id, user.id)) {
        return Err(ApiError::Denied("you can only delete your own attachments".into()));
    }

    // Delete the stored object first. Treat an already-missing object as success
    // so a retry can finish removing the database record.
    match state.blobs.delete(&ObjPath::from(if locked_key.is_empty() { key } else { locked_key })).await {
        Ok(()) => {}
        Err(object_store::Error::NotFound { .. }) => {}
        Err(e) => {
            return Err(ApiError::Internal(anyhow::anyhow!("storage: {e}")));
        }
    }

    sqlx::query("DELETE FROM meeting_attachments WHERE id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO meeting_events (id, meeting_id, actor_id, action, data) VALUES ($1, $2, $3, $4, $5)")
        .bind(new_id())
        .bind(meeting)
        .bind(user.id)
        .bind("attachment.deleted")
        .bind(json!({"attachmentId": id, "name": name}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(StatusCode::NO_CONTENT)
}

// ---- detail and export ----

async fn detail_json(state: &AppState, user: &User, access: &Access) -> ApiResult<Value> {
    let row = &access.row;
    let tz = workspace_tz(state, user.workspace_id).await;

    let project: Option<(Uuid, String, String)> =
        sqlx::query_as("SELECT id, key, name FROM projects WHERE id = $1").bind(row.project_id).fetch_optional(&state.db).await?;
    let organization: Option<(Uuid, String)> = match row.organization_id {
        Some(oid) => sqlx::query_as("SELECT id, name FROM organizations WHERE id = $1").bind(oid).fetch_optional(&state.db).await?,
        None => None,
    };
    let organizer: Option<(Uuid, String)> = sqlx::query_as("SELECT id, name FROM users WHERE id = $1").bind(row.organizer_id).fetch_optional(&state.db).await?;
    let mom_saved_by: Option<(Uuid, String)> = match row.mom_saved_by {
        Some(uid) => sqlx::query_as("SELECT id, name FROM users WHERE id = $1").bind(uid).fetch_optional(&state.db).await?,
        None => None,
    };

    #[derive(sqlx::FromRow)]
    struct ParticipantRow {
        user_id: Uuid,
        name: String,
        email: Option<String>,
        role: String,
        attendance: String,
        added_at: DateTime<Utc>,
        added_after_meeting: bool,
        added_by: Option<Uuid>,
        added_by_name: Option<String>,
        department: Option<String>,
        designation: Option<String>,
        employee_number: Option<String>,
    }
    let participants: Vec<ParticipantRow> = sqlx::query_as(
        "SELECT p.user_id, u.name, u.email, u.role, p.attendance, p.added_at, p.added_after_meeting,
                p.added_by, ab.name AS added_by_name, e.department, e.designation, e.employee_number
           FROM meeting_participants p
           JOIN users u ON u.id = p.user_id
           LEFT JOIN users ab ON ab.id = p.added_by
           LEFT JOIN employees e ON e.user_id = u.id AND e.workspace_id = u.workspace_id
          WHERE p.meeting_id = $1 ORDER BY lower(u.name)",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct DiscMemberRow {
        discussion_id: Uuid,
        user_id: Uuid,
        name: String,
        department: Option<String>,
        designation: Option<String>,
        added_by: Option<Uuid>,
        added_at: DateTime<Utc>,
    }
    let disc_members: Vec<DiscMemberRow> = sqlx::query_as(
        "SELECT dm.discussion_id, dm.user_id, u.name, e.department, e.designation, dm.added_by, dm.added_at
           FROM meeting_discussion_members dm
           JOIN meeting_discussions d ON d.id = dm.discussion_id
           JOIN users u ON u.id = dm.user_id
           LEFT JOIN employees e ON e.user_id = u.id AND e.workspace_id = u.workspace_id
          WHERE d.meeting_id = $1 ORDER BY lower(u.name)",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct ContributionRow {
        id: Uuid,
        discussion_id: Option<Uuid>,
        author_id: Uuid,
        author_name: String,
        author_department: Option<String>,
        content: String,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    }
    let contributions: Vec<ContributionRow> = sqlx::query_as(
        "SELECT c.id, c.discussion_id, c.author_id, u.name AS author_name, e.department AS author_department,
                c.content, c.created_at, c.updated_at
           FROM meeting_contributions c
           JOIN users u ON u.id = c.author_id
           LEFT JOIN employees e ON e.user_id = u.id AND e.workspace_id = u.workspace_id
          WHERE c.meeting_id = $1 ORDER BY c.created_at ASC, c.id ASC",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct RecordingLinkRow {
        id: Uuid,
        author_id: Uuid,
        author_name: String,
        url: String,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    }
    let recording_links: Vec<RecordingLinkRow> = sqlx::query_as(
        "SELECT rl.id, rl.author_id, u.name AS author_name, rl.url, rl.created_at, rl.updated_at
           FROM meeting_recording_links rl
           JOIN users u ON u.id = rl.author_id
          WHERE rl.meeting_id = $1 ORDER BY rl.created_at ASC, rl.id ASC",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct DiscussionRow {
        id: Uuid,
        title: String,
        details: String,
        responsible_id: Option<Uuid>,
        responsible_name: Option<String>,
        discussion_at: DateTime<Utc>,
        position: f64,
        created_by: Option<Uuid>,
        created_by_name: Option<String>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    }
    let discussions: Vec<DiscussionRow> = sqlx::query_as(
        "SELECT d.id, d.title, d.details, d.responsible_id, ru.name AS responsible_name, d.discussion_at, d.position,
                d.created_by, cu.name AS created_by_name, d.created_at, d.updated_at
           FROM meeting_discussions d
           LEFT JOIN users ru ON ru.id = d.responsible_id
           LEFT JOIN users cu ON cu.id = d.created_by
          WHERE d.meeting_id = $1 ORDER BY d.position, d.discussion_at, d.created_at",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct DecisionRow {
        id: Uuid,
        title: String,
        details: String,
        related_discussion_id: Option<Uuid>,
        decided_at: DateTime<Utc>,
        created_by: Option<Uuid>,
        created_by_name: Option<String>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    }
    let decisions: Vec<DecisionRow> = sqlx::query_as(
        "SELECT d.id, d.title, d.details, d.related_discussion_id, d.decided_at, d.created_by, cu.name AS created_by_name, d.created_at, d.updated_at
           FROM meeting_decisions d LEFT JOIN users cu ON cu.id = d.created_by
          WHERE d.meeting_id = $1 ORDER BY d.decided_at, d.created_at",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct ActionRow {
        id: Uuid,
        title: String,
        description: String,
        assignee_id: Uuid,
        assignee_name: Option<String>,
        assignee_email: Option<String>,
        due_date: Option<NaiveDate>,
        priority: String,
        status: String,
        issue_id: Option<Uuid>,
        issue_key: Option<String>,
        issue_title: Option<String>,
        related_discussion_id: Option<Uuid>,
        completed_at: Option<DateTime<Utc>>,
        created_by: Option<Uuid>,
        created_by_name: Option<String>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    }
    let actions: Vec<ActionRow> = sqlx::query_as(
        "SELECT a.id, a.title, a.description, a.assignee_id, u.name AS assignee_name, u.email AS assignee_email, a.due_date,
                a.priority, a.status, a.issue_id, CASE WHEN i.id IS NULL THEN NULL ELSE p.key || '-' || i.number END AS issue_key,
                i.title AS issue_title, a.discussion_id AS related_discussion_id, a.completed_at, a.created_by, cu.name AS created_by_name,
                a.created_at, a.updated_at
           FROM meeting_action_items a
           LEFT JOIN users u ON u.id = a.assignee_id
           LEFT JOIN users cu ON cu.id = a.created_by
           LEFT JOIN issues i ON i.id = a.issue_id
           LEFT JOIN projects p ON p.id = i.project_id
          WHERE a.meeting_id = $1 ORDER BY a.created_at",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct AttachmentRow {
        id: Uuid,
        name: String,
        mime: String,
        size: i64,
        discussion_id: Option<Uuid>,
        uploaded_by: Option<Uuid>,
        uploaded_by_name: Option<String>,
        created_at: DateTime<Utc>,
    }
    let attachments: Vec<AttachmentRow> = sqlx::query_as(
        "SELECT a.id, a.name, a.mime, a.size, a.discussion_id, a.uploaded_by, u.name AS uploaded_by_name, a.created_at
           FROM meeting_attachments a LEFT JOIN users u ON u.id = a.uploaded_by
          WHERE a.meeting_id = $1 ORDER BY a.created_at",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    #[derive(sqlx::FromRow)]
    struct EventRow {
        id: Uuid,
        actor_id: Option<Uuid>,
        actor_name: Option<String>,
        action: String,
        data: Value,
        created_at: DateTime<Utc>,
    }
    let events: Vec<EventRow> = sqlx::query_as(
        "SELECT e.id, e.actor_id, u.name AS actor_name, e.action, e.data, e.created_at
           FROM meeting_events e LEFT JOIN users u ON u.id = e.actor_id
          WHERE e.meeting_id = $1 ORDER BY e.created_at DESC, e.id DESC LIMIT 200",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    let hide_email = user.is_guest();
    let attachments_json: Vec<Value> = attachments
        .iter()
        .map(|a| {
            json!({
                "id": a.id, "name": a.name, "mime": a.mime, "size": a.size, "discussionId": a.discussion_id,
                "uploadedBy": a.uploaded_by.map(|id| json!({"id": id, "name": a.uploaded_by_name})),
                "canDelete": a.uploaded_by.is_some_and(|author_id| can_modify_contribution(access.can_contribute, author_id, user.id)),
                "createdAt": a.created_at, "url": format!("/api/meeting-attachments/{}", a.id),
            })
        })
        .collect();
    let recording_links_json: Vec<Value> = recording_links
        .iter()
        .map(|rl| {
            json!({
                "id": rl.id, "url": rl.url,
                "author": { "id": rl.author_id, "name": rl.author_name },
                "createdAt": rl.created_at, "updatedAt": rl.updated_at,
                "canEdit": can_modify_contribution(access.can_contribute, rl.author_id, user.id),
            })
        })
        .collect();
    let decisions_json: Vec<Value> = decisions
        .iter()
        .map(|d| {
            json!({
                "id": d.id, "title": d.title, "details": d.details, "relatedDiscussionId": d.related_discussion_id,
                "decidedAt": d.decided_at, "createdBy": d.created_by.map(|id| json!({"id": id, "name": d.created_by_name})),
                "createdAt": d.created_at, "updatedAt": d.updated_at,
            })
        })
        .collect();
    let actions_json: Vec<Value> = actions
        .iter()
        .map(|a| {
            json!({
                "id": a.id, "title": a.title, "description": a.description,
                "assignee": {
                    "id": a.assignee_id, "name": a.assignee_name, "email": if hide_email { None } else { a.assignee_email.clone() },
                },
                "assigneeId": a.assignee_id, "assigneeName": a.assignee_name, "assigneeEmail": if hide_email { None } else { a.assignee_email.clone() },
                "dueDate": a.due_date, "priority": a.priority, "status": a.status,
                "issueId": a.issue_id, "issue": match (a.issue_id, a.issue_key.clone(), a.issue_title.clone()) {
                    (Some(id), Some(key), Some(title)) => json!({"id": id, "key": key, "title": title}),
                    _ => Value::Null,
                },
                "relatedDiscussionId": a.related_discussion_id, "completedAt": a.completed_at,
                "createdBy": a.created_by.map(|id| json!({"id": id, "name": a.created_by_name})),
                "createdAt": a.created_at, "updatedAt": a.updated_at,
            })
        })
        .collect();
    let contributions_json: Vec<Value> = contributions
        .iter()
        .map(|c| {
            json!({
                "id": c.id, "discussionId": c.discussion_id, "content": c.content,
                "author": { "id": c.author_id, "name": c.author_name, "department": c.author_department },
                "createdAt": c.created_at, "updatedAt": c.updated_at,
                "canEdit": can_modify_contribution(access.can_contribute, c.author_id, user.id),
            })
        })
        .collect();
    let discussions_json: Vec<Value> = discussions
        .iter()
        .map(|d| {
            let members: Vec<Value> = disc_members
                .iter()
                .filter(|m| m.discussion_id == d.id)
                .map(|m| {
                    json!({
                        "userId": m.user_id, "name": m.name, "department": m.department,
                        "designation": m.designation, "addedBy": m.added_by, "addedAt": m.added_at,
                    })
                })
                .collect();
            let member_ids: Vec<Uuid> = disc_members.iter().filter(|m| m.discussion_id == d.id).map(|m| m.user_id).collect();
            json!({
                "id": d.id, "title": d.title, "details": d.details, "position": d.position, "discussionAt": d.discussion_at,
                "responsibleId": d.responsible_id,
                "responsible": d.responsible_id.map(|id| json!({"id": id, "name": d.responsible_name})),
                "memberIds": member_ids,
                "members": members,
                "createdBy": d.created_by.map(|id| json!({"id": id, "name": d.created_by_name})),
                "createdAt": d.created_at, "updatedAt": d.updated_at,
                "attachments": attachments_json.iter().filter(|a| a["discussionId"] == json!(d.id)).cloned().collect::<Vec<_>>(),
                "decisions": decisions_json.iter().filter(|x| x["relatedDiscussionId"] == json!(d.id)).cloned().collect::<Vec<_>>(),
                "actionItems": actions_json.iter().filter(|x| x["relatedDiscussionId"] == json!(d.id)).cloned().collect::<Vec<_>>(),
                "contributions": contributions_json.iter().filter(|x| x["discussionId"] == json!(d.id)).cloned().collect::<Vec<_>>(),
            })
        })
        .collect();

    let mut out = Map::new();
    out.insert("id".into(), json!(row.id));
    out.insert("meetingType".into(), json!(row.meeting_type));
    out.insert("title".into(), json!(row.title));
    out.insert("description".into(), json!(row.description));
    out.insert("location".into(), json!(row.location));
    out.insert("roomNumber".into(), json!(row.room_number));
    out.insert("momNotes".into(), json!(row.mom_notes));
    out.insert("recordingUrl".into(), json!(row.recording_url));
    out.insert("momSavedAt".into(), json!(row.mom_saved_at));
    out.insert("momSavedBy".into(), json!(mom_saved_by.as_ref().map(|(id, name)| json!({"id": id, "name": name}))));
    out.insert("status".into(), json!(row.status));
    out.insert("timeZone".into(), json!(tz.name()));
    out.insert("organizerId".into(), json!(row.organizer_id));
    out.insert("organizer".into(), json!(organizer.as_ref().map(|(id, name)| json!({"id": id, "name": name}))));
    out.insert("organization".into(), json!(organization.as_ref().map(|(id, name)| json!({"id": id, "name": name}))));
    out.insert("project".into(), json!(project.as_ref().map(|(id, key, name)| json!({"id": id, "key": key, "name": name}))));
    out.insert("createdBy".into(), json!(row.created_by));
    out.insert("createdAt".into(), json!(row.created_at));
    out.insert("updatedAt".into(), json!(row.updated_at));
    out.insert(
        "participants".into(),
        json!(
            participants
                .iter()
                .map(|p| json!({
                    "userId": p.user_id, "name": p.name, "email": if hide_email { None } else { p.email.clone() }, "role": p.role,
                    "attendance": p.attendance, "addedAt": p.added_at,
                    "addedAfterMeeting": p.added_after_meeting,
                    "addedBy": p.added_by.map(|id| json!({"id": id, "name": p.added_by_name})),
                    "department": p.department, "designation": p.designation, "employeeNumber": p.employee_number,
                }))
                .collect::<Vec<_>>()
        ),
    );
    out.insert("discussions".into(), json!(discussions_json));
    out.insert("decisions".into(), json!(decisions_json));
    out.insert("actionItems".into(), json!(actions_json));
    out.insert("attachments".into(), json!(attachments_json));
    out.insert("contributions".into(), json!(contributions_json));
    out.insert("recordingLinks".into(), json!(recording_links_json));
    out.insert(
        "events".into(),
        json!(
            events
                .iter()
                .map(|e| json!({
                    "id": e.id, "actorId": e.actor_id, "actor": e.actor_id.map(|id| json!({"id": id, "name": e.actor_name})),
                    "action": e.action, "data": e.data, "createdAt": e.created_at,
                }))
                .collect::<Vec<_>>()
        ),
    );
    out.insert(
        "permissions".into(),
        json!({
            "canEdit": access.can_manage,
            "canManageParticipants": access.can_manage,
            "canManageMinutes": access.can_minutes,
            "canSaveMom": access.can_manage,
            "canTagMembers": access.can_manage,
            "canContribute": access.can_contribute,
            "canDelete": access.can_manage,
            "canUpdateOwnAttendance": access.participant,
            "isParticipant": access.participant,
        }),
    );
    add_local_times(&mut out, row.start_at, row.end_at, tz);
    Ok(Value::Object(out))
}

/// `GET /meetings/{id}/minutes.md` — printable Markdown export of the meeting minutes.
pub async fn minutes_markdown(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<Uuid>) -> ApiResult<Response> {
    let access = meeting_access(&state, &user, id).await?;
    let detail = detail_json(&state, &user, &access).await?;
    let mut md = String::new();
    md.push_str(&format!("# {}\n\n", detail["title"].as_str().unwrap_or("Meeting")));
    let kind = if detail["meetingType"] == "project" { "Project Meeting" } else { "General Company Meeting" };
    md.push_str(&format!("- **Type:** {kind}\n"));
    if let Some(o) = detail["organization"]["name"].as_str() {
        md.push_str(&format!("- **Organization:** {o}\n"));
    }
    if let Some(p) = detail["project"]["name"].as_str() {
        md.push_str(&format!("- **Project:** {} ({})\n", p, detail["project"]["key"].as_str().unwrap_or("")));
    }
    md.push_str(&format!(
        "- **Date:** {} {}–{} ({})\n",
        detail["date"].as_str().unwrap_or(""),
        detail["startTime"].as_str().unwrap_or(""),
        detail["endTime"].as_str().unwrap_or(""),
        detail["timeZone"].as_str().unwrap_or("UTC")
    ));
    let mins = detail["durationMinutes"].as_i64().unwrap_or(0);
    md.push_str(&format!("- **Duration:** {}h {:02}m\n", mins / 60, mins % 60));
    if let Some(rn) = detail["roomNumber"].as_str().filter(|s| !s.is_empty()) {
        md.push_str(&format!("- **Room:** {rn}\n"));
    }
    if let Some(l) = detail["location"].as_str().filter(|s| !s.is_empty()) {
        md.push_str(&format!("- **Location / link:** {l}\n"));
    }
    if let Some(rec) = detail["recordingUrl"].as_str().filter(|s| !s.is_empty()) {
        let already = detail["recordingLinks"].as_array().is_some_and(|arr| arr.iter().any(|rl| rl["url"].as_str().map(str::trim) == Some(rec.trim())));
        if !already {
            md.push_str(&format!("- **Recording:** {rec}\n"));
        }
    }
    if let Some(rls) = detail["recordingLinks"].as_array().filter(|a| !a.is_empty()) {
        md.push_str("- **Recordings:**\n");
        for rl in rls {
            md.push_str(&format!("  - {} ({})\n", rl["url"].as_str().unwrap_or(""), rl["author"]["name"].as_str().unwrap_or("")));
        }
    }
    if let Some(o) = detail["organizer"]["name"].as_str() {
        md.push_str(&format!("- **Organizer:** {o}\n"));
    }
    md.push_str(&format!("- **Status:** {}\n\n", detail["status"].as_str().unwrap_or("")));
    if let Some(d) = detail["description"].as_str().filter(|s| !s.is_empty()) {
        md.push_str(&format!("## Description\n\n{d}\n\n"));
    }
    md.push_str("## Participants\n\n");
    if let Some(ps) = detail["participants"].as_array() {
        for p in ps {
            md.push_str(&format!(
                "- {} ({}) — {}\n",
                p["name"].as_str().unwrap_or(""),
                p["role"].as_str().unwrap_or(""),
                p["attendance"].as_str().unwrap_or("")
            ));
        }
    }
    md.push_str("\n## Minutes of Meeting (MoM)\n\n");
    if let Some(ds) = detail["discussions"].as_array() {
        if ds.is_empty() {
            md.push_str("_No discussion points recorded._\n\n");
        } else {
            md.push_str("| List of MoM | Discussion Point | Involved Members |\n|---|---|---|\n");
            for (idx, d) in ds.iter().enumerate() {
                let text = d["details"].as_str().filter(|s| !s.is_empty()).or_else(|| d["title"].as_str()).unwrap_or("").replace('\n', " ").replace('|', "\\|");
                let members: Vec<&str> = d["members"].as_array().map(|arr| arr.iter().filter_map(|m| m["name"].as_str()).collect()).unwrap_or_default();
                let members_str = if members.is_empty() { d["responsible"]["name"].as_str().unwrap_or("—").to_string() } else { members.join(", ") };
                md.push_str(&format!("| {} | {} | {} |\n", idx + 1, text, members_str.replace('|', "\\|")));
            }
            md.push('\n');
        }
    }
    if let Some(notes) = detail["momNotes"].as_str().filter(|s| !s.is_empty()) {
        md.push_str(&format!("### Notes\n\n{notes}\n\n"));
    }
    if let Some(cs) = detail["contributions"].as_array().filter(|a| !a.is_empty()) {
        md.push_str("### Member Contributions\n\n");
        for c in cs {
            md.push_str(&format!(
                "- **{}** ({}): {}\n",
                c["author"]["name"].as_str().unwrap_or(""),
                c["createdAt"].as_str().unwrap_or(""),
                c["content"].as_str().unwrap_or("")
            ));
        }
        md.push('\n');
    }
    md.push_str("## Decisions\n\n");
    if let Some(ds) = detail["decisions"].as_array() {
        if ds.is_empty() {
            md.push_str("_No decisions recorded._\n\n");
        }
        for d in ds {
            md.push_str(&format!("- **{}**", d["title"].as_str().unwrap_or("")));
            let det = d["details"].as_str().unwrap_or("");
            if !det.is_empty() {
                md.push_str(&format!(" — {det}"));
            }
            md.push('\n');
        }
    }
    md.push_str("\n## Action Items\n\n");
    if let Some(acts) = detail["actionItems"].as_array() {
        if acts.is_empty() {
            md.push_str("_No action items._\n\n");
        }
        for a in acts {
            md.push_str(&format!(
                "- [{}] **{}** — {} · due {} · priority {} · status {}\n",
                if a["status"] == "completed" { "x" } else { " " },
                a["title"].as_str().unwrap_or(""),
                a["assigneeName"].as_str().unwrap_or("Unassigned"),
                a["dueDate"].as_str().unwrap_or("—"),
                a["priority"].as_str().unwrap_or(""),
                a["status"].as_str().unwrap_or("")
            ));
            if let Some(k) = a["issue"]["key"].as_str() {
                md.push_str(&format!("  - Linked task: {k}\n"));
            }
        }
    }
    let body = md;
    Ok((
        [
            (header::CONTENT_TYPE, "text/markdown; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"meeting-minutes-{}.md\"", id)),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_meeting_urls_reject_untrusted_hosts() {
        let id = Uuid::parse_str("01941234-5678-7abc-8def-123456789abc").unwrap();
        let base = "https://pms.example.com/";
        assert_eq!(safe_meeting_url(base, &json!({"meetingId": id.to_string()})), format!("https://pms.example.com/meetings/{id}"));
        assert_eq!(
            safe_meeting_url(base, &json!({"meetingId": id.to_string(), "url": "https://evil.example/phish"})),
            format!("https://pms.example.com/meetings/{id}")
        );
        assert_eq!(safe_meeting_url(base, &json!({"url": format!("/meetings/{id}")})), format!("https://pms.example.com/meetings/{id}"));
        for bad in [
            json!({"url": "https://evil.example/meetings/123"}),
            json!({"url": "//evil.example/meetings/123"}),
            json!({"url": "@evil.example"}),
            json!({"url": format!("/meetings/{id}?redirect=https://evil.example")}),
            json!({"url": "/meetings/../admin"}),
            json!({"meetingId": "not-a-uuid", "url": "https://evil.example"}),
            json!({}),
        ] {
            assert_eq!(safe_meeting_url(base, &bad), "https://pms.example.com/meetings", "{bad}");
        }
    }

    #[test]
    fn mute_lookup_fails_closed_for_email() {
        assert_eq!(classify_mute_lookup::<&str>(Ok(Some(false))), MuteDecision::Notify);
        assert_eq!(classify_mute_lookup::<&str>(Ok(Some(true))), MuteDecision::SkipAll);
        assert_eq!(classify_mute_lookup::<&str>(Ok(None)), MuteDecision::SkipEmail);
        assert_eq!(classify_mute_lookup(Err("db timeout")), MuteDecision::SkipEmail);
    }

    #[test]
    fn contribution_permissions_by_role_and_status() {
        assert!(can_user_contribute("owner", "active", true));
        assert!(can_user_contribute("admin", "active", true));
        assert!(can_user_contribute("member", "active", true));
        assert!(!can_user_contribute("guest", "active", true));
        assert!(!can_user_contribute("member", "active", false));
        assert!(!can_user_contribute("admin", "active", false));
        assert!(!can_user_contribute("member", "deactivated", true));
        assert!(!can_user_contribute("owner", "invited", true));
        assert!(!can_user_contribute("unknown", "active", true));

        let author = Uuid::new_v4();
        let other = Uuid::new_v4();
        assert!(can_modify_contribution(true, author, author));
        assert!(!can_modify_contribution(true, author, other));
        assert!(!can_modify_contribution(false, author, author));
    }
}
