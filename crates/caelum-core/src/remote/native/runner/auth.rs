use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{env, fs, path::PathBuf, time::Duration};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CredentialPayload {
    pub label: String,
    pub value: Value,
}

#[derive(Deserialize)]
struct LocalRegistration {
    url: String,
    password: String,
}

/// Read the active OpenAI OAuth credential from the local OpenCode v2 service.
pub(super) async fn local_openai_oauth() -> Option<CredentialPayload> {
    let reg = read_local_registration()?;
    let client = http_client()?;
    let base = reg.url.trim_end_matches('/');
    let response = client
        .get(format!("{base}/api/credential"))
        .basic_auth("opencode", Some(&reg.password))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body: Value = response.json().await.ok()?;
    extract_openai_oauth(&body)
}

/// Install the local OpenAI OAuth credential into a VM's OpenCode v2 service via
/// `/api/credential` when the VM does not already have an active one.
pub(super) async fn sync_openai_oauth(
    port: u16,
    password: &str,
    payload: &CredentialPayload,
) -> bool {
    let Some(client) = http_client() else {
        return false;
    };
    let url = format!("http://127.0.0.1:{port}/api/credential");
    let existing = match client
        .get(&url)
        .basic_auth("opencode", Some(password))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => resp.json::<Value>().await.ok(),
        _ => None,
    };
    if existing.as_ref().is_some_and(has_active_openai_oauth) {
        return false;
    }
    let body = build_create_body(payload);
    client
        .post(&url)
        .basic_auth("opencode", Some(password))
        .json(&body)
        .send()
        .await
        .is_ok_and(|resp| resp.status().is_success())
}

fn http_client() -> Option<Client> {
    Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
}

fn read_local_registration() -> Option<LocalRegistration> {
    let path = local_service_path()?;
    let raw = fs::read_to_string(path).ok()?;
    let reg: LocalRegistration = serde_json::from_str(&raw).ok()?;
    let url = reqwest::Url::parse(&reg.url).ok()?;
    let host = url.host_str()?;
    matches!(host, "127.0.0.1" | "localhost" | "::1").then_some(reg)
}

fn local_service_path() -> Option<PathBuf> {
    if let Some(xdg) = env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("opencode").join("service.json"));
    }
    env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
        PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("opencode")
            .join("service.json")
    })
}

fn is_openai_oauth(entry: &Value) -> bool {
    entry.get("integrationID").and_then(Value::as_str) == Some("openai")
        && entry
            .get("value")
            .and_then(|v| v.get("type"))
            .and_then(Value::as_str)
            == Some("oauth")
}

fn has_active_openai_oauth(response: &Value) -> bool {
    response
        .get("data")
        .and_then(Value::as_array)
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry.get("active").and_then(Value::as_bool) == Some(true) && is_openai_oauth(entry)
            })
        })
}

fn extract_openai_oauth(response: &Value) -> Option<CredentialPayload> {
    let entries = response.get("data")?.as_array()?;
    let entry = entries
        .iter()
        .find(|e| e.get("active").and_then(Value::as_bool) == Some(true) && is_openai_oauth(e))
        .or_else(|| entries.iter().find(|e| is_openai_oauth(e)))?;
    Some(CredentialPayload {
        label: entry
            .get("label")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("OpenAI")
            .to_owned(),
        value: entry.get("value")?.clone(),
    })
}

fn build_create_body(payload: &CredentialPayload) -> Value {
    json!({
        "integrationID": "openai",
        "label": payload.label,
        "value": payload.value,
        "activate": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_active_openai_oauth_and_ignores_non_oauth_entries() {
        let response = json!({
            "data": [
                {
                    "id": "cred_1",
                    "integrationID": "opencode",
                    "label": "Default",
                    "active": true,
                    "value": { "type": "oauth", "access": "oc_tok" }
                },
                {
                    "id": "cred_2",
                    "integrationID": "openai",
                    "label": "API Key",
                    "active": false,
                    "value": { "type": "key", "key": "sk-test" }
                },
                {
                    "id": "cred_3",
                    "integrationID": "openai",
                    "label": "OpenAI",
                    "active": true,
                    "value": {
                        "type": "oauth",
                        "methodID": "chatgpt-token-sharing",
                        "access": "oa_access",
                        "refresh": "oa_refresh",
                        "expires": 9999999
                    }
                }
            ]
        });

        assert!(has_active_openai_oauth(&response));
        let payload = extract_openai_oauth(&response).unwrap();
        assert_eq!(payload.label, "OpenAI");
        assert_eq!(payload.value["methodID"], "chatgpt-token-sharing");

        let body = build_create_body(&payload);
        assert_eq!(body["integrationID"], "openai");
        assert_eq!(body["activate"], true);
        assert_eq!(body["value"]["access"], "oa_access");
    }

    #[test]
    fn ignores_api_key_only_openai_credentials() {
        let response = json!({
            "data": [
                {
                    "id": "cred_key",
                    "integrationID": "openai",
                    "label": "OpenAI",
                    "active": true,
                    "value": { "type": "key", "key": "sk-test" }
                }
            ]
        });

        assert!(!has_active_openai_oauth(&response));
        assert!(extract_openai_oauth(&response).is_none());
    }
}
