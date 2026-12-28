use super::{OpenCodeMove, Options, Provider, ProviderRuntime, Reply, SessionKey, Summary};
use crate::{application::Scope, opencode::OpenCodeError};

impl ProviderRuntime {
    pub(super) fn run_opencode_command(
        &self,
        key: &SessionKey,
        prompt: &str,
        options: &Options,
    ) -> Result<(), String> {
        let command = crate::application::composer::command_text(prompt);
        let input = command
            .trim_start()
            .strip_prefix('/')
            .filter(|s| !s.starts_with('/'))
            .filter(|_| key.scope.provider == Provider::OpenCode)
            .ok_or("Invalid OpenCode command")?;
        let (name, text) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
        if let Some(agent) = &options.agent {
            self.opencode
                .select_agent(&key.scope.project, &key.id, agent)
                .map_err(|e| e.to_string())?;
        }
        self.opencode
            .run_command(
                &key.scope.project,
                &key.id,
                &caelum_protocol::OpenCodeCommandInput {
                    name: name.into(),
                    text: text.into(),
                    files: crate::application::composer::command_files(prompt),
                },
                options.model.as_deref(),
                options.effort.as_deref(),
            )
            .map_err(|e| e.to_string())
    }

    pub(super) fn verify_opencode_move(
        &self,
        from: &SessionKey,
        destination: &str,
    ) -> Result<Reply, String> {
        if from.scope.provider != Provider::OpenCode {
            return Err("Invalid OpenCode relocation target".into());
        }

        let (project, archived) = self
            .opencode
            .session_location(destination, &from.id)
            .map_err(|e| e.to_string())?;
        if project.path != destination {
            return Ok(Reply::Done);
        }
        if from.scope.project != destination {
            self.opencode
                .forget_previous_location(&from.scope.project, &from.id);
        }
        Ok(Reply::SessionMoved(OpenCodeMove {
            from: from.clone(),
            project,
            archived,
            linked_worktree: false,
        }))
    }

    pub(super) fn attach_opencode(&self, key: &SessionKey) -> Result<Reply, String> {
        if key.scope.provider != Provider::OpenCode {
            return Err("External attachment requires OpenCode".into());
        }
        let (session, history, interactive) = self
            .opencode
            .attach_session(&key.scope.project, &key.id)
            .map_err(|e| e.to_string())?;
        Ok(Reply::Attached {
            summary: Summary::opencode(&key.scope, session),
            history: Box::new(history),
            interactive,
        })
    }

    pub(super) fn resume_opencode(&self, key: &SessionKey) -> Result<Reply, String> {
        match self
            .opencode
            .resume_with_history(&key.scope.project, &key.id)
        {
            Ok((info, page)) => Ok(Reply::Resumed(
                Summary::opencode(&key.scope, info.session),
                Box::new(page),
            )),
            Err(OpenCodeError::SessionNotInProject) => {
                let (project, archived) = self
                    .opencode
                    .session_location(&key.scope.project, &key.id)
                    .map_err(|e| e.to_string())?;

                if project.path == key.scope.project {
                    return Err("OpenCode session moved during refresh; refresh again".into());
                }
                let linked_worktree = if let Some(vm) = &self.vm {
                    vm.io.block_on(vm.linked_worktree(&project.path))?
                } else {
                    self.worktrees
                        .list(&key.scope.project, "")
                        .map_err(|e| e.to_string())?
                        .is_some_and(|listing| {
                            listing
                                .worktrees
                                .iter()
                                .any(|tree| tree.available && tree.project.path == project.path)
                        })
                };

                Ok(Reply::SessionMoved(OpenCodeMove {
                    from: key.clone(),
                    project,
                    archived,
                    linked_worktree,
                }))
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

impl Summary {
    pub(super) fn opencode(scope: &Scope, session: caelum_protocol::OpenCodeSession) -> Self {
        Self {
            key: SessionKey {
                scope: scope.clone(),
                id: session.id,
            },
            title: session.title.unwrap_or_default(),
            updated_at: session.updated_at,
            working: session.is_working,
            parent_id: session.parent_id,
            options: Options {
                model: session.model,
                effort: session.effort,
                agent: session.agent,
                ..Default::default()
            },
        }
    }
}
