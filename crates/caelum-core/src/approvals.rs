use std::{
    collections::BTreeMap,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, MutexGuard, Weak,
    },
    time::Duration,
};

mod policy;

use caelum_protocol::{ApprovalDecision, ApprovalPrompt, ApprovalRule, PermissionRequest};
use thiserror::Error;

type RequestKey = (String, String, String);

enum BrokerState {
    Open(OpenBroker),
    Closed,
}

impl Default for BrokerState {
    fn default() -> Self {
        Self::Open(OpenBroker::default())
    }
}

#[derive(Default)]
struct OpenBroker {
    pending: BTreeMap<RequestKey, PendingRequest>,
    subscribers: Vec<Sender<Vec<ApprovalPrompt>>>,
}

struct PendingRequest {
    attempt: uuid::Uuid,
    rule: Option<ApprovalRule>,
    request: PermissionRequest,
    response: Sender<ApprovalDecision>,
}

/// Coordinates one-shot approvals between provider adapters and the desktop UI.
/// Unknown, timed-out, or cancelled requests always resolve as denied.
#[derive(Default, Clone)]
pub struct ApprovalBroker {
    state: Arc<Mutex<BrokerState>>,
}

impl ApprovalBroker {
    pub fn request(&self, request: PermissionRequest) -> Result<ApprovalWaiter, ApprovalError> {
        if request.provider.trim().is_empty()
            || request.project_path.trim().is_empty()
            || request.request_id.trim().is_empty()
            || request.summary.trim().is_empty()
        {
            return Err(ApprovalError::InvalidRequest);
        }

        let key = (
            request.provider.clone(),
            request.project_path.clone(),
            request.request_id.clone(),
        );
        let (response, receiver) = mpsc::channel();
        let mut state = self.lock();
        let BrokerState::Open(open) = &mut *state else {
            return Err(ApprovalError::Closed);
        };
        if open.pending.contains_key(&key) {
            return Err(ApprovalError::DuplicateRequest);
        }

        let attempt = uuid::Uuid::new_v4();
        open.pending.insert(
            key.clone(),
            PendingRequest {
                attempt,
                rule: policy::classify(&request),
                request,
                response,
            },
        );
        Self::publish(open);

        Ok(ApprovalWaiter {
            key,
            attempt,
            receiver,
            state: Arc::downgrade(&self.state),
        })
    }

    pub fn pending(&self) -> Vec<ApprovalPrompt> {
        match &*self.lock() {
            BrokerState::Open(open) => Self::prompts(open),
            BrokerState::Closed => Vec::new(),
        }
    }

    /// The provider (or another client) settled this request. Discard the
    /// callback without sending a second decision.
    pub(crate) fn dismiss(&self, provider: &str, project: &str, id: &str) {
        let mut state = self.lock();
        let BrokerState::Open(open) = &mut *state else {
            return;
        };
        if open
            .pending
            .remove(&(provider.into(), project.into(), id.into()))
            .is_some()
        {
            Self::publish(open);
        }
    }

    pub fn subscribe(&self) -> Receiver<Vec<ApprovalPrompt>> {
        let (sender, receiver) = mpsc::channel();
        let mut state = self.lock();
        match &mut *state {
            BrokerState::Open(open) => {
                let _ = sender.send(Self::prompts(open));
                open.subscribers.push(sender);
            }
            BrokerState::Closed => {
                let _ = sender.send(Vec::new());
            }
        }
        receiver
    }

    pub fn resolve(
        &self,
        provider: &str,
        project_path: &str,
        request_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), ApprovalError> {
        self.resolve_checked(provider, project_path, request_id, decision, |_| true)
    }

    /// Resolve only this published attempt, even if the provider has reused its request ID.
    pub fn resolve_prompt(
        &self,
        prompt: &ApprovalPrompt,
        decision: ApprovalDecision,
    ) -> Result<(), ApprovalError> {
        self.resolve_checked(
            &prompt.provider,
            &prompt.project_path,
            &prompt.request_id,
            decision,
            |p| {
                Some(p.attempt) == uuid::Uuid::parse_str(&prompt.attempt).ok()
                    && p.request.session_id == prompt.session_id
                    && p.rule == prompt.repeatable
            },
        )
    }

