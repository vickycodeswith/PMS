//! Employee profiles (an additive extension of PMS users) and optional HRM import.

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::app::{AppState, audit, new_id};
use crate::auth::{CurrentUser, require_admin};
use crate::error::{ApiError, ApiResult};
use crate::hrm::{HrmConnector, HrmEmployee, HttpHrmConnector};

#[derive(sqlx::FromRow)]
struct EmployeeRow {
    user_id: Uuid,
    name: String,
    email: Option<String>,
    role: String,
    user_status: String,
    profile_id: Option<Uuid>,
    employee_number: Option<String>,
    department: Option<String>,
    designation: Option<String>,
    employment_type: Option<String>,
    manager_id: Option<Uuid>,
    manager_name: Option<String>,
    joining_date: Option<chrono::NaiveDate>,
    employment_status: Option<String>,
    can_create_company_meetings: Option<bool>,
    hrm_external_id: Option<String>,
    hrm_synced_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// `GET /employees` — every non-removed person in the workspace with their optional employee
/// profile (admins).
pub async fn list(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    let rows: Vec<EmployeeRow> = sqlx::query_as(
        "SELECT u.id AS user_id, u.name, u.email, u.role, u.status AS user_status,
                e.id AS profile_id, e.employee_number, e.department, e.designation, e.employment_type,
                e.manager_id, m.name AS manager_name, e.joining_date, e.status AS employment_status,
                e.can_create_company_meetings, e.hrm_external_id, e.hrm_synced_at
           FROM users u
           LEFT JOIN employees e ON e.user_id = u.id AND e.workspace_id = u.workspace_id
           LEFT JOIN users m ON m.id = e.manager_id
          WHERE u.workspace_id = $1 AND NOT (u.preferences ? 'removed')
          ORDER BY lower(u.name)",
    )
    .bind(user.workspace_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!(
        rows.into_iter()
            .map(|r| json!({
                "userId": r.user_id, "name": r.name, "email": r.email, "role": r.role, "userStatus": r.user_status,
                "hasProfile": r.profile_id.is_some(),
                "employeeNumber": r.employee_number, "department": r.department, "designation": r.designation,
                "employmentType": r.employment_type.unwrap_or_else(|| "full_time".into()),
                "managerId": r.manager_id, "managerName": r.manager_name, "joiningDate": r.joining_date,
                "employmentStatus": r.employment_status.unwrap_or_else(|| "active".into()),
                "canCreateCompanyMeetings": r.can_create_company_meetings.unwrap_or(false),
                "hrmExternalId": r.hrm_external_id, "hrmSyncedAt": r.hrm_synced_at,
            }))
            .collect::<Vec<_>>()
    )))
}

fn clean_text(v: &Value, max: usize) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(max).collect())
}

fn employment_type(v: Option<&str>) -> ApiResult<String> {
    match v.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok("full_time".into()),
        Some(s) => match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "full_time" | "fulltime" | "permanent" => Ok("full_time".into()),
            "part_time" | "parttime" => Ok("part_time".into()),
            "contract" | "contractor" => Ok("contract".into()),
            "intern" | "internship" => Ok("intern".into()),
            other => Err(ApiError::bad(format!("unknown employment type {other}"))),
        },
    }
}

fn employment_status(v: Option<&str>) -> ApiResult<String> {
    match v.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok("active".into()),
        Some(s) => match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "active" => Ok("active".into()),
            "on_leave" | "leave" => Ok("on_leave".into()),
            "terminated" | "inactive" | "left" => Ok("terminated".into()),
            other => Err(ApiError::bad(format!("unknown employment status {other}"))),
        },
    }
}

