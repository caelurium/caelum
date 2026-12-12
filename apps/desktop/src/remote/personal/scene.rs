use crate::{Workspace, live::live_mut, panels::Screen, settings::Page};
use caelum_core::{
    application::Provider,
    remote::{Connection, SshMachine},
};

pub(crate) fn scene(s: &mut Workspace, name: &str) {
    if matches!(name, "ssh-project" | "ssh-worktree" | "ssh-overview") {
        if name == "ssh-overview" {
            crate::evaluation::scene(s, "conversation-overview");
        }
        let l = live_mut(s);
        let machine = l
            .app
            .save_ssh_machine(None, "build-box", "dev@build-box.local", None)
            .unwrap();
        if name == "ssh-overview" {
            l.app.remote.saved.checkouts.remove("build-01");
            super::super::ssh_stats::scene(l, &machine);
            return;
        }
        let path = l.app.projects[0].path.clone();
        l.app.sessions[0].remote_id = Some("local-thread".into());
        if name == "ssh-worktree" {
            super::super::ssh_stats::scene(l, &machine);
            let id = l
                .app
                .register_ssh_target(&machine, "/srv/caelum", Provider::Codex, &path)
                .unwrap();
            let project = caelum_core::remote::native::project_key(&id);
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
            super::super::native::open_ssh_checkout(
                l,
                &id,
                Provider::Codex,
                caelum_core::remote::native::SessionIntent::New,
            );
            let index = l.app.selected.unwrap();
            l.app.sessions[index].title = "Check the desktop build".into();
            l.app.sessions[index].draft = "Run the workspace checks on this machine.".into();
            l.drafts[index].replace_text(&l.app.sessions[index].draft);
        }
        s.inspector.set_open(false);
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