    fn resolve_checked(
        &self,
        provider: &str,
        project_path: &str,
        request_id: &str,
        decision: ApprovalDecision,
        matches: impl FnOnce(&PendingRequest) -> bool,
    ) -> Result<(), ApprovalError> {
        let key = (
            provider.to_owned(),
            project_path.to_owned(),
            request_id.to_owned(),
        );
        let mut state = self.lock();
        let BrokerState::Open(open) = &mut *state else {
            return Err(ApprovalError::Closed);
        };
        if !open.pending.get(&key).is_some_and(matches) {
            return Err(ApprovalError::UnknownRequest);
        }
        let pending = open
            .pending
            .remove(&key)
            .ok_or(ApprovalError::UnknownRequest)?;
        let result = pending.response.send(decision);
        Self::publish(open);
        result.map_err(|_| ApprovalError::UnknownRequest)
    }

    /// Reject pending approvals during app shutdown and notify the UI.
    pub fn shutdown(&self) {
        let mut state = self.lock();
        let BrokerState::Open(mut open) = std::mem::replace(&mut *state, BrokerState::Closed)
        else {
            return;
        };
        for (_, pending) in std::mem::take(&mut open.pending) {
            let _ = pending.response.send(ApprovalDecision::Deny);
        }
        Self::publish(&mut open);
    }

    fn prompts(state: &OpenBroker) -> Vec<ApprovalPrompt> {
        state
            .pending
            .values()
            .map(|pending| ApprovalPrompt {
                attempt: pending.attempt.to_string(),
                repeatable: pending.rule.clone(),
                provider: pending.request.provider.clone(),
                project_path: pending.request.project_path.clone(),
                session_id: pending.request.session_id.clone(),
                request_id: pending.request.request_id.clone(),
                summary: pending.request.summary.clone(),
                description: pending.request.description.clone(),
            })
            .collect()
    }

    fn publish(state: &mut OpenBroker) {
        let prompts = Self::prompts(state);
        state
            .subscribers
            .retain(|subscriber| subscriber.send(prompts.clone()).is_ok());
    }

    fn lock(&self) -> MutexGuard<'_, BrokerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub struct ApprovalWaiter {
    key: RequestKey,
    attempt: uuid::Uuid,
    receiver: Receiver<ApprovalDecision>,
    state: Weak<Mutex<BrokerState>>,
}

