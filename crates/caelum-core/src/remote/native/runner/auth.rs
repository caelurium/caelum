use super::Access;
use crate::remote::checkout::valid_root;
use russh_sftp::client::SftpSession;
use serde_json::{Map, Value};
use std::{env, fs, path::PathBuf};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SyncOutcome {
    pub has_openai_oauth: bool,
    pub updated: bool,
}

/// Sync the local OpenAI OAuth credential (ChatGPT/Codex subscription) to a VM's
/// OpenCode `auth.json` when the VM does not already have one.
pub(super) async fn sync_openai_oauth(
    access: &Access,
    files: &SftpSession,
    data_home: &str,
) -> SyncOutcome {
    let auth_dir = format!("{data_home}/opencode");
    let auth_path = format!("{auth_dir}/auth.json");
    if !valid_root(&auth_path) {
        return SyncOutcome::default();
    }

    let remote_raw = match files.read(&auth_path).await {
        Ok(bytes) => String::from_utf8(bytes).ok(),
        Err(_) => None,
    };
    let remote_has_oauth = has_openai_oauth(remote_raw.as_deref());
    if remote_has_oauth {
        return SyncOutcome {
            has_openai_oauth: true,
            updated: false,
        };
    }

    let Some(local_raw) = read_local_auth() else {
        return SyncOutcome::default();
    };
    let Ok(Some(merged)) = merge_openai_oauth(remote_raw.as_deref(), &local_raw) else {
        return SyncOutcome::default();
    };

    if !access
        .exec("mkdir", &["-p", "-m", "700", "--", &auth_dir])
        .await
        .is_ok_and(|reply| reply.code == 0)
    {
        return SyncOutcome::default();
    }
    if files.write(&auth_path, merged.as_bytes()).await.is_err() {
        return SyncOutcome::default();
    }
    let _ = access.exec("chmod", &["600", "--", &auth_path]).await;

    SyncOutcome {
        has_openai_oauth: true,
        updated: true,
    }
}

fn read_local_auth() -> Option<String> {
    let path = local_auth_path()?;
    fs::read_to_string(path).ok()
}

fn local_auth_path() -> Option<PathBuf> {
    if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("opencode").join("auth.json"));
    }
    env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("opencode")
            .join("auth.json")
    })
}

fn has_openai_oauth(raw: Option<&str>) -> bool {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    doc.get("openai")
        .and_then(|entry| entry.get("type"))
        .and_then(Value::as_str)
        == Some("oauth")
}

fn merge_openai_oauth(remote_raw: Option<&str>, local_raw: &str) -> Result<Option<String>, String> {
    let local: Value =
        serde_json::from_str(local_raw).map_err(|e| format!("invalid local auth.json: {e}"))?;
    let Some(oauth) = local
        .get("openai")
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("oauth"))
    else {
        return Ok(None);
    };

    let mut remote = match remote_raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => {
            serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::Object(Map::new()))
        }
        None => Value::Object(Map::new()),
    };
    let Some(map) = remote.as_object_mut() else {
        return Ok(None);
    };
    if map
        .get("openai")
        .and_then(|entry| entry.get("type"))
        .and_then(Value::as_str)
        == Some("oauth")
    {
        return Ok(None);
    }

    map.insert("openai".into(), oauth.clone());
    let mut out =
        serde_json::to_string_pretty(&remote).map_err(|e| format!("serialize auth.json: {e}"))?;
    out.push('\n');
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_only_openai_oauth_and_preserves_existing_vm_credentials() {
        let local = json!({
            "openai": {
                "type": "oauth",
                "access": "tok_access",
                "refresh": "tok_refresh",
                "expires": 9999999,
                "accountId": "acct_1"
            },
            "opencode-go": {
                "type": "api",
                "key": "local_only_key"
            }
        })
        .to_string();

        let merged = merge_openai_oauth(None, &local).unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(parsed["openai"]["type"], "oauth");
        assert_eq!(parsed["openai"]["accountId"], "acct_1");
        assert!(parsed.get("opencode-go").is_none());

        let remote_existing = json!({
            "anthropic": { "type": "api", "key": "vm_key" }
        })
        .to_string();
        let merged = merge_openai_oauth(Some(&remote_existing), &local)
            .unwrap()
            .unwrap();
        let parsed: Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(parsed["anthropic"]["key"], "vm_key");
        assert_eq!(parsed["openai"]["type"], "oauth");
    }

    #[test]
    fn skips_when_vm_already_has_openai_oauth_or_local_is_not_oauth() {
        let local_oauth = json!({
            "openai": { "type": "oauth", "access": "local_tok" }
        })
        .to_string();
        let remote_oauth = json!({
            "openai": { "type": "oauth", "access": "vm_fresher_tok" }
        })
        .to_string();
        assert!(merge_openai_oauth(Some(&remote_oauth), &local_oauth)
            .unwrap()
            .is_none());

        let local_api = json!({
            "openai": { "type": "api", "key": "sk-test" }
        })
        .to_string();
        assert!(merge_openai_oauth(None, &local_api).unwrap().is_none());
    }
}
