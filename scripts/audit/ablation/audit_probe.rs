use super::*;

fn orchestrator_rule<'a>(parsed: &'a Value, action: &str, effect: &str) -> Option<&'a Value> {
    parsed["agents"][ORCHESTRATOR_AGENT_ID]["permissions"]
        .as_array()?
        .iter()
        .find(|rule| rule["action"] == action && rule["effect"] == effect)
}

#[test]
fn audit_new_preset_denies_execute_and_keeps_delegate_rules() {
    let enabled = patch_orchestrator_preset(None, true).unwrap();
    let parsed: Value = serde_json::from_str(&enabled).unwrap();
    assert!(orchestrator_rule(&parsed, "execute", "deny").is_some());
    assert!(orchestrator_rule(&parsed, "edit", "deny").is_some());
    assert!(orchestrator_rule(&parsed, "shell", "deny").is_some());
    assert!(orchestrator_rule(&parsed, "question", "allow").is_some());
    assert!(parsed["agents"][ORCHESTRATOR_AGENT_ID]["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|rule| rule["action"] == "subagent"
            && rule["effect"] == "allow"
            && rule["resource"] == "*"));
    assert!(parsed["agents"][ORCHESTRATOR_AGENT_ID]["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|rule| rule["action"] == "subagent"
            && rule["effect"] == "deny"
            && rule["resource"] == ORCHESTRATOR_AGENT_ID));
    assert!(orchestrator_already_configured(Some(&enabled)));
}

#[test]
fn audit_legacy_preset_without_execute_is_not_configured() {
    let legacy = json!({
        "agents": {
            "orchestrator": {
                "mode": "all",
                "permissions": [
                    { "action": "edit", "resource": "*", "effect": "deny" },
                    { "action": "shell", "resource": "*", "effect": "deny" },
                    { "action": "subagent", "resource": "*", "effect": "allow" },
                    { "action": "subagent", "resource": "orchestrator", "effect": "deny" },
                    { "action": "question", "resource": "*", "effect": "allow" }
                ]
            }
        }
    })
    .to_string();
    assert!(!orchestrator_already_configured(Some(&legacy)));
}

#[test]
fn audit_upgrade_rewrites_legacy_preset_and_preserves_overrides() {
    let legacy = json!({
        "agents": {
            "orchestrator": {
                "mode": "all",
                "model": "openai/gpt-5.2#high",
                "permissions": [
                    { "action": "edit", "resource": "*", "effect": "deny" },
                    { "action": "shell", "resource": "*", "effect": "deny" },
                    { "action": "subagent", "resource": "*", "effect": "allow" },
                    { "action": "subagent", "resource": "orchestrator", "effect": "deny" },
                    { "action": "question", "resource": "*", "effect": "allow" }
                ]
            },
            "general": { "model": "opencode-go/deepseek-v4.1-flash#max" }
        }
    })
    .to_string();
    let upgraded = patch_orchestrator_preset(Some(&legacy), true).unwrap();
    let parsed: Value = serde_json::from_str(&upgraded).unwrap();
    assert!(orchestrator_rule(&parsed, "execute", "deny").is_some());
    assert_eq!(
        parsed["agents"][ORCHESTRATOR_AGENT_ID]["model"],
        "openai/gpt-5.2#high"
    );
    assert_eq!(
        parsed["agents"]["general"]["model"],
        "opencode-go/deepseek-v4.1-flash#max"
    );
    assert!(orchestrator_already_configured(Some(&upgraded)));
}

#[test]
fn audit_disable_still_removes_only_the_orchestrator() {
    let enabled = patch_orchestrator_preset(None, true).unwrap();
    let with_sibling = patch_subagent_model(
        Some(&enabled),
        "general",
        Some("opencode-go/deepseek-v4.1-flash"),
        Some("max"),
    )
    .unwrap();
    let disabled = patch_orchestrator_preset(Some(&with_sibling), false).unwrap();
    let parsed: Value = serde_json::from_str(&disabled).unwrap();
    assert!(parsed["agents"].get(ORCHESTRATOR_AGENT_ID).is_none());
    assert_eq!(
        parsed["agents"]["general"]["model"],
        "opencode-go/deepseek-v4.1-flash#max"
    );
}
