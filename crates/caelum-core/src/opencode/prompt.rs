use super::{select_model, OpenCodeError, OpenCodeProvider, OpenCodeServer};
use reqwest::Method;
use serde_json::json;
use std::path::Path;

pub(crate) enum Delivery {
    Queue,
    Steer,
}

impl OpenCodeProvider {
    pub(crate) fn project_instructions(
        &self,
        path: &str,
        id: &str,
        context: &str,
    ) -> Result<(), OpenCodeError> {
        let project = self.project(path)?;
        let server = self.server(&project)?;
        self.session_metadata(&server, &project, id)?;
        server
            .request_json(
                Method::PUT,
                &format!("/api/experimental/session/{id}/instructions/entries/caelum.projects"),
                &[],
                Some(json!({"value":context})),
            )
            .map_err(|e| {
                OpenCodeError::Protocol(format!(
                    "OpenCode could not update session project instructions: {e}"
                ))
            })?;
        Ok(())
    }

    pub fn send_prompt_with_id(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        prompt: &str,
        message_id: Option<&str>,
    ) -> Result<(), OpenCodeError> {
        self.send_prompt_with_options(project_path, session_id, prompt, message_id, None, None)
    }

    pub fn send_prompt_with_options(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        prompt: &str,
        message_id: Option<&str>,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<(), OpenCodeError> {
        self.send_with_skills(
            project_path,
            session_id,
            prompt,
            message_id,
            (model, effort),
            &[],
        )
    }

    pub(crate) fn send_with_skills(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        prompt: &str,
        message_id: Option<&str>,
        (model, effort): (Option<&str>, Option<&str>),
        skills: &[String],
    ) -> Result<(), OpenCodeError> {
        if prompt.trim().is_empty() {
            return Err(OpenCodeError::EmptyPrompt);
        }
        let project = self.project(project_path)?;
        let server = self.server(&project)?;
        let session = self.session_metadata(&server, &project, session_id)?;
        select_model(&server, &project, &session, model, effort)?;
        self.ensure_mcp(&server, &project);
        server.prompt(session_id, prompt, message_id, skills, None)
    }

    pub fn enqueue_prompt(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        message_id: &str,
        prompt: &str,
    ) -> Result<(), OpenCodeError> {
        self.deliver_with_skills(
            project_path,
            session_id,
            message_id,
            prompt,
            &[],
            Delivery::Queue,
        )
    }

    /// Deliver to the running session without changing its agent or model.
    pub(crate) fn deliver_with_skills(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        message_id: &str,
        prompt: &str,
        skills: &[String],
        delivery: Delivery,
    ) -> Result<(), OpenCodeError> {
        if prompt.trim().is_empty() {
            return Err(OpenCodeError::EmptyPrompt);
        }
        let project = self.project(project_path)?;
        let server = self.server(&project)?;
        self.session_metadata(&server, &project, session_id)?;
        self.ensure_mcp(&server, &project);
        server.prompt(session_id, prompt, Some(message_id), skills, Some(delivery))
    }
}

impl OpenCodeServer {
    fn prompt(
        &self,
        session_id: &str,
        prompt: &str,
        message_id: Option<&str>,
        skills: &[String],
        delivery: Option<Delivery>,
    ) -> Result<(), OpenCodeError> {
        let path = format!("/api/session/{session_id}/prompt");
        let (prompt, images) = crate::application::provider_prompt(prompt);
        let mut body = json!({"text":prompt,"id":message_id});
        match delivery {
            Some(Delivery::Queue) => body["delivery"] = "queue".into(),
            Some(Delivery::Steer) => {
                body["delivery"] = "steer".into();
                body["metadata"] = json!({"caelumSteering":true});
            }
            None => {}
        }
        if !skills.is_empty() {
            body["skills"] = skills.iter().map(|id| json!({"id": id})).collect();
        }
        if !images.is_empty() {
            body["files"] = json!(images
                .iter()
                .map(|a| json!({"uri":a.content,"name":a.path}))
                .collect::<Vec<_>>());
        }
        self.request_json(Method::POST, &path, &[], Some(body))?;
        Ok(())
    }
}