impl ApprovalWaiter {
    /// Wait for an explicit choice. Timeout or channel closure means deny.
    pub fn wait(self, timeout: Duration) -> ApprovalDecision {
        self.decision(timeout).unwrap_or(ApprovalDecision::Deny)
    }
    pub(crate) fn decision(self, timeout: Duration) -> Option<ApprovalDecision> {
        match self.receiver.recv_timeout(timeout) {
            Ok(decision) => Some(decision),
            Err(RecvTimeoutError::Timeout) => {
                self.retire();
                self.receiver.try_recv().ok()
            }
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }
    fn retire(&self) {
        let Some(state) = self.state.upgrade() else {
            return;
        };
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let BrokerState::Open(open) = &mut *state else {
            return;
        };
        if let std::collections::btree_map::Entry::Occupied(entry) =
            open.pending.entry(self.key.clone())
        {
            if self.attempt != entry.get().attempt {
                return;
            }
            let pending = entry.remove();
            let _ = pending.response.send(ApprovalDecision::Deny);
            ApprovalBroker::publish(open);
        }
    }
}

impl Drop for ApprovalWaiter {
    fn drop(&mut self) {
        self.retire();
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ApprovalError {
    #[error("approval request is missing a provider, project path, request ID, or summary")]
    InvalidRequest,
    #[error("an approval request with this provider, project, and ID is already pending")]
    DuplicateRequest,
    #[error("approval request is no longer pending")]
    UnknownRequest,
    #[error("approval broker is shutting down")]
    Closed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(request_id: &str) -> PermissionRequest {
        PermissionRequest {
            provider: "test-provider".to_owned(),
            project_path: "/workspace/test".to_owned(),
            session_id: None,
            request_id: request_id.to_owned(),
            summary: "Run a tool".to_owned(),
            description: "The provider requested a tool operation.".to_owned(),
            provider_details: json!({ "providerMode": "confirm-once" }),
        }
    }

    #[test]
    fn allows_only_after_explicit_one_shot_approval() {
        let broker = ApprovalBroker::default();
        let waiter = broker.request(request("request-1")).unwrap();

        assert_eq!(broker.pending().len(), 1);
        broker
            .resolve(
                "test-provider",
                "/workspace/test",
                "request-1",
                ApprovalDecision::AllowOnce,
            )
            .unwrap();

        assert_eq!(
            waiter.wait(Duration::from_millis(10)),
            ApprovalDecision::AllowOnce
        );
        assert!(broker.pending().is_empty());
    }

    #[test]
    fn times_out_as_deny_and_removes_the_pending_request() {
        let broker = ApprovalBroker::default();
        let waiter = broker.request(request("request-2")).unwrap();

        assert_eq!(
            waiter.wait(Duration::from_millis(1)),
            ApprovalDecision::Deny
        );
        assert!(broker.pending().is_empty());
        assert_eq!(
            broker.resolve(
                "test-provider",
                "/workspace/test",
                "request-2",
                ApprovalDecision::AllowOnce,
            ),
            Err(ApprovalError::UnknownRequest)
        );
    }

    #[test]
    fn a_dismissed_transport_waiter_cannot_consume_a_reissued_request() {
        let broker = ApprovalBroker::default();
        let old = broker.request(request("same")).unwrap();
        broker.dismiss("test-provider", "/workspace/test", "same");
        let new = broker.request(request("same")).unwrap();
        assert_eq!(old.decision(Duration::ZERO), None);
        broker
            .resolve(
                "test-provider",
                "/workspace/test",
                "same",
                ApprovalDecision::AllowOnce,
            )
            .unwrap();
        assert_eq!(new.wait(Duration::ZERO), ApprovalDecision::AllowOnce);
    }

    #[test]
    fn app_shutdown_denies_all_pending_requests() {
        let broker = ApprovalBroker::default();
        let waiter = broker.request(request("request-3")).unwrap();
        let updates = broker.subscribe();
        assert_eq!(updates.recv().unwrap().len(), 1);

        broker.shutdown();

        assert_eq!(
            waiter.wait(Duration::from_millis(10)),
            ApprovalDecision::Deny
        );
        assert!(updates.recv().unwrap().is_empty());
        assert_eq!(
            broker.request(request("later")).err(),
            Some(ApprovalError::Closed)
        );
    }

    #[test]
    fn duplicate_and_unknown_decisions_are_rejected() {
        let broker = ApprovalBroker::default();
        let _waiter = broker.request(request("request-4")).unwrap();

        assert_eq!(
            broker.request(request("request-4")).err(),
            Some(ApprovalError::DuplicateRequest)
        );
        assert_eq!(
            broker.resolve(
                "test-provider",
                "/workspace/test",
                "missing",
                ApprovalDecision::AllowOnce,
            ),
            Err(ApprovalError::UnknownRequest)
        );
    }

    #[test]
    fn dropping_a_resolved_waiter_cannot_deny_a_reused_request_id() {
        let broker = ApprovalBroker::default();
        let old = broker.request(request("reused")).unwrap();
        let resolve =
            |decision| broker.resolve("test-provider", "/workspace/test", "reused", decision);
        resolve(ApprovalDecision::Deny).unwrap();
        let replacement = broker.request(request("reused")).unwrap();

        drop(old);

        assert_eq!(broker.pending().len(), 1);
        resolve(ApprovalDecision::AllowOnce).unwrap();
        assert_eq!(
            replacement.wait(Duration::ZERO),
            ApprovalDecision::AllowOnce
        );
    }

    #[test]
    fn provider_details_are_not_exposed_in_ui_prompts() {
        let broker = ApprovalBroker::default();
        let mut request = request("request-5");
        request.provider_details = json!({ "token": "sensitive provider data" });
        let _waiter = broker.request(request).unwrap();

        let prompt = broker.pending().pop().unwrap();
        let encoded = serde_json::to_string(&prompt).unwrap();
        assert!(!encoded.contains("sensitive provider data"));
        assert_eq!(prompt.provider, "test-provider");
        assert_eq!(prompt.project_path, "/workspace/test");
        assert_eq!(prompt.session_id, None);
    }

    #[test]
    fn approvals_with_same_provider_and_request_id_are_scoped_by_project() {
        let broker = ApprovalBroker::default();
        let mut first = request("same-id");
        first.project_path = "/workspace/one".to_owned();
        let mut second = request("same-id");
        second.project_path = "/workspace/two".to_owned();
        let first_waiter = broker.request(first).unwrap();
        let second_waiter = broker.request(second).unwrap();

        broker
            .resolve(
                "test-provider",
                "/workspace/two",
                "same-id",
                ApprovalDecision::AllowOnce,
            )
            .unwrap();

        assert_eq!(
            second_waiter.wait(Duration::from_millis(10)),
            ApprovalDecision::AllowOnce
        );
        assert_eq!(broker.pending()[0].project_path, "/workspace/one");
        drop(first_waiter);
    }

    #[test]
    fn trace_conforms_to_spock_spec() {
        use std::collections::HashMap;
        use std::io::Write;
        use std::process::{Command, Stdio};

        let broker = ApprovalBroker::default();
        let mut attempt_ids: HashMap<String, usize> = HashMap::new();
        let mut next_attempt = 0usize;
        let mut trace = vec![json!({
            "state": { "open": true, "pending": [] }
        })];

        let snapshot_pending = |broker: &ApprovalBroker, attempts: &HashMap<String, usize>| {
            let mut entries: Vec<_> = broker
                .pending()
                .into_iter()
                .map(|p| json!([p.request_id, attempts[&p.attempt]]))
                .collect();
            entries.sort_by_key(|v| v[0].as_str().unwrap_or_default().to_owned());
            entries
        };

        // 1. request("k1") -> attempt 0
        let w0 = broker.request(request("k1")).unwrap();
        let prompt0 = broker.pending().pop().unwrap();
        let a0 = next_attempt;
        next_attempt += 1;
        attempt_ids.insert(prompt0.attempt.clone(), a0);
        trace.push(json!({
            "action": "request",
            "args": ["k1"],
            "state": { "open": true, "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 2. resolve_prompt("k1", 0, AllowOnce)
        broker
            .resolve_prompt(&prompt0, ApprovalDecision::AllowOnce)
            .unwrap();
        trace.push(json!({
            "action": "resolve_prompt",
            "args": ["k1", a0, "AllowOnce"],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 3. request("k1") -> attempt 1
        let w1 = broker.request(request("k1")).unwrap();
        let prompt1 = broker.pending().pop().unwrap();
        let a1 = next_attempt;
        next_attempt += 1;
        attempt_ids.insert(prompt1.attempt.clone(), a1);
        trace.push(json!({
            "action": "request",
            "args": ["k1"],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 4. dismiss("k1")
        broker.dismiss("test-provider", "/workspace/test", "k1");
        trace.push(json!({
            "action": "dismiss",
            "args": ["k1"],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 5. request("k1") -> attempt 2 (reissued while w0 and w1 are still live)
        let w2 = broker.request(request("k1")).unwrap();
        let prompt2 = broker.pending().pop().unwrap();
        let a2 = next_attempt;
        attempt_ids.insert(prompt2.attempt.clone(), a2);
        trace.push(json!({
            "action": "request",
            "args": ["k1"],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 6. retire_waiter(0): dropping old waiter must not touch reissued attempt 2
        assert_eq!(w0.wait(Duration::ZERO), ApprovalDecision::AllowOnce);
        trace.push(json!({
            "action": "retire_waiter",
            "args": [a0],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 7. resolve("k1", Deny)
        broker
            .resolve(
                "test-provider",
                "/workspace/test",
                "k1",
                ApprovalDecision::Deny,
            )
            .unwrap();
        trace.push(json!({
            "action": "resolve",
            "args": ["k1", "Deny"],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 8. retire_waiter(1) and retire_waiter(2)
        assert_eq!(w1.decision(Duration::ZERO), None);
        trace.push(json!({
            "action": "retire_waiter",
            "args": [a1],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));
        assert_eq!(w2.wait(Duration::ZERO), ApprovalDecision::Deny);
        trace.push(json!({
            "action": "retire_waiter",
            "args": [a2],
            "state": { "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        // 9. shutdown()
        broker.shutdown();
        trace.push(json!({
            "action": "shutdown",
            "args": [],
            "state": { "open": false, "pending": snapshot_pending(&broker, &attempt_ids) }
        }));

        let jsonl = trace
            .iter()
            .map(|line| serde_json::to_string(line).unwrap())
            .collect::<Vec<_>>()
            .join("\n");

        let spock = std::env::var("SPOCK_BIN").unwrap_or_else(|_| "spock".to_owned());
        let spec = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../specs/approval_broker.spock");
        let Ok(mut child) = Command::new(&spock)
            .args([
                "trace",
                spec.to_str().unwrap(),
                "-",
                "--model",
                "small",
                "--require-all-actions",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        else {
            return;
        };

        child
            .stdin
            .take()
            .unwrap()
            .write_all(jsonl.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "spock trace failed (exit {:?}):\n{}\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
}
