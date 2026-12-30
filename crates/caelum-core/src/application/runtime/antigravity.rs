use super::{Options, ProviderRuntime, Reply, SessionKey, Summary};
use crate::application::Scope;

#[cfg(all(test, unix))]
mod tests;

impl ProviderRuntime {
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
            .map(|info| Summary::antigravity(scope, info.session))
            .map_err(|e| e.to_string())
    }

    pub(super) fn resume_antigravity(&self, key: &SessionKey) -> Result<Reply, String> {
        self.antigravity
            .resume_session(&key.scope.project, &key.id)
            .map(|(info, page)| {
                Reply::Resumed(
                    Summary::antigravity(&key.scope, info.session),
                    Box::new(page),
                )
            })
            .map_err(|e| e.to_string())
    }
}
