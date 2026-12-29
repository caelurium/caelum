use super::{Options, Provider, ProviderRuntime, Reply, SessionKey, Steering, Summary};
use crate::application::{
    commands::CodexCommand, Attachment, AttachmentKind, CodexPermissions, ExportFormat,
    ForkBoundary, Scope,
};
use crate::opencode::Delivery;

#[cfg(all(test, unix))]
mod tests;

impl Summary {
    pub(super) fn codex(scope: &Scope, info: caelum_protocol::CodexSessionInfo) -> Self {
        let permissions = CodexPermissions::from_session(&info);
        Self {
            key: SessionKey {
                scope: scope.clone(),
                id: info.thread.id,
            },
            parent_id: None,
            title: crate::codex::thread_title(info.thread.name, info.thread.preview),
            updated_at: info.thread.updated_at.map(|at| at.saturating_mul(1000)),
            working: info.thread.is_working,
            options: Options {
                model: info.model,
                effort: info.effort,
                service_tier: info.service_tier,
                agent: None,
                permissions,
            },
        }
    }
}

impl ProviderRuntime {
    pub(super) fn commands(&self, scope: &Scope) -> Result<Reply, String> {
        let path = &scope.project;
        match scope.provider {
            Provider::OpenCode => self.opencode.commands(path).map_err(|e| e.to_string()),
            Provider::Antigravity => self.antigravity.commands(path).map_err(|e| e.to_string()),
            Provider::Codex => Ok(CodexCommand::catalog()),
        }
        .map(Reply::Commands)
    }

    pub(super) fn skills(&self, scope: &Scope) -> Result<Reply, String> {
        let path = &scope.project;
        match scope.provider {
            Provider::OpenCode => self.opencode.skills(path).map_err(|e| e.to_string()),
            Provider::Antigravity => self.antigravity.skills(path).map_err(|e| e.to_string()),
            Provider::Codex => self.codex.skills(path).map_err(|e| e.to_string()),
        }
        .map(Reply::Skills)
    }

    pub(super) fn steer(
        &self,
        key: &SessionKey,
        text: &str,
        target: &Steering,
    ) -> Result<(), String> {
        match (key.scope.provider, target) {
            (
                Provider::Codex,
                Steering::Codex {
                    expected_turn_id,
                    skills,
                },
            ) => self
                .codex
                .steer_prompt(&key.scope.project, &key.id, expected_turn_id, text, skills)
                .map_err(|e| e.to_string()),
            (Provider::OpenCode, Steering::OpenCode { message_id, skills }) => {
                self.deliver_opencode(key, message_id, text, skills, Delivery::Steer)
            }
            _ => Err("Invalid steering target for this session".into()),
        }
    }

    pub(super) fn deliver_opencode(
        &self,
        key: &SessionKey,
        id: &str,
        text: &str,
        skills: &[String],
        delivery: Delivery,
    ) -> Result<(), String> {
        self.opencode
            .deliver_with_skills(&key.scope.project, &key.id, id, text, skills, delivery)
            .map_err(|e| e.to_string())
    }

    pub(super) fn regenerate_title(&self, key: &SessionKey) -> Result<(), String> {
        let project = &key.scope.project;
        match key.scope.provider {
            Provider::OpenCode => self
                .opencode
                .regenerate_title(project, &key.id)
                .map_err(|e| e.to_string()),
            Provider::Antigravity => self
                .antigravity
                .regenerate_title(project, &key.id)
                .map_err(|e| e.to_string()),
            Provider::Codex => self
                .codex
                .regenerate_title(project, &key.id)
                .map_err(|e| e.to_string()),
        }
    }

