use super::*;
use serde_json::json;
use std::path::Path;
use wiremock::{
    matchers::{basic_auth, body_json, method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const ROOT: &str = "/workspace";
const ATTEMPT: &str = "con_0123456789ABCDEFGHIJKLMNOP";

fn login(uri: String) -> OpenCodeServer {
    OpenCodeServer::new(None, uri, Some("fixture".into())).unwrap()
}

fn integration(methods: Value) -> Value {
    json!({
        "location": { "directory": ROOT },
        "data": [{
            "id": "openai",
            "name": "OpenAI",
            "methods": methods,
            "connections": []
        }]
    })
}

fn attempt(url: &str) -> Value {
    json!({
        "location": { "directory": ROOT },
        "data": {
            "attemptID": ATTEMPT,
            "url": url,
            "instructions": "Enter code: ABCD-EFGH",
            "mode": "auto",
            "time": { "created": 1000, "expires": 2000 }
        }
    })
}

async fn start(uri: String) -> Result<VmChatGptLoginAttempt, String> {
    tokio::task::spawn_blocking(move || {
        let server = login(uri);
        super::start(&server, Path::new(ROOT)).map_err(|error| error.to_string())
    })
    .await
    .unwrap()
}

async fn poll(uri: String, attempt_id: &'static str) -> Result<VmChatGptLoginStatus, String> {
    tokio::task::spawn_blocking(move || {
        let server = login(uri);
        super::poll(&server, Path::new(ROOT), attempt_id).map_err(|error| error.to_string())
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn starts_the_scoped_headless_device_flow() {
    let mock = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/integration"))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(integration(json!([{
                "id": "chatgpt-headless",
                "type": "oauth",
                "label": "Codex device code (legacy)"
            }]))),
        )
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/integration/openai/connect/oauth"))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .and(body_json(json!({ "methodID": "chatgpt-headless" })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(attempt("https://auth.openai.com/codex/device")),
        )
        .expect(1)
        .mount(&mock)
        .await;

    let login = start(mock.uri()).await.unwrap();
    assert_eq!(login.attempt_id, ATTEMPT);
    assert_eq!(login.url, "https://auth.openai.com/codex/device");
    assert_eq!(login.instructions, "Enter code: ABCD-EFGH");
    assert_eq!(login.mode, "auto");
    assert!(!login.paste);
    assert_eq!(login.time.created, 1000);
    assert_eq!(login.time.expires, 2000);

    // The login only talks to the integration routes on this one service; it never
    // reads or writes the credential store directly.
    let requests = mock.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests
        .iter()
        .all(|request| request.url.path().starts_with("/api/integration")));
}

#[tokio::test]
async fn polls_pending_complete_failed_and_expired_states() {
    let mock = MockServer::start().await;
    let status = |state: Value| {
        ResponseTemplate::new(200).set_body_json(json!({
            "location": { "directory": ROOT },
            "data": state
        }))
    };
    let route = format!("/api/integration/openai/connect/oauth/{ATTEMPT}");

    let pending = Mock::given(method("GET"))
        .and(path(route.clone()))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(status(json!({
            "status": "pending",
            "time": { "created": 1000, "expires": 2000 }
        })))
        .mount_as_scoped(&mock)
        .await;
    assert!(matches!(
        poll(mock.uri(), ATTEMPT).await.unwrap(),
        VmChatGptLoginStatus::Pending { time } if time.expires == 2000
    ));
    drop(pending);

    let complete = Mock::given(method("GET"))
        .and(path(route.clone()))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(status(json!({
            "status": "complete",
            "time": { "created": 1000, "expires": 2000 }
        })))
        .mount_as_scoped(&mock)
        .await;
    assert!(matches!(
        poll(mock.uri(), ATTEMPT).await.unwrap(),
        VmChatGptLoginStatus::Complete { .. }
    ));
    drop(complete);

    let failed = Mock::given(method("GET"))
        .and(path(route.clone()))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(status(json!({
            "status": "failed",
            "message": "authorization was denied",
            "time": { "created": 1000, "expires": 2000 }
        })))
        .mount_as_scoped(&mock)
        .await;
    assert!(matches!(
        poll(mock.uri(), ATTEMPT).await.unwrap(),
        VmChatGptLoginStatus::Failed { ref message, .. } if message == "authorization was denied"
    ));
    drop(failed);

    let expired = Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(status(json!({
            "status": "expired",
            "time": { "created": 1000, "expires": 2000 }
        })))
        .mount_as_scoped(&mock)
        .await;
    assert!(matches!(
        poll(mock.uri(), ATTEMPT).await.unwrap(),
        VmChatGptLoginStatus::Expired { .. }
    ));
    drop(expired);
}

#[tokio::test]
async fn rejects_missing_device_method_before_starting_an_attempt() {
    let mock = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/integration"))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(integration(json!([{
                "type": "key",
                "label": "API key"
            }]))),
        )
        .mount(&mock)
        .await;

    let error = start(mock.uri()).await.unwrap_err();
    assert!(error.contains("no ChatGPT device login method"));
    assert_eq!(mock.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn rejects_an_untrusted_login_url_from_the_service() {
    let mock = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/integration"))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(integration(json!([{
                "id": "chatgpt-headless",
                "type": "oauth",
                "label": "Codex device code (legacy)"
            }]))),
        )
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/integration/openai/connect/oauth"))
        .and(query_param("location[directory]", ROOT))
        .and(basic_auth("opencode", "fixture"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(attempt("https://auth.openai.com.evil.example/codex/device")),
        )
        .mount(&mock)
        .await;

    let error = start(mock.uri()).await.unwrap_err();
    assert!(error.contains("unsafe ChatGPT login URL"));
}

#[tokio::test]
async fn invalid_attempt_ids_never_reach_the_service() {
    let mock = MockServer::start().await;
    let error = poll(mock.uri(), "con_../../api/session").await.unwrap_err();
    assert!(error.contains("attempt ID is invalid"));
    assert!(mock.received_requests().await.unwrap().is_empty());
}

#[test]
fn login_urls_are_limited_to_the_chatgpt_authorization_host() {
    assert_eq!(
        login_url("https://auth.openai.com/codex/device").unwrap(),
        "https://auth.openai.com/codex/device"
    );
    for bad in [
        "http://auth.openai.com/codex/device",
        "https://auth.openai.com.evil.example/codex/device",
        "https://auth.openai.com:8443/codex/device",
        "https://user@auth.openai.com/codex/device",
        "https://evil.example/codex/device",
        "https://auth.openai.com/redirect",
        "https://auth.openai.com/codex/device?next=elsewhere",
    ] {
        assert!(login_url(bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn attempt_ids_are_bounded_con_identifiers() {
    assert!(valid_attempt_id(ATTEMPT));
    assert!(!valid_attempt_id("con_short"));
    assert!(!valid_attempt_id("ses_0123456789ABCDEFGHIJKLMNOPQR"));
    assert!(!valid_attempt_id("con_0123456789ABCDEFGHIJKLMNOP/"));
    assert!(!valid_attempt_id("con_0123456789ABCDEFGHIJKLMNOP-"));
}
