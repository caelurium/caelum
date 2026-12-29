//! The same checkout controls serve Settings and the project/composer picker.
use super::super::{
    State, active_mut, browse, checkout,
    create::{self, Action},
};
use crate::{Workspace, live::live_mut, ui};
use caelum_core::application::{Provider, Workspace as Application};
use rune::{El, Key, col, row};
use rune_kit::{ButtonVariant, Kit};

pub(super) fn harness(app: &Application, p: &State, machine_id: &str, k: &Kit) -> El {
    let selected = p.provider.unwrap_or_else(|| {
        let saved = app.ssh_checkout_at(machine_id, p.path.text.trim_start());
        checkout::provider(app, saved, None)
    });
    let creating = p.create.pending();
    let mut track = ui::segmented_track().role("radiogroup").label("Harness");
    for provider in [Provider::Codex, Provider::OpenCode] {
        track = track.child(
            ui::segment(provider.name(), selected == provider, k)
                .grow(1.0)
                .role("radio")
                .checked(selected == provider)
                .disabled(creating)
                .opacity(if creating { 0.5 } else { 1.0 })
                .key(format!("ssh-harness-{}", provider.as_str()))
                .on_press(move |s: &mut Workspace| {
                    let p = active_mut(live_mut(s));
                    if !p.create.pending() {
                        p.provider = Some(provider);
                    }
                }),
        );
    }
    crate::settings::setting_row("Harness", "", track, k)
}

pub(super) fn path(p: &State, id: &str, k: &Kit) -> El {
    let action = create::action(&p.path.text);
    let creating = p.create.pending();
    let browser = p.browser(id);
    let enter_owner = id.to_owned();
    let input = ui::field(
        &p.path,
        "Checkout folder or Git URL",
        "Folder or Git URL",
        k,
    )
    .grow(1.0)
    .min_w(160.0)
    .key("ssh-checkout-path")
    .help(p.path.text.clone())
    .on_edit(|s: &mut Workspace| &mut active_mut(live_mut(s)).path)
    .on_input_change(|s: &mut Workspace, _| active_mut(live_mut(s)).reset_checkout())
    .on_input_key(move |s: &mut Workspace, event, _| {
        if event.key != Key::Enter {
            return false;
        }
        create::start(s, &enter_owner);
        true
    });
    let browse = (action != Action::Clone).then(|| {
        let owner = id.to_owned();
        ui::Button::new(if browser.is_some() {
            "Close"
        } else {
            "Browse…"
        })
        .variant(ButtonVariant::Neutral)
        .disabled(creating)
        .on_press(move |s: &mut Workspace| browse::toggle(s, &owner))
        .build(k)
        .expanded(browser.is_some())
        .key("ssh-browse")
    });
    let primary = if creating {
        ui::Button::new("Cancel")
            .variant(ButtonVariant::GhostMuted)
            .on_press(|s: &mut Workspace| active_mut(live_mut(s)).create.cancel())
            .build(k)
            .key("ssh-create-checkout")
    } else {
        let owner = id.to_owned();
        let (label, key) = match action {
            Action::Clone => ("Clone repository", "ssh-create-checkout"),
            Action::Create => ("Create checkout", "ssh-create-checkout"),
            Action::Open => ("Open checkout", "ssh-open-checkout"),
        };
        ui::Button::new(label)
            .variant(ButtonVariant::Contrast)
            .disabled(browser.is_some_and(browse::Browser::pending))
            .on_press(move |s: &mut Workspace| create::start(s, &owner))
            .build(k)
            .key(key)
    };
    col()
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(input)
                .children(browse)
                .child(primary),
        )
        .children(hint(p, action, k))
}

fn hint(p: &State, action: Action, k: &Kit) -> Option<El> {
    if action == Action::Open {
        return None;
    }
    if p.create.pending() {
        let busy = if action == Action::Clone {
            "Cloning repository…"
        } else {
            "Creating checkout…"
        };
        return Some(
            ui::busy_text(busy, k.ty.small, k)
                .role("status")
                .key("ssh-create-hint"),
        );
    }
    if action == Action::Clone {
        return None;
    }
    let (hint, help) = match &p.source {
        Some(source) => (
            format!("Checkout for {}", source.label),
            format!("{} · ~/.caelum/checkouts", source.path),
        ),
        None => (
            "Default workspace".into(),
            "Creates or reopens the workspace on this machine.".into(),
        ),
    };
    Some(
        ui::caption(&hint, k)
            .wrap()
            .help(help)
            .key("ssh-create-hint"),
    )
}
