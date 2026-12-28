use super::{lock, transport, AntigravityError, AntigravityProvider, Project, PROVIDER_NAME};
use serde_json::json;
use std::path::Path;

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
