use crate::application::{Command, Provider, Task};

/// Commands owned by this exact VM checkout.
pub(super) fn admitted(command: &Command, root: &str, runner: bool) -> bool {
    if runner {
        if let Command::Swarm(op) = command {
            return swarm(op, root);
        }
        if let Command::SwarmAssignment(k, _, role, ..) = command {
            return super::runner::paths::assigned(root, k) == Some(*role);
        }
        if let Some(path) = runner_owner(command) {
            return path == root || super::runner::paths::worker_suffix(root, path).is_some();
        }
        if !matches!(command, Command::Open(_) | Command::Task(_)) {
            return false;
        }
    }
    let project = match command {
        Command::Open(path) => path,
        Command::List(s)
        | Command::ListArchived(s)
        | Command::Choices(s)
        | Command::Start(s, _)
            if s.provider == Provider::Codex =>
        {
            &s.project
        }
        Command::Rename(k, _)
        | Command::RegenerateTitle(k)
        | Command::Rewind { key: k, .. }
        | Command::Archive(k, _)
        | Command::DeleteSession(k)
        | Command::Details(k)
        | Command::Fork(k, _)
        | Command::EditBranch(k, ..)
        | Command::Resume(k)
        | Command::History(k, _)
        | Command::CodexControlHistory(k, _)
        | Command::Send(k, ..)
        | Command::SideTurn(k, ..)
        | Command::Cancel(k)
            if k.scope.provider == Provider::Codex =>
        {
            &k.scope.project
        }
        Command::Export(k, ..) if k.scope.provider == Provider::Codex => &k.scope.project,
        Command::Approve(p, _) if p.provider == Provider::Codex.as_str() => &p.project_path,
        Command::Answer(p, _) if p.provider == Provider::Codex.as_str() => &p.project_path,
        Command::Task(Task::Image { project, source })
            if !source.starts_with("opencode-media:") =>
        {
            project
        }
        Command::Task(
            t @ (Task::EncodeImage { .. }
            | Task::Completions { .. }
            | Task::Templates { .. }
            | Task::Directory { .. }
            | Task::File { .. }
            | Task::Search { .. }
            | Task::Git { .. }
            | Task::Diff { .. }
            | Task::Discover { .. }
            | Task::Details { .. }
            | Task::ReviewCache { .. }
            | Task::ReviewFiles { .. }
            | Task::Feedback { .. }
            | Task::AttachPullRequest { .. }
            | Task::HydratePaste { .. }
            | Task::Merge { .. }
            | Task::SetAutoMerge { .. }
            | Task::UpdateBranch { .. }
            | Task::WriteReview { .. }
            | Task::CheckLogs { .. }
            | Task::Worktrees { .. }),
        ) => t.project(),
        _ => return false,
    };
    project == root
}

fn runner_owner(command: &Command) -> Option<&str> {
    match command {
        Command::List(s)
        | Command::ListArchived(s)
        | Command::Choices(s)
        | Command::Start(s, _)
        | Command::Commands(s)
            if s.provider == Provider::OpenCode =>
        {
            Some(&s.project)
        }
        Command::Inbox(k)
        | Command::RemoveQueued(k, _)
        | Command::Enqueue(k, ..)
        | Command::Send(k, ..)
        | Command::Shells(k)
        | Command::Resume(k)
        | Command::History(k, _)
        | Command::Details(k)
        | Command::Rename(k, _)
        | Command::RegenerateTitle(k)
        | Command::Cancel(k)
            if k.scope.provider == Provider::OpenCode =>
        {
            Some(&k.scope.project)
        }
        Command::Approve(p, _) if p.provider == "opencode" => Some(&p.project_path),
        Command::Answer(p, _) if p.provider == "opencode" => Some(&p.project_path),
        Command::Open(path) => Some(path),
        Command::Task(
            t @ (Task::Directory { .. }
            | Task::File { .. }
            | Task::Git { .. }
            | Task::Diff { .. }
            | Task::Search { .. }
            | Task::Completions { .. }
            | Task::Worktrees { .. }),
        ) => Some(t.project()),
        _ => None,
    }
}

