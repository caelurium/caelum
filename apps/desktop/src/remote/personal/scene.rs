use crate::{Workspace, live::live_mut, panels::Screen, settings::Page};
use caelum_core::{
    application::Provider,
    remote::{Connection, SshMachine},
};

pub(crate) fn scene(s: &mut Workspace, name: &str) {
    if matches!(
        name,
        "ssh-project"
            | "ssh-sidebar"
            | "ssh-worktree"
            | "ssh-branches"
            | "ssh-opencode-v1"
            | "ssh-archive"
            | "ssh-delete"
    ) {
        let l = live_mut(s);
        let machine = l
            .app
            .save_ssh_machine(None, "build-box", "dev@build-box.local", None)
            .unwrap();
        let path = l.app.projects[0].path.clone();
        l.app.sessions[0].remote_id = Some("local-thread".into());
        s.inspector.set_open(false);
        if name == "ssh-sidebar" {
            let l = live_mut(s);
            for (root, branch, title) in [
                ("/srv/caelum", "main", "Check the desktop build"),
                ("/work/navigation", "fix/tabs", "Restore the selected tab"),
                ("/work/search", "feat/search", "Search archived sessions"),
            ] {
                let id = l
                    .app
                    .register_ssh_checkout(&machine, root, Provider::Codex)
                    .unwrap();
                l.app.record_ssh_branch(&id, Some(branch)).unwrap();
                let index = l
                    .app
                    .new_background_session(caelum_core::application::Scope {
                        project: caelum_core::remote::native::project_key(&id),
                        provider: Provider::Codex,
                    });
                l.app.sessions[index].title = title.into();
                l.app.sessions[index].last_activity =
                    Some(l.feed.displayed_at() - index as u64 * 60_000);
            }
            l.sync_editors();
            return;
        }
        let provider = match name {
            "ssh-opencode-v1" | "ssh-archive" | "ssh-delete" => Provider::OpenCode,
            "ssh-worktree" | "ssh-branches" => Provider::Codex,
            _ => return,
        };
        let l = live_mut(s);
        let id = l
            .app
            .register_ssh_target(&machine, "/srv/caelum", provider, &path)
            .unwrap();
        super::super::native::open_ssh_checkout(
            l,
            &id,
            provider,
            caelum_core::remote::native::SessionIntent::New,
        );
        let index = l.app.selected.unwrap();
        let scope = l.app.sessions[index].scope.clone();
        if matches!(name, "ssh-archive" | "ssh-delete") {
            use caelum_core::application::{Command, Event, Reply};
            l.app.sessions[index].remote_id = Some("build-thread".into());
            l.app.sessions[index].title = "Check the desktop build".into();
            l.app.select(0);
            l.archive(index, true);
            let (request, _) = l.app.commands().into_iter().find(
                |(_, command)| matches!(command, Command::Archive(key, true) if key.scope == scope),
            ).unwrap();
            l.apply(Event::Completed(request, Ok(Reply::Done)));
            if name == "ssh-delete" {
                l.app.dismiss_archive(index);
                l.panels.archived = true;
                l.request_delete_session(index);
            }
        } else if provider == Provider::OpenCode {
            l.app.choices.insert(
                scope.clone(),
                caelum_protocol::ProviderChoices {
                    models: vec![],
                    agents: vec![],
                    subagents: vec![],
                    default_model: None,
                },
            );
            l.app.notices.insert(
                scope,
                "Upgrade OpenCode to v2 on dev@build-box.local.".into(),
            );
        } else {
            super::super::ssh_stats::scene(l, &machine);
            let project = scope.project;
            let checkout = l.app.services.checkouts.entry(project.clone()).or_default();
            checkout.worktrees = Some(caelum_protocol::GitWorktrees {
                project: caelum_protocol::ProjectInfo {
                    name: "caelum".into(),
                    path: project.clone(),
                },
                storage_directory: "/home/dev/.caelum/worktrees/ssh-23c7fa88".into(),
                branches: vec!["main".into(), "fix/navigation".into()],
                default_base: "main".into(),
                suggested_branch: None,
                worktrees: vec![],
            });
            checkout
                .ssh_worktrees
                .insert("main".into(), "/srv/caelum".into());
            if name == "ssh-branches" {
                let branches = &mut checkout.worktrees.as_mut().unwrap().branches;
                branches.extend((1..=120).map(|i| format!("work/session-{i}")));
                branches.extend(
                    [
                        "feat/sidebar-search",
                        "fix/sidebar-focus",
                        "fix/sidebar-scroll",
                    ]
                    .map(String::from),
                );
                checkout.ssh_worktrees.insert(
                    "feat/sidebar-search".into(),
                    "/srv/worktrees/sidebar-search".into(),
                );
            }
            l.app.sessions[index].title = "Check the desktop build".into();
            l.app.sessions[index].draft = "Run the workspace checks on this machine.".into();
            l.drafts[index].replace_text(&l.app.sessions[index].draft);
        }
        return;
    }
    let first = {
        let l = live_mut(s);
        l.app.projects.clear();
        l.app.remote.inventory = None;
        l.app.remote.connection = Connection::SignedOut;
        let first = "11111111-1111-4111-8111-111111111111".to_owned();
        let second = "22222222-2222-4222-8222-222222222222".to_owned();
        l.app.remote.saved.ssh_machines.insert(
            first.clone(),
            SshMachine {
                name: "build-box".into(),
                destination: "dev@build-box.local".into(),
                port: Some(2222),
            },
        );
        l.app.remote.saved.ssh_machines.insert(
            second.clone(),
            SshMachine {
                name: "laptop".into(),
                destination: "work-laptop".into(),
                port: None,
            },
        );
        l.app
            .register_ssh_checkout(&first, "/srv/caelum", Provider::Codex)
            .expect("fixture SSH checkout");
        l.app
            .register_ssh_checkout(&second, "/home/dev/webshop", Provider::OpenCode)
            .expect("fixture SSH checkout");
        l.panels.settings_page = Page::Remote;
        first
    };
    if name == "ssh-checkout-picker" {
        crate::home::open(s);
        super::open_machine(s, &first);
        return;
    }
    crate::panels::show(s, Screen::Settings);
    match name {
        "ssh-machine-form" => {
            super::start_add(s);
        }
        "ssh-folders" => {
            super::select(s, &first);
            super::browse::scene(live_mut(s), &first);
        }
        "ssh-machine-detail" => {
            super::select(s, &first);
            super::super::ssh_stats::scene(live_mut(s), &first);
        }
        "ssh-machine-forget" => {
            super::select(s, &first);
            super::start_forget(s, &first);
        }
        _ => {}
    }
}
