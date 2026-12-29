//! Fresh automation-owned Boat VMs and provider-native headless transports.
//!
//! Each run provisions a uniquely named, short-lived VM, pins a published
//! commit, executes once without interactive approvals, captures a bounded
//! diff and provider log, and deletes the VM on every exit path. Local files are
//! never used as the execution checkout.

mod antigravity;
pub(super) mod artifact;
mod codex;
mod install;
mod opencode;
mod provision;

#[cfg(test)]
mod tests;

use super::super::remote::native::AutomationSession;
use super::executor::Outcome;
use super::model::bounded;
use super::{AutomationProvider, Policy};
use std::{path::Path, time::Duration};

const RUN_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const MAX_PROMPT_BYTES: usize = 256 * 1024;
const MAX_DETAIL_BYTES: usize = 64 * 1024;

pub(super) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn reject_symlinks(session: &AutomationSession, root: &str) -> Result<(), String> {
    let script = format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\ngit -c core.hooksPath=/dev/null ls-files --stage -z\n",
        root = quote(root)
    );
    let output = session.exec(&script, Duration::from_secs(60), 8 * 1024 * 1024)?;
    if output.code != 0 {
        return Err("Could not inspect the automation checkout for symlinks.".into());
    }
    if let Some(entry) = output
        .stdout
        .split(|byte| *byte == 0)
        .find(|entry| entry.starts_with(b"120000 "))
    {
        let path = entry
            .splitn(2, |byte| *byte == b'\t')
            .nth(1)
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .unwrap_or_else(|| "unknown".to_owned());
        return Err(format!(
            "The automation checkout contains symlink `{path}`; refusing to follow it."
        ));
    }
    Ok(())
}

struct Turn {
    message: String,
    session_id: String,
}

struct Request<'a> {
    prompt: &'a str,
    policy: Policy,
    provider: AutomationProvider,
    model: Option<&'a str>,
    effort: Option<&'a str>,
}

struct Failure {
    message: String,
    session_id: Option<String>,
    root: Option<String>,
    summary: Option<Box<artifact::Summary>>,
    cleanup: Option<String>,
}

const CLEANUP_FAILED: &str = "The fresh VM was not cleaned up: ";
const ALSO_CLEANUP_FAILED: &str = "The fresh VM was also not cleaned up: ";