fn swarm(op: &crate::application::swarm::Operation, root: &str) -> bool {
    use super::runner::paths;
    use crate::application::{
        swarm::{Operation, MAX_WORKERS},
        SessionKey,
    };
    let owns = |k: &SessionKey| k.scope.project == root && k.scope.provider == Provider::OpenCode;
    match op {
        Operation::DeliverQuestions {
            child,
            attempt,
            revision,
            text,
            ..
        } => {
            paths::assigned(root, child) == Some(crate::application::swarm::Role::Explore)
                && *attempt > 0
                && *revision > 0
                && !text.is_empty()
                && text.len() <= 16 * 1024
        }
        Operation::InspectMail {
            child,
            role,
            message,
            ..
        } => {
            if paths::assigned(root, child) != Some(*role) {
                return false;
            }
            if let Some((attempt, rev)) = message
                .strip_prefix(&format!("msg_{}_mail", child.id))
                .and_then(|v| v.split_once('v'))
            {
                return *role == crate::application::swarm::Role::Explore
                    && attempt.parse::<u32>().is_ok_and(|n| n > 0)
                    && rev.parse::<u64>().is_ok_and(|n| n > 0);
            }
            let Some((run, _)) =
                paths::worker_suffix(root, &child.scope.project).and_then(|s| s.split_once('/'))
            else {
                return false;
            };
            message
                .strip_prefix(&format!("msg_swarm{run}h"))
                .and_then(|v| v.split_once('w'))
                .is_some_and(|(f, t)| {
                    f.parse::<usize>().is_ok_and(|n| n < MAX_WORKERS)
                        && child.id == format!("ses_swarm{run}w{t}")
                })
        }
        Operation::Evidence {
            child,
            role,
            prompt,
            ..
        } => {
            paths::assigned(root, child) == Some(*role)
                && !prompt.is_empty()
                && prompt.len() <= 16 * 1024
        }
        Operation::Notebook {
            child,
            text,
            attempt,
            revision,
            ..
        } => {
            paths::assigned(root, child) == Some(crate::application::swarm::Role::Explore)
                && *attempt > 0
                && *revision > 0
                && !text.is_empty()
                && text.len() <= 16 * 1024
        }
        Operation::GroupReport { child, prompt, .. } => {
            paths::assigned(root, child) == Some(crate::application::swarm::Role::Explore)
                && !prompt.is_empty()
                && prompt.len() <= 192 * 1024
        }
        Operation::Verify {
            project,
            run,
            setup,
            index,
            base,
        } => {
            project == root
                && paths::valid_run(run)
                && setup.validate("verify").is_ok()
                && *index < setup.pool.len()
                && matches!(base.len(), 40 | 64)
                && base.bytes().all(|b| b.is_ascii_hexdigit())
        }
        Operation::Handoff {
            child,
            parent,
            role,
            message,
            text,
            ..
        } => {
            let Some(s) = paths::worker_suffix(root, &child.scope.project) else {
                return false;
            };
            let Some((run, _)) = s.split_once('/') else {
                return false;
            };
            let Some((from, to)) = message
                .strip_prefix(&format!("msg_swarm{run}h"))
                .and_then(|v| v.split_once('w'))
                .and_then(|(f, t)| Some((f.parse::<usize>().ok()?, t.parse::<usize>().ok()?)))
            else {
                return false;
            };
            parent == &format!("ses_pool{run}")
                && from < MAX_WORKERS
                && to < MAX_WORKERS
                && from != to
                && child.id == format!("ses_swarm{run}w{to}")
                && paths::assigned(root, child) == Some(*role)
                && text.len() <= 8192
                && !text.is_empty()
        }
        Operation::Plan { lead, id, .. } => owns(lead) && paths::valid_run(id),
        Operation::Reconnect {
            lead, child, role, ..
        } => owns(lead) && paths::assigned(root, child) == Some(*role),
        Operation::Create {
            lead,
            id,
            slot,
            reader,
            ..
        } => {
            owns(lead)
                && paths::valid_run(id)
                && *slot < MAX_WORKERS
                && reader.as_ref().is_none_or(|p| {
                    paths::worker_suffix(root, p) == Some(format!("{id}/explore").as_str())
                })
        }
        Operation::Confirm { lead, .. } => owns(lead),
        Operation::Review {
            project, writers, ..
        } => {
            project == root
                && writers.iter().all(|(slot, path, branch)| {
                    *slot < MAX_WORKERS
                        && paths::worker_suffix(root, path).is_some_and(|s| {
                            branch.strip_prefix("swarm/") == Some(s)
                                && s.ends_with(&format!("/worker-{:02}", slot + 1))
                        })
                })
        }
    }
}
