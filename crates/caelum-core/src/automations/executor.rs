//! Runs one unattended automation turn in a fresh managed checkout.
//!
//! Only the local Codex CLI is supported. The executor never falls back to a
//! different provider, the user's checkout or an unbounded process. Callers
//! must bound how many runs they start at once.

mod codex;
pub(super) mod process;
#[cfg(all(test, unix))]
mod tests;
pub(super) mod worktree;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use super::Policy;
use crate::executable;

const RUN_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const MAX_PROMPT_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct Outcome {
    pub result: Result<String, String>,
    pub checkout: Option<PathBuf>,
    pub session_id: Option<String>,
}

impl Outcome {
    pub(crate) fn failed(message: impl Into<String>) -> Self {
        Self {
            result: Err(message.into()),
            checkout: None,
            session_id: None,
        }
    }
}

/// Prepare the isolated checkout shared by local automation providers.
///
/// The returned directory is the project-equivalent path inside a new detached
/// worktree pinned to a verified commit. It is always outside every existing
/// checkout of the repository.
pub(super) fn prepare_checkout(
    project: &Path,
    run_id: &str,
    base_oid: Option<&str>,
    repository: Option<&str>,
    pull_request: Option<u64>,
) -> Result<PathBuf, String> {
    worktree::prepare(project, run_id, base_oid, repository, pull_request, None)
        .map(|prepared| prepared.cwd)
}

#[cfg(all(test, unix))]
pub(super) fn prepare_for_test(project: &Path, id: &str, root: PathBuf) -> Result<PathBuf, String> {
    worktree::prepare(project, id, None, None, None, Some(&[root])).map(|run| run.cwd)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute(
    project: &Path,
    run_id: &str,
    prompt: &str,
    policy: Policy,
    base_oid: Option<&str>,
    repository: Option<&str>,
    pull_request: Option<u64>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Outcome {
    execute_with_options(
        project,
        run_id,
        prompt,
        policy,
        base_oid,
        repository,
        pull_request,
        model,
        effort,
        None,
        RUN_TIMEOUT,
    )
}

#[cfg(test)]
fn execute_with(
    project: &Path,
    run_id: &str,
    prompt: &str,
    policy: Policy,
    base_oid: Option<&str>,
    codex: Option<&Path>,
    timeout: Duration,
) -> Outcome {
    execute_with_options(
        project, run_id, prompt, policy, base_oid, None, None, None, None, codex, timeout,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_with_options(
    project: &Path,
    run_id: &str,
    prompt: &str,
    policy: Policy,
    base_oid: Option<&str>,
    repository: Option<&str>,
    pull_request: Option<u64>,
    model: Option<&str>,
    effort: Option<&str>,
    codex: Option<&Path>,
    timeout: Duration,
) -> Outcome {
    if prompt.trim().is_empty() {
        return Outcome::failed("Automation prompt cannot be empty.");
    }
    if prompt.len() > MAX_PROMPT_BYTES {
        return Outcome::failed(format!(
            "Automation prompt must be at most {MAX_PROMPT_BYTES} bytes."
        ));
    }
    let executable = match codex {
        Some(path) if executable::executable(path) => path.to_path_buf(),
        Some(path) => {
            return Outcome::failed(format!(
                "Codex executable was not found at '{}'.",
                path.display()
            ))
        }
        None => match executable::find("codex") {
            Some(path) => path,
            None => {
                return Outcome::failed(
                    "Codex CLI was not found. Install Codex CLI and sign in before running automations.",
                )
            }
        },
    };
    let prepared =
        match worktree::prepare(project, run_id, base_oid, repository, pull_request, None) {
            Ok(prepared) => prepared,
            Err(error) => return Outcome::failed(error),
        };
    let checkout = prepared.cwd.clone();
    let output = match codex::run(
        &executable,
        &prepared.cwd,
        &prepared.root,
        prompt,
        policy,
        model,
        effort,
        &prepared.home,
        &prepared.tmp,
        timeout,
    ) {
        Ok(output) => output,
        Err(error) => {
            return Outcome {
                result: Err(error),
                checkout: Some(checkout),
                session_id: None,
            }
        }
    };
    let session_id = output.session_id.clone();
    if let Err(error) = worktree::verify_git_pointer(&prepared) {
        return Outcome {
            result: Err(error),
            checkout: Some(checkout),
            session_id,
        };
    }
    let result = if output.timed_out {
        Err(format!(
            "Codex automation timed out after {} seconds.",
            timeout.as_secs()
        ))
    } else if let Some(error) = output.error {
        Err(error)
    } else if output.session_id.is_none() {
        Err("Codex completed without returning a session ID.".into())
    } else {
        Ok(output
            .message
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| "Codex completed the automation turn.".into()))
    };
    let result = if matches!(policy, Policy::ReadOnly) {
        match worktree::verify_unchanged(&prepared) {
            Ok(()) => result,
            Err(error) => Err(error),
        }
    } else {
        result
    };

    Outcome {
        result,
        checkout: Some(checkout),
        session_id,
    }
}
