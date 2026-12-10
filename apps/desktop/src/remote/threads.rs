use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{application::Provider, remote::VmProvider};
use rune::El;
use rune_kit::{ButtonVariant, Kit};

pub(super) fn button(id: &str, k: &Kit) -> El {
    let id = id.to_owned();
    ui::Button::new("Conversations")
        .variant(ButtonVariant::GhostMuted)
        .on_press_tx(move |s, tx| crate::commands::sessions::open_machine(s, id.clone(), tx))
        .build(k)
        .key("vm-threads")
}

pub(crate) fn start(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    if !l.app.remote.saved.checkouts.contains_key(id) {
        return;
    }
    let current_vm = match l.panels.screen {
        Screen::Home => None,
        Screen::Remote => l.app.remote.saved.selected.as_deref(),
        _ => super::native::selected(l),
    };
    if crate::palette::destinations::shown(l) && current_vm != Some(id) {
        let source = &l.app.remote.saved.checkouts[id].source.project;
        let project = super::launch_source_for(l, source).to_owned();
        l.app.check_vm_destination(id, project);
    }
    super::checkout::session(s, id, caelum_core::remote::native::SessionIntent::New);
}

/// The normal titlebar/shortcut entry: a displayed native thread starts another native
/// editor with its own provider, while a remote-only Boat thread starts another Boat thread
/// with its true provider. A picker/launcher choice does not come through here.
pub(crate) fn start_displayed(s: &mut Workspace, id: &str) {
    let provider =
        live(s)
            .app
            .remote
            .saved
            .checkouts
            .get(id)
            .map(|checkout| match checkout.thread.provider {
                VmProvider::Codex => Some(Provider::Codex),
                VmProvider::OpenCode if checkout.opencode_runner => Some(Provider::OpenCode),
                _ => None,
            });
    match provider {
        Some(Some(provider)) => {
            super::checkout::session_for(
                s,
                id,
                caelum_core::remote::native::SessionIntent::New,
                Some(provider),
            );
        }
        Some(None) => {
            new_boat_conversation(s, id);
        }
        None => {}
    }
}

pub(crate) fn new_boat_conversation(s: &mut Workspace, id: &str) -> bool {
    use caelum_core::remote::VmProvider;
    let l = live_mut(s);
    let Some(c) = l.app.remote.saved.checkouts.get(id) else {
        return false;
    };
    let current = c.thread.provider;
    let provider = if VmProvider::CHOICES.contains(&current) {
        current
    } else {
        VmProvider::Pi
    };
    if !l.app.new_vm_session(id, provider) {
        return false;
    }
    super::checkout::enter(s);
    true
}
