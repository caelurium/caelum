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
    if crate::palette::destinations::shown(l)
        && current_vm != Some(id)
        && l.app.remote.saved.checkouts[id].ssh_machine_id().is_none()
    {
        let source = &l.app.remote.saved.checkouts[id].source.project;
        let project = super::launch_source_for(l, source).to_owned();
        l.app.check_vm_destination(id, project);
    }
    super::checkout::session(s, id, caelum_core::remote::native::SessionIntent::New);
}

enum NewThread {
    KeepDraft,
    Native(Provider),
    Boat,
    Picker,
}

/// The titlebar and shortcut keep the displayed Boat draft, or start another
/// conversation on the displayed provider when the current one is established.
pub(crate) fn start_displayed(s: &mut Workspace, id: &str) {
    let l = live(s);
    let Some(checkout) = l.app.remote.saved.checkouts.get(id) else {
        return crate::palette::destinations::open(live_mut(s));
    };
    let thread = &checkout.thread;
    let native = l.app.can_open_vm_session(id);
    let boat = l.app.can_start_vm_session(id);
    let action = match thread.provider {
        VmProvider::Codex | VmProvider::Pi if boat && thread.is_unsent() && !thread.is_blank() => {
            NewThread::KeepDraft
        }
        VmProvider::Codex if native => NewThread::Native(Provider::Codex),
        VmProvider::Codex | VmProvider::Pi if boat => NewThread::Boat,
        VmProvider::OpenCode if checkout.opencode_runner && native => {
            NewThread::Native(Provider::OpenCode)
        }
        _ => NewThread::Picker,
    };
    match action {
        NewThread::KeepDraft => super::conversation::focus(live_mut(s)),
        NewThread::Native(provider) => super::checkout::session_for(
            s,
            id,
            caelum_core::remote::native::SessionIntent::New,
            Some(provider),
        ),
        NewThread::Boat => {
            if !new_boat_conversation(s, id) {
                crate::palette::destinations::open(live_mut(s));
            }
        }
        NewThread::Picker => crate::palette::destinations::open(live_mut(s)),
    }
}

pub(crate) fn new_boat_conversation(s: &mut Workspace, id: &str) -> bool {
    use caelum_core::remote::VmProvider;
    let l = live_mut(s);
    let Some(c) = l.app.remote.saved.checkouts.get(id) else {
        return false;
    };
    if c.ssh_machine_id().is_some() {
        return false;
    }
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
