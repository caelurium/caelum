use std::path::Path;

pub(crate) use super::super::{executor::Outcome as WorkerOutcome, source::Occurrence};
use super::super::{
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
        source::poll(project, trigger, since_ms)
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
        match target {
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
            ExecutionTarget::LocalWorktree => providers::execute(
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
        }
    }
}
