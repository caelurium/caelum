use super::{OpenCodeError, OpenCodeProvider, OpenCodeServer};
use caelum_protocol::{VmChatGptLoginAttempt, VmChatGptLoginStatus, VmChatGptLoginTime};
use reqwest::Method;
use serde_json::{json, Value};
use std::path::Path;

const OPENAI: &str = "openai";
const HEADLESS_METHOD: &str = "chatgpt-headless";
const LOGIN_BASE: &str = "/api/integration/openai/connect/oauth";
const LOGIN_HOST: &str = "auth.openai.com";
const ATTEMPT_PREFIX: &str = "con_";
const ATTEMPT_RANDOM_LEN: usize = 26;

#[cfg(test)]
mod tests;

impl OpenCodeProvider {
    /// Start the ChatGPT device flow on the VM's own OpenCode service.
    pub(crate) fn start_chatgpt_login(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<VmChatGptLoginAttempt, OpenCodeError> {
        let project = self.project(project_path)?;
        let server = self.server(&project)?;
        start(&server, project.path())
    }

    /// Poll an existing device-flow attempt on the VM's own OpenCode service.
    pub(crate) fn poll_chatgpt_login(
        &self,
        project_path: impl AsRef<Path>,
        attempt_id: &str,
    ) -> Result<VmChatGptLoginStatus, OpenCodeError> {
        let project = self.project(project_path)?;
        let server = self.server(&project)?;
        poll(&server, project.path(), attempt_id)
    }
}

fn query(root: &Path) -> [(&'static str, String); 1] {
    [("location[directory]", root.to_string_lossy().into_owned())]
}

fn start(server: &OpenCodeServer, root: &Path) -> Result<VmChatGptLoginAttempt, OpenCodeError> {
    let query = query(root);
    let integrations = server.request_json(Method::GET, "/api/integration", &query, None)?;
    let openai = integrations
        .get("data")
        .and_then(Value::as_array)
        .and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry.get("id").and_then(Value::as_str) == Some(OPENAI))
        })
        .ok_or_else(|| {
            OpenCodeError::Protocol(
                "The VM OpenCode service does not expose OpenAI login. Refresh the checkout."
                    .into(),
            )
        })?;
    let headless = openai
        .get("methods")
        .and_then(Value::as_array)
        .is_some_and(|methods| {
            methods.iter().any(|method| {
                method.get("id").and_then(Value::as_str) == Some(HEADLESS_METHOD)
                    && method.get("type").and_then(Value::as_str) == Some("oauth")
            })
        });
    if !headless {
        return Err(OpenCodeError::Protocol(
            "The VM OpenCode service has no ChatGPT device login method. Refresh the checkout."
                .into(),
        ));
    }
    let response = server.request_json(
        Method::POST,
        LOGIN_BASE,
        &query,
        Some(json!({ "methodID": HEADLESS_METHOD })),
    )?;
    attempt(&response)
}

fn poll(
    server: &OpenCodeServer,
    root: &Path,
    attempt_id: &str,
) -> Result<VmChatGptLoginStatus, OpenCodeError> {
    if !valid_attempt_id(attempt_id) {
        return Err(OpenCodeError::Protocol(
            "The ChatGPT login attempt ID is invalid.".into(),
        ));
    }
    let path = format!("{LOGIN_BASE}/{attempt_id}");
    let response = server.request_json(Method::GET, &path, &query(root), None)?;
    status(&response)
}

fn attempt(response: &Value) -> Result<VmChatGptLoginAttempt, OpenCodeError> {
    let data = response.get("data").ok_or_else(invalid_attempt)?;
    let attempt_id = data
        .get("attemptID")
        .and_then(Value::as_str)
        .filter(|id| valid_attempt_id(id))
        .ok_or_else(invalid_attempt)?;
    let url = data
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(invalid_attempt)?;
    let url = login_url(url)?;
    let instructions = data
        .get("instructions")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(invalid_attempt)?;
    let mode = data
        .get("mode")
        .and_then(Value::as_str)
        .filter(|mode| matches!(*mode, "auto" | "code"))
        .ok_or_else(invalid_attempt)?;
    Ok(VmChatGptLoginAttempt {
        attempt_id: attempt_id.to_owned(),
        url,
        instructions: instructions.to_owned(),
        mode: mode.to_owned(),
        paste: data.get("paste").and_then(Value::as_bool) == Some(true),
        time: time(data).ok_or_else(invalid_attempt)?,
    })
}

fn status(response: &Value) -> Result<VmChatGptLoginStatus, OpenCodeError> {
    let data = response.get("data").ok_or_else(invalid_attempt)?;
    let time = time(data).ok_or_else(invalid_attempt)?;
    match data.get("status").and_then(Value::as_str) {
        Some("pending") => Ok(VmChatGptLoginStatus::Pending { time }),
        Some("complete") => Ok(VmChatGptLoginStatus::Complete { time }),
        Some("expired") => Ok(VmChatGptLoginStatus::Expired { time }),
        Some("failed") => {
            let message = data
                .get("message")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|message| !message.is_empty())
                .unwrap_or("ChatGPT login failed.");
            Ok(VmChatGptLoginStatus::Failed {
                message: message.chars().take(600).collect(),
                time,
            })
        }
        _ => Err(invalid_attempt()),
    }
}

fn time(data: &Value) -> Option<VmChatGptLoginTime> {
    let time = data.get("time")?;
    Some(VmChatGptLoginTime {
        created: millis(time.get("created"))?,
        expires: millis(time.get("expires"))?,
    })
}

fn millis(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0 && *value <= u64::MAX as f64)
            .map(|value| value as u64)
    })
}

fn login_url(value: &str) -> Result<String, OpenCodeError> {
    let url = reqwest::Url::parse(value).map_err(|_| unsafe_url())?;
    let safe = url.scheme() == "https"
        && url.host_str() == Some(LOGIN_HOST)
        && url.port().is_none_or(|port| port == 443)
        && url.username().is_empty()
        && url.password().is_none();
    if !safe {
        return Err(unsafe_url());
    }
    Ok(value.to_owned())
}

fn valid_attempt_id(value: &str) -> bool {
    value.strip_prefix(ATTEMPT_PREFIX).is_some_and(|rest| {
        rest.len() == ATTEMPT_RANDOM_LEN && rest.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

fn invalid_attempt() -> OpenCodeError {
    OpenCodeError::Protocol("The VM OpenCode service returned an invalid ChatGPT login.".into())
}

fn unsafe_url() -> OpenCodeError {
    OpenCodeError::Protocol("The VM OpenCode service returned an unsafe ChatGPT login URL.".into())
}
