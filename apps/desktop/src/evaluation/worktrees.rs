//! Worktree and cleanup fixtures shared by sidebar and manager scenes.
use caelum_core::application::{Command, Event, Provider, Reply, Task, TaskReply};

pub(super) fn destinations(l: &mut crate::live::Live) {
    for name in ["singularity", "developer-tools", "website"] {
        l.app.projects.push(caelum_protocol::ProjectInfo {
            path: format!("/projects/{name}"),
            name: name.into(),
        });
    }
    let host = l
        .app
        .save_ssh_machine(None, "build-box", "dev@build-box.local", None)
        .unwrap();
    let checkout = l
        .app
        .register_ssh_checkout(&host, "/srv/caelum", Provider::Codex)
        .unwrap();
    l.app
        .services
        .checkouts
        .entry(caelum_core::remote::native::project_key(&checkout))
        .or_default()
        .ssh_worktrees
        .insert("feat/desktop".into(), "/srv/caelum".into());
}

pub(super) fn seed(live: &mut crate::live::Live, listing: caelum_protocol::GitWorktrees) {
    live.app.task(Task::Worktrees {
        project: listing.project.path.clone(),
        directory: String::new(),
    });
    for (id, command) in live.app.commands() {
        if matches!(command, Command::Task(Task::Worktrees { .. })) {
            live.apply(Event::Completed(
                id,
                Ok(Reply::Task(TaskReply::Worktrees(Some(listing.clone())))),
            ));
        } else if matches!(command, Command::Task(_)) {
            live.app
                .apply(Event::Completed(id, Ok(Reply::Task(TaskReply::Done))));
        }
    }
}

pub(super) fn seed_lifecycle(
    live: &mut crate::live::Live,
    project: &str,
    trees: &[(&str, &str, u64, &[caelum_protocol::WorktreeLifecycleFlag])],
) {
    let snapshot = caelum_protocol::WorktreeLifecycleSnapshot {
        project: project.into(),
        worktrees: trees
            .iter()
            .map(
                |(path, branch, number, flags)| caelum_protocol::WorktreeLifecycle {
                    path: (*path).into(),
                    branch: Some((*branch).into()),
                    head_oid: "0123456789abcdef0123456789abcdef01234567".into(),
                    pr_number: Some(*number),
                    flags: flags.to_vec(),
                },
            )
            .collect(),
    };
    live.app.refresh_worktree_lifecycle(project);
    loop {
        let task = live.app.commands().into_iter().find_map(|(id, command)| {
            matches!(command, Command::Task(Task::WorktreeLifecycle { .. })).then_some(id)
        });
        let Some(id) = task else {
            break;
        };
        live.app.apply(Event::Completed(
            id,
            Ok(Reply::Task(TaskReply::WorktreeLifecycle(snapshot.clone()))),
        ));
    }
}