// Only a failed deletion puts this heading before the artifact and provider text.
pub(super) fn cleanup_diagnostic(result: &Result<String, String>) -> Option<&str> {
    let heading = result.as_ref().err()?.lines().next()?;
    (heading.starts_with(CLEANUP_FAILED) || heading.starts_with(ALSO_CLEANUP_FAILED))
        .then_some(heading)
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
    provider: AutomationProvider,
    model: Option<&str>,
    effort: Option<&str>,
) -> Outcome {
    if prompt.trim().is_empty() {
        return Outcome::failed("Automation prompt cannot be empty.");
    }
    if prompt.len() > MAX_PROMPT_BYTES {
        return Outcome::failed(format!(
            "Automation prompt must be at most {MAX_PROMPT_BYTES} bytes."
        ));
    }
    if prompt.contains('\0') {
        return Outcome::failed("Automation prompt cannot contain NUL bytes.");
    }
    let artifact = match artifact::Artifact::begin(run_id) {
        Ok(artifact) => artifact,
        Err(error) => {
            return Outcome::failed(format!(
                "Could not prepare a durable local run artifact: {error}"
            ))
        }
    };

    execute_with(
        artifact,
        run_id,
        prompt,
        policy,
        provider,
        model,
        effort,
        |request, artifact| {
            run(
                project,
                base_oid,
                repository,
                pull_request,
                request,
                artifact,
            )
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_with(
    artifact: artifact::Artifact,
    run_id: &str,
    prompt: &str,
    policy: Policy,
    provider: AutomationProvider,
    model: Option<&str>,
    effort: Option<&str>,
    run: impl FnOnce(Request<'_>, &artifact::Artifact) -> Result<(Turn, artifact::Summary), Failure>,
) -> Outcome {
    let selection = if matches!(provider, AutomationProvider::OpenCode) {
        super::providers::opencode::check_model(model, effort)
    } else {
        Ok(())
    };
    let result = match selection {
        Ok(()) => run(
            Request {
                prompt,
                policy,
                provider,
                model,
                effort,
            },
            &artifact,
        ),
        Err(message) => Err(setup(message)),
    };
    save_outcome(&artifact, run_id, provider, prompt, result)
}

fn save_outcome(
    artifact: &artifact::Artifact,
    run_id: &str,
    provider: AutomationProvider,
    prompt: &str,
    result: Result<(Turn, artifact::Summary), Failure>,
) -> Outcome {
    let mut result = match result {
        Ok((turn, summary)) if matches!(summary.patch, artifact::Patch::Unavailable(_)) => {
            Err(Failure {
                message: turn.message,
                session_id: Some(turn.session_id),
                root: None,
                summary: Some(Box::new(summary)),
                cleanup: None,
            })
        }
        other => other,
    };
    // Keep recovery guidance ahead of provider prose, even on a combined failure.
    if let Err(failure) = &mut result {
        if let Some(artifact::Patch::Unavailable(reason)) =
            failure.summary.as_ref().map(|s| &s.patch)
        {
            failure.message.insert_str(0, &format!("{reason}\n\n"));
        }
    }
    let (status, message, session_id, root, summary) = match &result {
        Ok((turn, summary)) => (
            "succeeded",
            turn.message.trim(),
            Some(turn.session_id.as_str()),
            None,
            Some(summary),
        ),
        Err(failure) => (
            "failed",
            failure.message.as_str(),
            failure.session_id.as_deref(),
            failure.root.as_deref(),
            failure.summary.as_deref(),
        ),
    };
    let saved = artifact::write_session(
        artifact,
        &artifact::Session {
            run_id,
            provider,
            prompt,
            status,
            message,
            cleanup: result
                .as_ref()
                .err()
                .and_then(|failure| failure.cleanup.as_deref()),
            session_id,
            root,
            summary,
        },
    );

    match result {
        Ok((turn, summary)) => {
            let mut detail = bounded(turn.message.trim(), MAX_DETAIL_BYTES);
            if detail.is_empty() {
                detail.push_str("The automation provider completed without a response.");
            }
            detail.push_str(&format!(
                "\n\nFresh VM · {} · {}\nArtifact: {}\nProvider session: {} (deleted with the VM)",
                provider.as_str(),
                summary.detail,
                artifact.directory.display(),
                turn.session_id,
            ));
            if let Err(error) = saved {
                detail.push_str(&format!(
                    "\n\nThe local session artifact was not saved: {error}"
                ));
            }
            Outcome {
                result: Ok(detail),
                checkout: None,
                session_id: Some(turn.session_id),
            }
        }
        Err(failure) => {
            let mut detail = String::new();
            if let Some(cleanup) = failure.cleanup {
                detail.push_str(&cleanup);
                detail.push_str("\n\n");
            }
            detail.push_str(&format!(
                "Fresh VM automation failed. Saved local artifact: {}\n\n",
                artifact.directory.display()
            ));
            detail.push_str(failure.message.trim());
            if let Some(summary) = &failure.summary {
                detail.push_str(&format!("\n\n{}", summary.detail));
            }
            if let Err(error) = saved {
                detail.push_str(&format!(
                    "\n\nThe local session artifact was not saved: {error}"
                ));
            }
            Outcome {
                result: Err(detail),
                checkout: None,
                session_id: failure.session_id,
            }
        }
    }
}

fn run(
    project: &Path,
    base_oid: Option<&str>,
    repository: Option<&str>,
    pull_request: Option<u64>,
    request: Request<'_>,
    artifact: &artifact::Artifact,
) -> Result<(Turn, artifact::Summary), Failure> {
    let Request {
        prompt,
        policy,
        provider,
        model,
        effort,
    } = request;
    let mut checkout =
        provision::Checkout::new(project, base_oid, repository, pull_request).map_err(setup)?;
    let mut vm = provision::Vm::create(&mut checkout).map_err(setup)?;
    let (session, root) = match vm.open(&checkout, &artifact.transcript()) {
        Ok(opened) => opened,
        Err(error) => return Err(setup_failure(error, vm.cleanup())),
    };
    let turn = match provider {
        AutomationProvider::Codex => {
            codex::execute(session, &root, prompt, policy, model, effort, RUN_TIMEOUT)
        }
        AutomationProvider::OpenCode => {
            opencode::execute(session, &root, prompt, policy, model, effort, RUN_TIMEOUT)
        }
        AutomationProvider::Antigravity => {
            antigravity::execute(session, &root, prompt, policy, model, effort, RUN_TIMEOUT)
        }
    };
    let (verified, captured) = artifact::inspect(session, &root, &checkout.pin, artifact, policy);
    finish(turn, verified, captured, root, || vm.cleanup())
}

fn finish(
    turn: Result<Turn, String>,
    verified: Result<(), String>,
    captured: Result<artifact::Summary, String>,
    root: String,
    cleanup: impl FnOnce() -> Result<(), String>,
) -> Result<(Turn, artifact::Summary), Failure> {
    let (turn, captured, cleanup) = match (turn, captured, cleanup()) {
        (Ok(turn), Ok(summary), Ok(())) if verified.is_ok() => {
            return Ok((turn, summary));
        }
        failure => failure,
    };
    // Keep failures ahead of potentially long provider output and diff statistics
    // so the bounded Inbox detail retains both the reason and cleanup diagnostics.
    let mut messages = Vec::new();
    messages.extend(verified.err());
    let summary = match captured {
        Ok(summary) => Some(Box::new(summary)),
        Err(error) => {
            messages.push(format!("The local artifact could not be saved: {error}"));
            None
        }
    };
    let cleanup = cleanup.err().map(|error| {
        let prefix = if messages.is_empty() && turn.is_ok() {
            CLEANUP_FAILED
        } else {
            ALSO_CLEANUP_FAILED
        };
        format!("{prefix}{}.", bounded(&error, 4096))
    });
    let session_id = match turn {
        Ok(turn) => {
            messages.push(format!("Provider response: {}", turn.message.trim()));
            Some(turn.session_id)
        }
        Err(error) => {
            messages.push(error);
            None
        }
    };
    Err(Failure {
        message: messages.join("\n\n"),
        session_id,
        root: Some(root),
        summary,
        cleanup,
    })
}

fn setup(message: impl Into<String>) -> Failure {
    Failure {
        message: message.into(),
        session_id: None,
        root: None,
        summary: None,
        cleanup: None,
    }
}

fn setup_failure(error: String, cleanup: Result<(), String>) -> Failure {
    Failure {
        cleanup: cleanup
            .err()
            .map(|reason| format!("{ALSO_CLEANUP_FAILED}{}.", bounded(&reason, 4096))),
        ..setup(error)
    }
}
