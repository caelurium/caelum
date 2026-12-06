use serde::{Deserialize, Serialize};

/// The only browser destination accepted from a remote sign-in response.
pub fn vm_chatgpt_device_url(value: &str) -> bool {
    matches!(
        value,
        "https://auth.openai.com/codex/device" | "https://auth.openai.com:443/codex/device"
    )
}

/// Clock values reported by the VM's OpenCode service, in Unix milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VmChatGptLoginTime {
    pub created: u64,
    pub expires: u64,
}

/// A device-code login started by the VM's own OpenCode service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VmChatGptLoginAttempt {
    #[serde(rename = "attemptID")]
    pub attempt_id: String,
    /// Validated before it reaches the desktop: HTTPS on the ChatGPT authorization host.
    pub url: String,
    /// Contains the one-time device code and is shown only in the login surface.
    pub instructions: String,
    pub mode: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub paste: bool,
    pub time: VmChatGptLoginTime,
}

/// Poll result for a VM-owned ChatGPT device login.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum VmChatGptLoginStatus {
    Pending {
        time: VmChatGptLoginTime,
    },
    Complete {
        time: VmChatGptLoginTime,
    },
    Failed {
        message: String,
        time: VmChatGptLoginTime,
    },
    Expired {
        time: VmChatGptLoginTime,
    },
}

fn is_false(value: &bool) -> bool {
    !value
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn attempt_keeps_the_pinned_service_shape() {
        let attempt: VmChatGptLoginAttempt = serde_json::from_value(json!({
            "attemptID": "con_0123456789ABCDEFGHIJKLMNOP",
            "url": "https://auth.openai.com/codex/device",
            "instructions": "Enter code: ABCD-EFGH",
            "mode": "auto",
            "time": { "created": 1000, "expires": 2000 }
        }))
        .unwrap();
        assert_eq!(attempt.attempt_id, "con_0123456789ABCDEFGHIJKLMNOP");
        assert!(!attempt.paste);
        assert_eq!(attempt.time.expires, 2000);
        assert_eq!(
            serde_json::to_value(&attempt).unwrap()["attemptID"],
            attempt.attempt_id
        );
    }

    #[test]
    fn statuses_are_tagged_and_keep_failure_messages() {
        let pending: VmChatGptLoginStatus = serde_json::from_value(json!({
            "status": "pending",
            "time": { "created": 1, "expires": 2 }
        }))
        .unwrap();
        assert_eq!(
            pending,
            VmChatGptLoginStatus::Pending {
                time: VmChatGptLoginTime {
                    created: 1,
                    expires: 2
                }
            }
        );
        let failed: VmChatGptLoginStatus = serde_json::from_value(json!({
            "status": "failed",
            "message": "denied",
            "time": { "created": 1, "expires": 2 }
        }))
        .unwrap();
        assert!(matches!(
            failed,
            VmChatGptLoginStatus::Failed { ref message, .. } if message == "denied"
        ));
    }
}
