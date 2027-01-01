use super::*;
use crate::approvals::{ApprovalBroker, ApprovalError};
use caelum_protocol::ApprovalDecision;
use serde_json::json;
use std::time::Duration;

fn request(provider: &str, details: Value) -> PermissionRequest {
    PermissionRequest {
        provider: provider.into(),
        project_path: "/checkout".into(),
        session_id: Some("session".into()),
        request_id: "request".into(),
        summary: "Read README.md".into(),
        description: "git status".into(),
        provider_details: details,
    }
}

#[test]
fn exact_codex_commands_require_the_session_root_and_one_shot_authority() {
    let valid = request(
        "codex",
        json!({
            "method":"item/commandExecution/requestApproval",
            "params":{"command":["git","status"],"threadId":"session","cwd":"/checkout","availableDecisions":["acceptForSession","accept"]}
        }),
    );
    assert_eq!(
        classify(&valid),
        Some(ApprovalRule::ExactCommand("git status".into()))
    );
    for (key, value) in [
        ("cwd", json!("/different")),
        ("threadId", json!("other")),
        ("command", json!("git reset --hard")),
        ("command", json!("git status; ls")),
        ("command", json!(["git", "status", "--", "a"])),
        ("command", json!(["sh", "-c", "git status"])),
        ("availableDecisions", json!(["acceptForSession"])),
        ("networkApprovalContext", json!({"host":"example.com"})),
        ("additionalPermissions", json!({"network":true})),
        ("grantRoot", json!("/checkout")),
        ("unrecognisedPrivilege", json!(true)),
    ] {
        let mut req = valid.clone();
        req.provider_details["params"][key] = value;
        assert!(classify(&req).is_none(), "{key}");
    }
    let mut edit = valid;
    edit.provider_details["method"] = "item/fileChange/requestApproval".into();
    assert!(classify(&edit).is_none());
}

#[test]
fn reads_require_one_literal_resource_and_an_identified_session() {
    let read = |p: &str| {
        request(
            "opencode",
            json!({"request":{"action":"read","sessionID":"session","resources":[p]}}),
        )
    };
    let rule = ApprovalRule::ReadFile("src/lib.rs".into());
    assert_eq!(classify(&read("/checkout/src/lib.rs")), Some(rule.clone()));
    for path in [
        "",
        ".",
        "..",
        "/checkout",
        "/checkout-other/src/lib.rs",
        "src/*",
        "src/../other",
        "src/",
    ] {
        assert!(classify(&read(path)).is_none(), "{path}");
    }
    for (key, value) in [
        ("action", json!("edit")),
        ("resources", json!(["a", "b"])),
        ("sessionID", json!("other")),
    ] {
        let mut req = read("src/lib.rs");
        req.provider_details["request"][key] = value;
        assert!(classify(&req).is_none());
    }
    let mut acp = request(
        "antigravity",
        json!({
            "sessionId":"session","toolCall":{"kind":"read","rawInput":{"path":"src/lib.rs"}},
            "options":[{"kind":"allow_always","optionId":"forever"},{"kind":"allow_once","optionId":"once"}]
        }),
    );
    assert_eq!(classify(&acp), Some(rule));
    acp.provider_details["toolCall"]["locations"] = json!([{"path":"other.txt"}]);
    assert!(classify(&acp).is_none());
    acp.provider_details["toolCall"]["locations"] = json!([]);
    acp.provider_details["options"] = json!([{"kind":"allow_always","optionId":"forever"}]);
    assert!(classify(&acp).is_none());
    acp.provider_details["options"] =
        json!([{"kind":"allow_always","optionId":"same"},{"kind":"allow_once","optionId":"same"}]);
    assert!(classify(&acp).is_none());
}

#[test]
fn only_the_actual_acp_offer_can_authorize_an_always_decision() {
    let broker = ApprovalBroker::default();
    for (provider, kind, supported) in [
        ("antigravity", "allow_always", true),
        ("antigravity", "allow_once", false),
        ("opencode", "allow_always", false),
        ("codex", "allow_always", false),
    ] {
        let req = request(
            provider,
            json!({
                "sessionId":"session", "options":[{"kind":kind,"optionId":"remember"}]
            }),
        );
        let waiter = broker.request(req).unwrap();
        let prompt = broker.pending().pop().unwrap();
        assert_eq!(prompt.supports_allow_always, supported);
        let wire = serde_json::to_value(&prompt).unwrap();
        assert_eq!(wire.get("supportsAllowAlways").is_some(), supported);
        assert_eq!(
            serde_json::from_value::<caelum_protocol::ApprovalPrompt>(wire).unwrap(),
            prompt
        );
        let mut forged = prompt.clone();
        forged.supports_allow_always = !supported;
        assert_eq!(
            broker.resolve_prompt(&forged, ApprovalDecision::AllowAlways),
            Err(ApprovalError::UnknownRequest)
        );
        let decision = if supported {
            ApprovalDecision::AllowAlways
        } else {
            assert_eq!(
                broker.resolve_prompt(&prompt, ApprovalDecision::AllowAlways),
                Err(ApprovalError::UnsupportedDecision)
            );
            ApprovalDecision::Deny
        };
        broker.resolve_prompt(&prompt, decision).unwrap();
        assert_eq!(waiter.decision(Duration::ZERO), Some(decision));
    }
}

#[test]
fn a_stale_or_modified_offer_cannot_settle_a_reused_request() {
    let broker = ApprovalBroker::default();
    for action in ["read", "edit"] {
        let req = request(
            "opencode",
            json!({"request":{"action":action,"sessionID":"session","resources":["README.md"]}}),
        );
        let old = broker.request(req.clone()).unwrap();
        let old_prompt = broker.pending().pop().unwrap();
        drop(old);
        let current = broker.request(req).unwrap();
        let prompt = broker.pending().pop().unwrap();
        let mut forged = prompt.clone();
        forged.repeatable = Some(ApprovalRule::ReadFile("elsewhere".into()));
        for stale in [old_prompt, forged] {
            assert_eq!(
                broker.resolve_prompt(&stale, ApprovalDecision::AllowOnce),
                Err(ApprovalError::UnknownRequest)
            );
        }
        assert_eq!(broker.pending(), std::slice::from_ref(&prompt));
        broker
            .resolve_prompt(&prompt, ApprovalDecision::Deny)
            .unwrap();
        assert_eq!(current.wait(Duration::ZERO), ApprovalDecision::Deny);
    }
}
