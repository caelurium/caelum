use super::{Options, Provider, ProviderRuntime, Reply, SessionKey, Summary};
use crate::application::{CodexPermissions, Scope};
use caelum_protocol::{
    AntigravitySession, CodexSessionInfo, CodexThreadInfo, OpenCodeSession, ProviderChoices,
    SessionDetails,
};

fn provider_result<T>(result: Result<T, impl std::fmt::Display>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

impl Summary {
    fn codex_thread(scope: &Scope, thread: CodexThreadInfo, options: Options) -> Self {
        Self {
            key: SessionKey {
                scope: scope.clone(),
                id: thread.id,
            },
            parent_id: None,
            title: crate::codex::thread_title(thread.name, thread.preview),
            updated_at: thread.updated_at.map(|at| at.saturating_mul(1000)),
            working: thread.is_working,
            options,
        }
    }

    pub(super) fn codex(scope: &Scope, info: CodexSessionInfo) -> Self {
        let permissions = CodexPermissions::from_session(&info);
        Self::codex_thread(
            scope,
            info.thread,
            Options {
                model: info.model,
                effort: info.effort,
                service_tier: info.service_tier,
                agent: None,
                permissions,
            },
        )
    }

    pub(super) fn opencode(scope: &Scope, session: OpenCodeSession) -> Self {
        Self {
            key: SessionKey {
                scope: scope.clone(),
                id: session.id,
            },
            parent_id: session.parent_id,
            title: session.title.unwrap_or_default(),
            updated_at: session.updated_at,
            working: session.is_working,
            options: Options {
                model: session.model,
                effort: session.effort,
                agent: session.agent,
                ..Default::default()
            },
        }
    }

    pub(super) fn antigravity(scope: &Scope, session: AntigravitySession) -> Self {
        Self {
            key: SessionKey {
                scope: scope.clone(),
                id: session.id,
            },
            parent_id: None,
            title: session.title,
            updated_at: session.updated_at,
            working: session.is_working,
            options: Options {
                model: session.model,
                effort: session.effort,
                agent: session.agent,
                ..Default::default()
            },
        }
    }
}

impl ProviderRuntime {
    pub(super) fn list_sessions(
        &self,
        scope: &Scope,
        archived: bool,
    ) -> Result<Vec<Summary>, String> {
        let project = &scope.project;
        match scope.provider {
            Provider::Codex => {
                let list = if archived {
                    self.codex.list_archived_sessions(project)
                } else {
                    self.codex.list_sessions(project)
                };
                Ok(provider_result(list)?
                    .threads
                    .into_iter()
                    .map(|thread| Summary::codex_thread(scope, thread, Options::default()))
                    .collect())
            }
            Provider::OpenCode => {
                let list = if archived {
                    self.opencode.list_archived_sessions(project)
                } else {
                    self.opencode.list_sessions(project)
                };
                Ok(provider_result(list)?
                    .sessions
                    .into_iter()
                    .map(|session| Summary::opencode(scope, session))
                    .collect())
            }
            Provider::Antigravity => {
                let list = if archived {
                    self.antigravity.list_archived_sessions(project)
                } else {
                    self.antigravity.list_sessions(project)
                };
                Ok(provider_result(list)?
                    .sessions
                    .into_iter()
                    .map(|session| Summary::antigravity(scope, session))
                    .collect())
            }
        }
    }

    pub(super) fn start_session(
        &self,
        scope: &Scope,
        options: &Options,
    ) -> Result<Summary, String> {
        match scope.provider {
            Provider::Codex => {
                let info = provider_result(self.codex.start_thread(&scope.project, options))?;
                let mut summary = Summary::codex(scope, info);
                summary.options.permissions = summary.options.permissions.or(options.permissions);
                summary.options.service_tier = summary
                    .options
                    .service_tier
                    .or_else(|| options.service_tier.clone());
                Ok(summary)
            }
            Provider::OpenCode => provider_result(self.opencode.start_session_with_options(
                &scope.project,
                options.model.as_deref(),
                options.effort.as_deref(),
                options.agent.as_deref(),
            ))
            .map(|info| Summary::opencode(scope, info.session)),
            Provider::Antigravity => self.start_antigravity(scope, options),
        }
    }

    pub(super) fn resume_session(&self, key: &SessionKey) -> Result<Reply, String> {
        match key.scope.provider {
            Provider::Codex => {
                provider_result(self.codex.resume_session(&key.scope.project, &key.id))
                    .map(|info| Reply::Session(Summary::codex(&key.scope, info)))
            }
            Provider::OpenCode => self.resume_opencode(key),
            Provider::Antigravity => self.resume_antigravity(key),
        }
    }

    pub(super) fn choices(&self, scope: &Scope) -> Result<ProviderChoices, String> {
        let project = &scope.project;
        match scope.provider {
            Provider::Codex => provider_result(self.codex.choices(project)),
            Provider::OpenCode => provider_result(self.opencode.choices(project)),
            Provider::Antigravity => provider_result(self.antigravity.choices(project)),
        }
    }

    pub(super) fn session_details(
        &self,
        key: &SessionKey,
        branch_only: bool,
    ) -> Result<SessionDetails, String> {
        let project = &key.scope.project;
        let id = &key.id;
        let details = match key.scope.provider {
            Provider::Codex if branch_only => {
                provider_result(self.codex.session_details_without_changes(project, id))?
            }
            Provider::OpenCode if branch_only => {
                provider_result(self.opencode.session_details_without_changes(project, id))?
            }
            Provider::Codex => provider_result(self.codex.session_details(project, id))?,
            Provider::OpenCode => provider_result(self.opencode.session_details(project, id))?,
            Provider::Antigravity => {
                provider_result(self.antigravity.session_details(project, id))?
            }
        };
        Ok(self
            .branches
            .details(project, key.scope.provider.as_str(), id, details))
    }

    pub(super) fn archive(&self, key: &SessionKey, archived: bool) -> Result<(), String> {
        let project = &key.scope.project;
        let id = &key.id;
        match key.scope.provider {
            Provider::Codex => {
                provider_result(self.codex.set_session_archived(project, id, archived))
            }
            Provider::OpenCode => {
                provider_result(self.opencode.set_session_archived(project, id, archived))
            }
            Provider::Antigravity => {
                provider_result(self.antigravity.set_session_archived(project, id, archived))
            }
        }
    }

    pub(super) fn delete_session(&self, key: &SessionKey) -> Result<(), String> {
        let project = &key.scope.project;
        let id = &key.id;
        match key.scope.provider {
            Provider::Codex => provider_result(self.codex.delete_session(project, id)),
            Provider::OpenCode => provider_result(self.opencode.delete_session(project, id)),
            Provider::Antigravity => provider_result(self.antigravity.delete_session(project, id)),
        }
    }

    pub(super) fn rename(&self, key: &SessionKey, title: &str) -> Result<(), String> {
        let project = &key.scope.project;
        let id = &key.id;
        match key.scope.provider {
            Provider::Codex => provider_result(self.codex.rename(project, id, title)),
            Provider::OpenCode => provider_result(self.opencode.set_title(project, id, title)),
            Provider::Antigravity => provider_result(self.antigravity.rename(project, id, title)),
        }
    }

    pub(super) fn rewind(
        &self,
        key: &SessionKey,
        before: &str,
        tip: &str,
        files: bool,
    ) -> Result<(), String> {
        let project = &key.scope.project;
        match key.scope.provider {
            Provider::Codex if !files => {
                provider_result(self.codex.rewind(project, &key.id, before, tip))
            }
            Provider::Codex => Err("Codex rewinds conversation history only.".into()),
            Provider::OpenCode => {
                provider_result(self.opencode.rewind(project, &key.id, before, tip, files))
            }
            Provider::Antigravity => {
                Err("Antigravity ACP does not support rewinding sessions.".into())
            }
        }
    }

    pub(super) fn cancel(&self, key: &SessionKey) -> Result<(), String> {
        let project = &key.scope.project;
        let id = &key.id;
        match key.scope.provider {
            Provider::Codex => provider_result(self.codex.cancel_turn(project, id)),
            Provider::OpenCode => provider_result(self.opencode.cancel_turn(project, id)),
            Provider::Antigravity => provider_result(self.antigravity.cancel_turn(project, id)),
        }
    }
}
