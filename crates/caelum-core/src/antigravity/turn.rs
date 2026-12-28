use super::{
    lock, transport, AcpConnection, AntigravityError, AntigravityEvent, AntigravityProvider,
    PendingCall, Project, PROVIDER_NAME,
};
use serde_json::{json, Value};
use std::{path::Path, sync::atomic::Ordering};

impl AcpConnection {
    pub(super) fn send_prompt(
        &self,
        project: &str,
        session_id: &str,
        blocks: Vec<Value>,
    ) -> Result<(), AntigravityError> {
        let request = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut progress = lock(&self.progress);
        progress.on_prompt_started(session_id, request);
        transport::publish_event(
            &self.subscribers,
            AntigravityEvent {
                project_path: project.to_owned(),
                session_id: Some(session_id.to_owned()),
                method: "antigravity/turnStarted".into(),
                params: json!({
                    "sessionId": session_id,
                    "turnId": uuid::Uuid::new_v4().to_string(),
                    "_created": crate::application::presentation::now(),
                }),
            },
        );
        drop(progress);

        let mut params = json!({"sessionId": session_id});
        params["prompt"] = Value::Array(blocks);
        let call = PendingCall::Prompt {
            session_id: session_id.to_owned(),
            request,
        };
        if let Err(error) = self.send_request(request, "session/prompt", params, call) {
            lock(&self.progress).on_prompt_send_failed(session_id, request);
            return Err(error);
        }
        Ok(())
    }
}

impl AntigravityProvider {
    pub fn send_prompt_with_options(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        prompt: &str,
        model: Option<&str>,
        effort: Option<&str>,
        agent: Option<&str>,
    ) -> Result<(), AntigravityError> {
        self.send_project_prompt(
            project_path,
            session_id,
            prompt,
            (model, effort, agent),
            None,
        )
    }

    pub fn cancel_turn(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
    ) -> Result<(), AntigravityError> {
        let project = Project::open(project_path)?;
        let connection = self.connection(&project)?;
        self.verify_session_owned(&connection, &project, session_id)?;
        let result = connection.notify("session/cancel", json!({ "sessionId": session_id }));
        if result.is_ok() {
            let path = project.path().to_string_lossy();
            self.inner
                .questions
                .clear(PROVIDER_NAME, &path, Some(session_id));
            self.inner
                .approvals
                .clear(PROVIDER_NAME, &path, Some(session_id));
            let effect = lock(&connection.progress).on_cancel(session_id);
            if let Some(effect) = effect {
                transport::dispatch_progress_effect(
                    &path,
                    effect,
                    &self.inner.subscribers,
                    &connection.progress,
                    &self.inner.questions,
                );
            }
        }
        result
    }
}