    pub(super) fn session_focus(
        &self,
        key: &SessionKey,
        model: &str,
        prompt: &str,
    ) -> Result<String, String> {
        let project = &key.scope.project;
        match key.scope.provider {
            Provider::OpenCode => self
                .opencode
                .generate_focus(project, &key.id, model, prompt)
                .map_err(|e| e.to_string()),
            Provider::Codex => crate::side_questions::run_codex_prompt(
                &self.processes,
                self.codex.side_command(project, &key.id)?,
                std::path::Path::new(project),
                &key.id,
                prompt.into(),
                Some(model.into()),
            ),
            Provider::Antigravity => self
                .antigravity
                .generate_focus(project, &key.id, model, prompt)
                .map_err(|e| e.to_string()),
        }
    }

    pub(super) fn project_context(
        &self,
        key: &SessionKey,
        projects: Option<&[crate::application::Binding]>,
    ) -> Result<Option<String>, String> {
        let Some(projects) = projects.filter(|_| key.scope.provider != Provider::Codex) else {
            return Ok(None);
        };
        key.scope.provider.validate_access(projects)?;
        let group = crate::application::ProjectGroup {
            worktree: key.scope.project.clone(),
            projects: projects.to_vec(),
        };
        group.verify_git(self.vm.as_deref())?;
        let context = group.provider_context();
        if key.scope.provider == Provider::OpenCode {
            self.opencode
                .project_instructions(&key.scope.project, &key.id, &context)
                .map_err(|e| e.to_string())?;
        }
        Ok(Some(context))
    }

    pub(super) fn send_prompt(
        &self,
        key: &SessionKey,
        prompt: &str,
        options: &Options,
        skills: &[String],
        message_id: Option<&str>,
        projects: Option<&[crate::application::Binding]>,
    ) -> Result<Reply, String> {
        let context = self.project_context(key, projects)?;
        let excerpt = crate::application::split_context(prompt).0;
        let mut checkpoint = self
            .vm
            .is_none()
            .then(|| {
                crate::checkpoints::capture(&key.scope.project, excerpt)
                    .ok()
                    .flatten()
            })
            .flatten();
        let sent = match key.scope.provider {
            Provider::Codex => self
                .codex
                .start_prompt(
                    &key.scope.project,
                    &key.id,
                    prompt,
                    options,
                    skills,
                    projects,
                )
                .map(|turn_id| {
                    if let Some(cp) = checkpoint.as_mut() {
                        cp.turn_id = turn_id;
                    }
                })
                .map_err(|e| e.to_string()),
            Provider::OpenCode => {
                if let Some(agent) = &options.agent {
                    self.opencode
                        .select_agent(&key.scope.project, &key.id, agent)
                        .map_err(|e| e.to_string())?;
                }
                self.opencode
                    .send_with_skills(
                        &key.scope.project,
                        &key.id,
                        prompt,
                        message_id,
                        (options.model.as_deref(), options.effort.as_deref()),
                        skills,
                    )
                    .map_err(|e| e.to_string())
            }
            Provider::Antigravity => self
                .antigravity
                .send_project_prompt(
                    &key.scope.project,
                    &key.id,
                    prompt,
                    (
                        options.model.as_deref(),
                        options.effort.as_deref(),
                        options.agent.as_deref(),
                    ),
                    context.as_deref(),
                )
                .map_err(|e| e.to_string()),
        };
        match sent {
            Ok(()) => Ok(Reply::Sent(checkpoint)),
            Err(error) => {
                if let Some(cp) = checkpoint {
                    crate::checkpoints::prune_ref(&key.scope.project, &cp.ref_name);
                }
                Err(error)
            }
        }
    }

    pub(super) fn checkpoint_files(
        &self,
        key: &SessionKey,
        from: &str,
        to: &str,
    ) -> Result<Reply, String> {
        if matches!(key.scope.provider, Provider::Codex | Provider::Antigravity) {
            return crate::checkpoints::paths_since(&key.scope.project, from).map(|diff| {
                Reply::ReviewedCheckpointFiles {
                    paths: diff.paths,
                    working_tree: diff.working_tree,
                }
            });
        }
        self.opencode
            .checkpoint_files(&key.scope.project, &key.id, from, to)
            .map(Reply::CheckpointFiles)
            .map_err(|e| e.to_string())
    }

