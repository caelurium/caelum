use crate::{Workspace, live::live_mut, panels::Screen, settings::Page};
use caelum_core::{
    application::Provider,
    remote::{Connection, SshMachine},
};

pub(crate) fn scene(s: &mut Workspace, name: &str) {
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
        "ssh-machine-detail" => super::select(s, &first),
        "ssh-machine-forget" => {
            super::select(s, &first);
            super::start_forget(s, &first);
        }
        _ => {}
    }
}