/// `PUT /employees/{userId}` — create or update the employee profile extension for a person
/// in the workspace without touching their account or existing project data.
pub async fn upsert(State(state): State<AppState>, CurrentUser(user): CurrentUser, Path(user_id): Path<Uuid>, Json(req): Json<Value>) -> ApiResult<StatusCode> {
    require_admin(&user)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1 AND workspace_id = $2 AND NOT (preferences ? 'removed'))")
        .bind(user_id)
        .bind(user.workspace_id)
        .fetch_one(&state.db)
        .await?;
    if !exists {
        return Err(ApiError::NotFound("person"));
    }
    type Existing = (Option<String>, Option<String>, Option<String>, String, Option<Uuid>, Option<chrono::NaiveDate>, String, bool);
    let existing: Option<Existing> = sqlx::query_as(
        "SELECT employee_number, department, designation, employment_type, manager_id, joining_date, status, can_create_company_meetings
           FROM employees WHERE user_id = $1 AND workspace_id = $2",
    )
    .bind(user_id)
    .bind(user.workspace_id)
    .fetch_optional(&state.db)
    .await?;
    let (cur_num, cur_dept, cur_desig, cur_type, cur_mgr, cur_join, cur_status, cur_can) =
        existing.unwrap_or((None, None, None, "full_time".into(), None, None, "active".into(), false));
    let employee_number = if req.get("employeeNumber").is_some() { clean_text(&req["employeeNumber"], 80) } else { cur_num };
    let department = if req.get("department").is_some() { clean_text(&req["department"], 120) } else { cur_dept };
    let designation = if req.get("designation").is_some() { clean_text(&req["designation"], 120) } else { cur_desig };
    let employment_type = if req.get("employmentType").is_some() { employment_type(req["employmentType"].as_str())? } else { cur_type };
    let employment_status = if req.get("employmentStatus").is_some() { employment_status(req["employmentStatus"].as_str())? } else { cur_status };
    let manager_id = if req.get("managerId").is_some() {
        match req["managerId"].as_str().filter(|s| !s.is_empty()) {
            Some(s) => {
                let id = s.parse::<Uuid>().map_err(|_| ApiError::bad("managerId must be a person's id"))?;
                if id == user_id {
                    return Err(ApiError::bad("a person can't be their own manager"));
                }
                let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1 AND workspace_id = $2)")
                    .bind(id)
                    .bind(user.workspace_id)
                    .fetch_one(&state.db)
                    .await?;
                if !ok {
                    return Err(ApiError::bad("the manager must be a person in this workspace"));
                }
                Some(id)
            }
            None => None,
        }
    } else {
        cur_mgr
    };
    let joining_date = if req.get("joiningDate").is_some() {
        match req["joiningDate"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(s) => Some(chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| ApiError::bad("joiningDate must be YYYY-MM-DD"))?),
            None => None,
        }
    } else {
        cur_join
    };
    let can_create = req
        .get("canCreateCompanyMeetings")
        .map(|v| v.as_bool().ok_or_else(|| ApiError::bad("canCreateCompanyMeetings must be true or false")))
        .transpose()?
        .unwrap_or(cur_can);
    sqlx::query(
        "INSERT INTO employees (id, workspace_id, user_id, employee_number, department, designation, employment_type, manager_id, joining_date, status, can_create_company_meetings, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         ON CONFLICT (user_id) DO UPDATE SET
           employee_number = EXCLUDED.employee_number, department = EXCLUDED.department, designation = EXCLUDED.designation,
           employment_type = EXCLUDED.employment_type, manager_id = EXCLUDED.manager_id, joining_date = EXCLUDED.joining_date,
           status = EXCLUDED.status, can_create_company_meetings = EXCLUDED.can_create_company_meetings, updated_at = now()",
    )
    .bind(new_id())
    .bind(user.workspace_id)
    .bind(user_id)
    .bind(&employee_number)
    .bind(&department)
    .bind(&designation)
    .bind(&employment_type)
    .bind(manager_id)
    .bind(joining_date)
    .bind(&employment_status)
    .bind(can_create)
    .bind(user.id)
    .execute(&state.db)
    .await
    .map_err(|e| match ApiError::from(e) {
        ApiError::Conflict(_) => ApiError::Conflict("that employee number is already assigned to someone else".into()),
        other => other,
    })?;
    audit(&state, user.workspace_id, Some(user.id), "employee.updated", Some(user_id.to_string()), json!({"department": department})).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /hrm/status` — whether HRM import is configured, with an explanation for the UI.
pub async fn hrm_status(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    let enabled = crate::hrm::configured(&state.config);
    Ok(Json(json!({
        "enabled": enabled,
        "source": "TASKCRAFT_HRM_URL",
        "explanation": if enabled {
            "HRM import is connected. Imported employees become people in this workspace without duplicating existing e-mail addresses; new accounts get invitation links for the manual Gmail workflow."
        } else {
            "HRM import is disabled because TASKCRAFT_HRM_URL is not set. Configure an HRM connector endpoint on the server and restart the server to enable imports. You can still edit employee profiles manually."
        },
        "contract": {
            "format": "JSON array or {\"users\": [...]} / {\"employees\": [...]}",
            "fields": ["name", "email", "employeeNumber", "department", "designation", "employmentType", "managerEmail", "joiningDate", "status", "externalId"],
        },
    })))
}

fn normalize_import(
    record: &HrmEmployee,
) -> Result<(String, String, Option<String>, Option<String>, Option<String>, String, Option<String>, Option<chrono::NaiveDate>, String, Option<String>), String>
{
    let email = super::auth::validate_email(&record.email).map_err(|_| "invalid e-mail address".to_string())?;
    let mut name: String = record.name.trim().chars().take(100).collect();
    if name.is_empty() {
        name = email.split('@').next().unwrap_or("Employee").chars().take(100).collect();
    }
    let employee_number = record.employee_number.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(80).collect());
    let department = record.department.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(120).collect());
    let designation = record.designation.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(120).collect());
    let employment_type = match record.employment_type.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => "full_time".to_string(),
        Some(s) => match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "full_time" | "fulltime" | "permanent" => "full_time".into(),
            "part_time" | "parttime" => "part_time".into(),
            "contract" | "contractor" => "contract".into(),
            "intern" | "internship" => "intern".into(),
            other => return Err(format!("unknown employment type {other}")),
        },
    };
    let manager_email = record.manager_email.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
    let joining_date = match record.joining_date.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => Some(chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| "joiningDate must be YYYY-MM-DD".to_string())?),
    };
    let status = match record.status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => "active".to_string(),
        Some(s) => match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "active" => "active".into(),
            "on_leave" | "leave" => "on_leave".into(),
            "terminated" | "inactive" | "left" => "terminated".into(),
            other => return Err(format!("unknown employment status {other}")),
        },
    };
    let external_id = record.external_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(120).collect());
    Ok((name, email, employee_number, department, designation, employment_type, manager_email, joining_date, status, external_id))
}

/// `POST /hrm/import` — pulls employee records from the configured connector. Existing
/// people are matched by e-mail (never duplicated); new people get an invited account and a
/// manual invitation link. No e-mail is sent automatically.
pub async fn hrm_import(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    let connector = HttpHrmConnector::new(&state.config)
        .ok_or_else(|| ApiError::Unavailable("HRM import is not enabled: configure TASKCRAFT_HRM_URL on the server".into()))?;
    let records = connector.fetch(&state.http).await.map_err(ApiError::Unavailable)?;
    let mut errors: Vec<Value> = Vec::new();
    let mut skipped: usize = 0;
    let mut duplicates: usize = 0;
    let mut seen = HashSet::new();
    let mut clean = Vec::new();
    for (i, record) in records.iter().enumerate() {
        match normalize_import(record) {
            Ok(n) => {
                if !seen.insert(n.1.clone()) {
                    duplicates += 1;
                    continue;
                }
                clean.push(n);
            }
            Err(e) => {
                skipped += 1;
                errors.push(json!({"row": i + 1, "email": record.email, "error": e}));
            }
        }
    }
    let mut created: usize = 0;
    let mut updated: usize = 0;
    let mut created_ids: Vec<(Uuid, String, String, String)> = Vec::new();
    let mut tx = state.db.begin().await?;
    let mut user_by_email: HashMap<String, Uuid> = sqlx::query_as::<_, (Uuid, Option<String>)>(
        "SELECT id, email FROM users WHERE workspace_id = $1 AND email IS NOT NULL AND NOT (preferences ? 'removed')",
    )
    .bind(user.workspace_id)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .filter_map(|(id, email)| email.map(|e| (e.to_lowercase(), id)))
    .collect();
    for (name, email, _, _, _, _, _, _, _, _) in &clean {
        if let Some(id) = user_by_email.get(email).copied() {
            let _ = id;
            updated += 1;
            continue;
        }
        let id = new_id();
        sqlx::query("INSERT INTO users (id, workspace_id, email, name, role, status) VALUES ($1, $2, $3, $4, 'member', 'invited')")
            .bind(id)
            .bind(user.workspace_id)
            .bind(email)
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(|e| match ApiError::from(e) {
                ApiError::Conflict(_) => ApiError::Conflict("someone with this e-mail address already has an account".into()),
                other => other,
            })?;
        user_by_email.insert(email.clone(), id);
        created += 1;
        created_ids.push((id, name.clone(), email.clone(), "member".into()));
    }
    for (name, email, employee_number, department, designation, employment_type, manager_email, joining_date, status, external_id) in &clean {
        let Some(uid) = user_by_email.get(email).copied() else { continue };
        let manager_id = manager_email.as_ref().and_then(|m| user_by_email.get(m).copied()).filter(|m| *m != uid);
        let conflict: Option<Uuid> = sqlx::query_scalar(
            "SELECT user_id FROM employees WHERE workspace_id = $1 AND user_id <> $2
                AND ((employee_number IS NOT NULL AND lower(employee_number) = lower($3)) OR (hrm_external_id IS NOT NULL AND hrm_external_id = $4))
              LIMIT 1",
        )
        .bind(user.workspace_id)
        .bind(uid)
        .bind(employee_number)
        .bind(external_id)
        .fetch_optional(&mut *tx)
        .await?;
        if conflict.is_some() {
            errors.push(json!({"email": email, "name": name, "error": "employee number or HRM external id is already assigned to another person"}));
            continue;
        }
        sqlx::query(
            "INSERT INTO employees (id, workspace_id, user_id, employee_number, department, designation, employment_type, manager_id, joining_date, status, hrm_external_id, hrm_synced_at, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, now(), $12)
             ON CONFLICT (user_id) DO UPDATE SET
               employee_number = COALESCE(EXCLUDED.employee_number, employees.employee_number),
               department = COALESCE(EXCLUDED.department, employees.department),
               designation = COALESCE(EXCLUDED.designation, employees.designation),
               employment_type = EXCLUDED.employment_type,
               manager_id = COALESCE(EXCLUDED.manager_id, employees.manager_id),
               joining_date = COALESCE(EXCLUDED.joining_date, employees.joining_date),
               status = EXCLUDED.status,
               hrm_external_id = COALESCE(EXCLUDED.hrm_external_id, employees.hrm_external_id),
               hrm_synced_at = now(), updated_at = now()",
        )
        .bind(new_id())
        .bind(user.workspace_id)
        .bind(uid)
        .bind(employee_number)
        .bind(department)
        .bind(designation)
        .bind(employment_type)
        .bind(manager_id)
        .bind(joining_date)
        .bind(status)
        .bind(external_id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let mut invitations = Vec::new();
    for (id, name, email, role) in created_ids {
        let url = super::auth::user_link(&state, id, "invite").await?;
        let (subject, body) = super::email::invitation_content(&state, &user, &name, &email, &role, &url).await;
        invitations.push(json!({"id": id, "name": name, "email": email, "url": url, "invitation": {"to": email, "subject": subject, "body": body, "url": url, "role": role}}));
    }
    audit(
        &state,
        user.workspace_id,
        Some(user.id),
        "hrm.imported",
        None,
        json!({"created": created, "updated": updated, "skipped": skipped, "duplicates": duplicates}),
    )
    .await;
    Ok(Json(json!({
        "created": created, "updated": updated, "skipped": skipped, "duplicates": duplicates,
        "errors": errors, "invitations": invitations,
    })))
}