    pub(super) fn export(
        &self,
        key: &SessionKey,
        title: &str,
        format: ExportFormat,
        path: &std::path::Path,
    ) -> Result<(), String> {
        if key.scope.provider == Provider::Codex {
            self.codex
                .verify_export_owner(&key.scope.project, &key.id)
                .map_err(|e| e.to_string())?;
        }
        crate::application::export::save(key, title, format, path, |cursor| {
            self.history_page(key, cursor)
        })
    }

    pub(super) fn edit_branch(
        &self,
        key: &SessionKey,
        boundary: &ForkBoundary,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<Reply, String> {
        let mut attachments = attachments.to_vec();
        for a in &mut attachments {
            if let Some(hash) = a
                .content
                .strip_prefix("opencode-media:")
                .filter(|_| a.kind == AttachmentKind::Image)
            {
                if key.scope.provider != Provider::OpenCode {
                    return Err("Unexpected provider media reference".into());
                }
                a.content = self
                    .opencode
                    .read_image(&key.scope.project, hash)
                    .map_err(|e| format!("Could not restore {}: {e}", a.path))?;
            }
        }
        let child = self.branch(key, boundary)?;
        Ok(Reply::EditableBranch {
            source: key.clone(),
            child,
            text: text.into(),
            attachments,
        })
    }
    pub(super) fn history_page(
        &self,
        key: &SessionKey,
        cursor: Option<&str>,
    ) -> Result<caelum_protocol::SessionHistoryPage, String> {
        match key.scope.provider {
            Provider::Codex => self
                .codex
                .session_history(&key.scope.project, &key.id, cursor)
                .map_err(|e| e.to_string()),
            Provider::OpenCode => self
                .opencode
                .session_history(&key.scope.project, &key.id, cursor)
                .map_err(|e| e.to_string()),
            Provider::Antigravity => self
                .antigravity
                .session_history(&key.scope.project, &key.id)
                .map_err(|e| e.to_string()),
        }
    }
    pub(super) fn fork(
        &self,
        source: &SessionKey,
        boundary: &ForkBoundary,
    ) -> Result<Reply, String> {
        self.branch(source, boundary).map(|child| Reply::Forked {
            source: source.clone(),
            child,
        })
    }

    fn branch(&self, source: &SessionKey, boundary: &ForkBoundary) -> Result<Summary, String> {
        let scope = &source.scope;
        let (id, title, updated_at, options) = match (scope.provider, boundary) {
            (Provider::Codex, ForkBoundary::CodexTurn(turn) | ForkBoundary::CodexBefore(turn)) => {
                let info = self
                    .codex
                    .fork_session(
                        &scope.project,
                        &source.id,
                        turn,
                        matches!(boundary, ForkBoundary::CodexBefore(_)),
                    )
                    .map_err(|e| e.to_string())?;
                return Ok(Summary::codex(scope, info));
            }
            (
                Provider::OpenCode,
                ForkBoundary::OpenCodeBefore(msg) | ForkBoundary::OpenCodeTip(msg),
            ) => {
                let s = self
                    .opencode
                    .fork_session(
                        &scope.project,
                        &source.id,
                        msg,
                        matches!(boundary, ForkBoundary::OpenCodeBefore(_)),
                    )
                    .map_err(|e| e.to_string())?
                    .session;
                (
                    s.id,
                    s.title.unwrap_or_default(),
                    s.updated_at,
                    Options {
                        model: s.model,
                        effort: s.effort,
                        agent: s.agent,
                        ..Default::default()
                    },
                )
            }
            _ => return Err("Fork boundary belongs to a different provider".into()),
        };
        Ok(Summary {
            key: SessionKey {
                scope: scope.clone(),
                id,
            },
            title,
            updated_at,
            options,
            working: false,
            parent_id: None,
        })
    }
}
