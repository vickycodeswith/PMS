//! Optional HRM directory connector.
//!
//! PMS does not assume a specific HRM product or schema. Configure
//! `TASKCRAFT_HRM_URL` (and optionally `TASKCRAFT_HRM_TOKEN`) to point at a JSON endpoint that
//! returns either an array of employees or `{ "users": [...] }` / `{ "employees": [...] }`.
//! Each record has `name`, `email` and optional `employeeNumber`, `department`, `designation`,
//! `employmentType`, `managerEmail`, `joiningDate`, `status` and `externalId`.
//!
//! Substitute a different implementation of [`HrmConnector`] when an organisation needs a
//! product-specific adapter; the import route only depends on this trait.

use std::future::Future;
use std::pin::Pin;

use serde::Deserialize;

use crate::config::Config;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HrmEmployee {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default, alias = "employee_number", alias = "employeeId")]
    pub employee_number: Option<String>,
    #[serde(default)]
    pub department: Option<String>,
    #[serde(default)]
    pub designation: Option<String>,
    #[serde(default, alias = "employment_type")]
    pub employment_type: Option<String>,
    #[serde(default, alias = "manager_email")]
    pub manager_email: Option<String>,
    #[serde(default, alias = "joining_date")]
    pub joining_date: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, alias = "external_id", alias = "id")]
    pub external_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum HrmPayload {
    List(Vec<HrmEmployee>),
    Envelope {
        #[serde(default, alias = "employees")]
        users: Vec<HrmEmployee>,
    },
}

pub type HrmFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// A swappable source of employee records.
pub trait HrmConnector: Send + Sync {
    fn fetch<'a>(&'a self, client: &'a reqwest::Client) -> HrmFuture<'a, Vec<HrmEmployee>>;
}

/// Default connector: an HTTP JSON endpoint with an optional bearer token.
#[derive(Clone)]
pub struct HttpHrmConnector {
    url: String,
    token: Option<String>,
}

impl HttpHrmConnector {
    pub fn new(config: &Config) -> Option<Self> {
        let url = config.hrm_url.as_deref().map(str::trim).filter(|u| !u.is_empty())?.to_string();
        let token = config.hrm_token.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        Some(Self { url, token })
    }
}

impl HrmConnector for HttpHrmConnector {
    fn fetch<'a>(&'a self, client: &'a reqwest::Client) -> HrmFuture<'a, Vec<HrmEmployee>> {
        Box::pin(async move {
            let mut req = client.get(&self.url).header("accept", "application/json");
            if let Some(token) = &self.token {
                req = req.bearer_auth(token);
            }
            let res = req.send().await.map_err(|e| format!("could not reach the HRM endpoint: {e}"))?;
            let status = res.status();
            if !status.is_success() {
                return Err(format!("the HRM endpoint answered {}", status.as_u16()));
            }
            let bytes = res.bytes().await.map_err(|e| format!("could not read the HRM response: {e}"))?;
            if bytes.len() > 8 * 1024 * 1024 {
                return Err("the HRM response is too large".into());
            }
            let payload: HrmPayload = serde_json::from_slice(&bytes).map_err(|e| format!("the HRM response isn't valid employee JSON: {e}"))?;
            let list = match payload {
                HrmPayload::List(v) => v,
                HrmPayload::Envelope { users } => users,
            };
            if list.len() > 5000 {
                return Err("the HRM response has more than 5000 employees; import in smaller batches".into());
            }
            Ok(list)
        })
    }
}

/// Whether an HRM connector endpoint is configured.
pub fn configured(config: &Config) -> bool {
    config.hrm_url.as_deref().map(str::trim).is_some_and(|u| !u.is_empty())
}
