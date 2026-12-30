use crate::{
    application::{Command, Provider, Task},
    remote::Host,
};

/// Commands owned by this exact remote checkout.
pub(super) fn admitted(command: &Command, root: &str, runner: bool, host: Host) -> bool {
    if let Command::Task(
        Task::VmChatGptLoginStart { project } | Task::VmChatGptLoginPoll { project, .. },
    ) = command
    {
        return host == Host::Boat && runner && project == root;
    }
    if let Command::Task(
        Task::SwitchBranch { project, .. } | Task::CreateWorktree { project, .. },
    ) = command
    {
        return host == Host::Ssh && project == root;
    }
    if runner {
        if let Some(path) = runner_owner(command) {
            return path == root;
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
        | Command::Commands(s)
        | Command::Skills(s)
        | Command::Start(s, _)
            if s.provider == Provider::Codex =>
        {
            &s.project
        }
        Command::Rename(k, _)
        | Command::RegenerateTitle(k)
        | Command::SessionFocus(k, ..)
        | Command::Rewind { key: k, .. }
        | Command::Archive(k, _)
        | Command::DeleteSession(k)
        | Command::Details(k)
        | Command::BranchDetails(k)
        | Command::Fork(k, _)
        | Command::EditBranch(k, ..)
        | Command::Resume(k)
        | Command::History(k, _)
        | Command::CodexControlHistory(k, _)
        | Command::RunCodexCommand(k, _)
        | Command::Send(k, ..)
        | Command::Steer(k, ..)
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
            if runner || !source.starts_with("opencode-media:") =>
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
        Command::VerifyOpenCodeMove { from, destination }
            if from.scope.provider == Provider::OpenCode && from.scope.project == *destination =>
        {
            Some(destination)
        }
        Command::List(s)
        | Command::ListArchived(s)
        | Command::Choices(s)
        | Command::SetSubagentModel { scope: s, .. }
        | Command::SetOrchestratorPreset { scope: s, .. }
        | Command::Start(s, _)
        | Command::Commands(s)
        | Command::Skills(s)
            if s.provider == Provider::OpenCode =>
        {
            Some(&s.project)
        }
        Command::Inbox(k)
        | Command::RemoveQueued(k, _)
        | Command::Enqueue(k, ..)
        | Command::Steer(k, ..)
        | Command::Send(k, ..)
        | Command::RunOpenCodeCommand(k, ..)
        | Command::Generate(k, _)
        | Command::CheckpointFiles(k, ..)
        | Command::Export(k, ..)
        | Command::Rewind { key: k, .. }
        | Command::Fork(k, _)
        | Command::EditBranch(k, ..)
        | Command::Shells(k)
        | Command::BackgroundTasks(k)
        | Command::Attach(k)
        | Command::Resume(k)
        | Command::History(k, _)
        | Command::Details(k)
        | Command::BranchDetails(k)
        | Command::Archive(k, _)
        | Command::DeleteSession(k)
        | Command::Rename(k, _)
        | Command::RegenerateTitle(k)
        | Command::SessionFocus(k, ..)
        | Command::Cancel(k)
            if k.scope.provider == Provider::OpenCode =>
        {
            Some(&k.scope.project)
        }
        Command::Approve(p, _) if p.provider == "opencode" => Some(&p.project_path),
        Command::Answer(p, _) if p.provider == "opencode" => Some(&p.project_path),
        Command::Task(Task::Shell { project, .. }) => Some(project),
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
