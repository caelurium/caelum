use std::path::{Path, PathBuf};

use super::super::{
    executor,
    model::{AutomationProvider, ExecutionTarget, Policy, Trigger},
    providers, source, vm,
};

pub(crate) struct Config {
    pub event_interval_ms: i64,
    pub run_deadline_ms: i64,
    pub max_global_runs: usize,
    pub max_definition_runs: usize,
    pub replay_limit: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            event_interval_ms: 60_000,
            run_deadline_ms: 2 * 60 * 60_000,
            max_global_runs: 4,
            max_definition_runs: 1,
            replay_limit: 1_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Occurrence {
    pub key: String,
    pub at_ms: i64,
    pub context: String,
    pub repository: Option<String>,
    pub pull_request: Option<u64>,
    pub base_oid: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct WorkerOutcome {
    pub result: Result<String, String>,
    pub checkout: Option<PathBuf>,
    pub session_id: Option<String>,
}

impl WorkerOutcome {
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            result: Err(error.into()),
            checkout: None,
            session_id: None,
        }
    }
}

pub(crate) trait Backend: Send + Sync + 'static {
    fn poll(
        &self,
        project: &Path,
        trigger: &Trigger,
        since_ms: i64,
    ) -> Result<Vec<Occurrence>, String>;

    #[allow(clippy::too_many_arguments)]
    fn execute(
        &self,
        project: &Path,
        run_id: &str,
        prompt: &str,
        policy: Policy,
        base_oid: Option<&str>,
        repository: Option<&str>,
        pull_request: Option<u64>,
        provider: AutomationProvider,
        model: Option<&str>,
        effort: Option<&str>,
        target: ExecutionTarget,
    ) -> WorkerOutcome;
}

pub(crate) struct NativeBackend;

impl Backend for NativeBackend {
    fn poll(
        &self,
        project: &Path,
        trigger: &Trigger,
        since_ms: i64,
    ) -> Result<Vec<Occurrence>, String> {
        source::poll(project, trigger, since_ms).map(|occurrences| {
            occurrences
                .into_iter()
                .map(|occurrence| Occurrence {
                    key: occurrence.key,
                    at_ms: occurrence.at_ms,
                    context: occurrence.context,
                    repository: occurrence.repository,
                    pull_request: occurrence.pull_request,
                    base_oid: occurrence.base_oid,
                })
                .collect()
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn execute(
        &self,
        project: &Path,
        run_id: &str,
        prompt: &str,
        policy: Policy,
        base_oid: Option<&str>,
        repository: Option<&str>,
        pull_request: Option<u64>,
        provider: AutomationProvider,
        model: Option<&str>,
        effort: Option<&str>,
        target: ExecutionTarget,
    ) -> WorkerOutcome {
        let outcome = match target {
            ExecutionTarget::FreshVm => vm::execute(
                project,
                run_id,
                prompt,
                policy,
                base_oid,
                repository,
                pull_request,
                provider,
                model,
                effort,
            ),
            ExecutionTarget::LocalWorktree => match provider {
                AutomationProvider::Codex => executor::execute(
                    project,
                    run_id,
                    prompt,
                    policy,
                    base_oid,
                    repository,
                    pull_request,
                    model,
                    effort,
                ),
                _ => providers::execute(
                    project,
                    run_id,
                    prompt,
                    policy,
                    base_oid,
                    repository,
                    pull_request,
                    provider,
                    model,
                    effort,
                ),
            },
        };
        WorkerOutcome {
            result: outcome.result,
            checkout: outcome.checkout,
            session_id: outcome.session_id,
        }
    }
}
