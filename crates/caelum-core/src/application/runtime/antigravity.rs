use super::{Options, ProviderRuntime, Reply, SessionKey, Summary};
use crate::application::Scope;

#[cfg(all(test, unix))]
mod tests;

impl ProviderRuntime {
    pub(super) fn list_antigravity(&self, scope: &Scope) -> Result<Vec<Summary>, String> {
        self.antigravity
            .list_sessions(&scope.project)
            .map_err(|e| e.to_string())
            .map(|list| antigravity_summaries(scope, list.sessions))
    }

    pub(super) fn list_archived_antigravity(&self, scope: &Scope) -> Result<Vec<Summary>, String> {
        self.antigravity
            .list_archived_sessions(&scope.project)
            .map_err(|e| e.to_string())
            .map(|list| antigravity_summaries(scope, list.sessions))
    }

    pub(super) fn start_antigravity(
        &self,
        scope: &Scope,
        options: &Options,
    ) -> Result<Summary, String> {
        self.antigravity
            .start_session_with_options(
                &scope.project,
                options.model.as_deref(),
                options.effort.as_deref(),
                options.agent.as_deref(),
            )
            .map(|s| summary(scope, s.session))
            .map_err(|e| e.to_string())
    }

    pub(super) fn resume_antigravity(&self, key: &SessionKey) -> Result<Reply, String> {
        self.antigravity
            .resume_session(&key.scope.project, &key.id)
            .map(|(info, page)| Reply::Resumed(summary(&key.scope, info.session), Box::new(page)))
            .map_err(|e| e.to_string())
    }
}

fn antigravity_summaries(
    scope: &Scope,
    sessions: Vec<caelum_protocol::AntigravitySession>,
) -> Vec<Summary> {
    sessions.into_iter().map(|s| summary(scope, s)).collect()
}

fn summary(scope: &Scope, s: caelum_protocol::AntigravitySession) -> Summary {
    Summary {
        key: SessionKey {
            scope: scope.clone(),
            id: s.id,
        },
        title: s.title,
        updated_at: s.updated_at,
        working: s.is_working,
        parent_id: None,
        options: Options {
            model: s.model,
            effort: s.effort,
            agent: s.agent,
            ..Default::default()
        },
    }
}
