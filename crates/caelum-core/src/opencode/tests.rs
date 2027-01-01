mod loading;
mod managed;
mod reads;
mod registered;
mod smoke;
mod startup;
mod titles;

use super::*;
use super::{
    permissions::permission_reply,
    server::discover_service,
    transport::{decode_json_response, parse_event, read_sse_frames},
};
use caelum_protocol::{ApprovalDecision, LineChanges, PermissionRequest};
use reqwest::StatusCode;
use std::{
    fs,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::atomic::Ordering,
    thread,
    time::Instant,
};

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap().keep())
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Outlives any number of providers. Only the test that spawned a service
/// can stop it, using the actual child handle rather than a PID from disk.
pub(crate) struct ServiceHome {
    root: tempfile::TempDir,
    executable: PathBuf,
    children: Mutex<Vec<Child>>,
}

impl ServiceHome {
    fn new(executable: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            root: tempfile::tempdir().unwrap(),
            executable,
            children: Mutex::default(),
        })
    }

    fn mock(directory: &Path, handler: &str) -> Arc<Self> {
        let executable = directory.join("fake-opencode");
        fs::write(directory.join("handler.py"), handler).unwrap();
        crate::test_support::write_executable(
            &executable,
            include_str!("tests/fixtures/service.py"),
        );
        Self::new(executable)
    }

    pub(crate) fn managed(directory: &Path) -> Arc<Self> {
        Self::mock(directory, include_str!("tests/fixtures/managed_server.py"))
    }

    fn registration(&self) -> PathBuf {
        self.root.path().join("state/opencode/service.json")
    }

    fn provider(self: &Arc<Self>) -> OpenCodeProvider {
        self.with_brokers(ApprovalBroker::default(), QuestionBroker::default())
    }

    pub(crate) fn with_brokers(
        self: &Arc<Self>,
        approvals: ApprovalBroker,
        questions: QuestionBroker,
    ) -> OpenCodeProvider {
        let mut provider =
            OpenCodeProvider::with_executable(approvals, questions, &self.executable);
        let inner = Arc::get_mut(&mut provider.inner).unwrap();
        inner.test_home = Some(self.clone());
        inner.service_file = Some(self.registration());
        provider
    }

    pub(super) fn configure(&self, command: &mut Command) {
        command
            .env_clear()
            .env("HOME", self.root.path())
            .env("TMPDIR", self.root.path())
            .env("XDG_STATE_HOME", self.root.path().join("state"));
    }

    pub(super) fn track(&self, child: Child) {
        self.children.lock().unwrap().push(child);
    }

    fn stop(&self) {
        for mut child in self
            .children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ServiceHome {
    fn drop(&mut self) {
        self.stop();
    }
}

#[test]
fn sse_reader_handles_comments_multiline_data_and_final_unterminated_frame() {
    let input = b": keepalive\nevent: ignored\ndata: {\ndata: \"type\":\"session.text.delta\"}\n\ndata\r\n\r\ndata:\ndata:  spaced\ndata:\n\ndata: final";
    let mut reader = BufReader::new(&input[..]);
    let mut frames = Vec::new();

    read_sse_frames(&mut reader, || true, |frame| frames.push(frame.to_owned())).unwrap();

    assert_eq!(
        frames,
        [
            "{\n\"type\":\"session.text.delta\"}",
            "",
            "\n spaced\n",
            "final"
        ]
    );
}

#[test]
fn session_ids_cannot_escape_the_session_route() {
    assert!(valid_session_id("ses_e7b5213dbffeaVPrGggxUYkwrK"));
    assert!(!valid_session_id("ses/other"));
    assert!(!valid_session_id("ses"));
}

#[test]
fn event_parser_maps_open_code_sse_payload_to_the_desktop_contract() {
    let event = parse_event(
        r#"{"id":"evt_1","created":123,"type":"session.text.delta","location":{"directory":"/workspace"},"data":{"sessionID":"ses_1","delta":"hi"}}"#,
        Path::new("/workspace"),
    )
    .unwrap();

    assert_eq!(event.event_type, "session.text.delta");
    assert_eq!(event.id.as_deref(), Some("evt_1"));
    assert_eq!(event.created, Some(123));
    assert_eq!(event.project_path, "/workspace");
    assert_eq!(event.data["sessionID"], "ses_1");
    assert_eq!(event.location.as_ref().unwrap()["directory"], "/workspace");
}

#[test]
fn unauthorized_responses_have_actionable_setup_guidance() {
    let error = decode_json_response(StatusCode::UNAUTHORIZED, b"{}")
        .unwrap_err()
        .to_string();
    assert!(error.contains("opencode service status"));
}

#[test]
fn permission_replies_never_grant_persistent_access() {
    assert_eq!(permission_reply(ApprovalDecision::AllowOnce), "once");
    assert_eq!(permission_reply(ApprovalDecision::AllowAlways), "reject");
    assert_eq!(permission_reply(ApprovalDecision::Deny), "reject");
}

#[test]
fn server_disconnect_denies_only_its_opencode_approval_requests() {
    let approvals = ApprovalBroker::default();
    let disconnected_waiter = approvals
        .request(PermissionRequest {
            provider: PROVIDER_NAME.to_owned(),
            project_path: "/workspace/one".to_owned(),
            session_id: Some("ses_1".to_owned()),
            request_id: "ses_1:per_1".to_owned(),
            summary: "Run a tool".to_owned(),
            description: "OpenCode requested permission.".to_owned(),
            provider_details: json!({ "projectPath": "/workspace/one" }),
        })
        .unwrap();
    let other_project_waiter = approvals
        .request(PermissionRequest {
            provider: PROVIDER_NAME.to_owned(),
            project_path: "/workspace/two".to_owned(),
            session_id: Some("ses_2".to_owned()),
            request_id: "ses_2:per_2".to_owned(),
            summary: "Run another tool".to_owned(),
            description: "Another OpenCode project requested permission.".to_owned(),
            provider_details: json!({ "projectPath": "/workspace/two" }),
        })
        .unwrap();
    let other_waiter = approvals
        .request(PermissionRequest {
            provider: "other".to_owned(),
            project_path: "/workspace/other".to_owned(),
            session_id: None,
            request_id: "request-1".to_owned(),
            summary: "Run another tool".to_owned(),
            description: "Another provider requested permission.".to_owned(),
            provider_details: Value::Null,
        })
        .unwrap();

    let pending_ids = HashSet::from(["ses_1:per_1".to_owned()]);
    deny_pending_approvals(&approvals, Some("/workspace/one"), Some(&pending_ids));

    assert_eq!(
        disconnected_waiter.wait(Duration::from_millis(10)),
        ApprovalDecision::Deny
    );
    assert_eq!(approvals.pending().len(), 2);
    approvals
        .resolve(
            PROVIDER_NAME,
            "/workspace/two",
            "ses_2:per_2",
            ApprovalDecision::AllowOnce,
        )
        .unwrap();
    assert_eq!(
        other_project_waiter.wait(Duration::from_millis(10)),
        ApprovalDecision::AllowOnce
    );
    approvals
        .resolve(
            "other",
            "/workspace/other",
            "request-1",
            ApprovalDecision::AllowOnce,
        )
        .unwrap();
    assert_eq!(
        other_waiter.wait(Duration::from_millis(10)),
        ApprovalDecision::AllowOnce
    );
}
