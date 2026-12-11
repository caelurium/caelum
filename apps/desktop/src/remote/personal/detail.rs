//! The shared personal-host detail: path input, one contextual primary action,
//! source/default hint and the saved checkout rows.
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use rune::{El, Key, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

pub(super) fn folders(s: &Workspace, k: &Kit, id: &str) -> El {
    let l = live(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return ui::caption("Saved SSH machine removed.", k);
    };
    let endpoint = super::endpoint(machine);
    let owner = id.to_owned();
    let enter_owner = owner.clone();
    let browse_owner = owner.clone();
    let create_owner = owner.clone();
    let browsing = l.remote.personal.browse.is_open(id);
    let pending = l.remote.personal.browse.pending(id);
    let creating = l.remote.personal.create.pending();
    let empty = l.remote.personal.path.text.trim().is_empty();
    let placeholder = if super::create::active_source(l).is_some() {
        "~/.caelum/checkouts/…"
    } else {
        "~/.caelum/checkouts/workspace"
    };
    let mut view = col()
        .w_full()
        .gap(10.0)
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(
                    text(&machine.name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                )
                .child(ui::caption(&endpoint, k).selectable(true).help(&endpoint)),
        )
        .child(ui::divider(k))
        .child(super::harness(s, k, id))
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(8.0)
                        .center_y()
                        .child(
                            ui::field(&l.remote.personal.path, "Checkout folder", placeholder, k)
                                .grow(1.0)
                                .min_w(160.0)
                                .key("ssh-checkout-path")
                                .help(l.remote.personal.path.text.clone())
                                .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.personal.path)
                                .on_input_change(|s: &mut Workspace, _| {
                                    super::browse::path_edited(s);
                                    super::create::cancel(s);
                                })
                                .on_input_key(move |s: &mut Workspace, event, _| {
                                    if event.key != Key::Enter {
                                        return false;
                                    }
                                    let l = live(s);
                                    if l.remote.personal.browse.pending(&enter_owner) {
                                        return true;
                                    }
                                    if l.remote.personal.path.text.trim().is_empty() {
                                        super::create::start(s, &enter_owner);
                                    } else {
                                        super::open_current(s, &enter_owner);
                                    }
                                    true
                                }),
                        )
                        .child(
                            ui::Button::new(if browsing { "Close" } else { "Browse…" })
                                .variant(ButtonVariant::Neutral)
                                .disabled(creating)
                                .on_press(move |s: &mut Workspace| {
                                    super::browse::toggle(s, &browse_owner)
                                })
                                .build(k)
                                .key("ssh-browse"),
                        )
                        .child(if creating {
                            ui::Button::new("Cancel")
                                .variant(ButtonVariant::GhostMuted)
                                .on_press(super::create::cancel)
                                .build(k)
                                .key("ssh-create-checkout")
                        } else if empty {
                            ui::Button::new("Create checkout")
                                .variant(ButtonVariant::Contrast)
                                .disabled(pending)
                                .on_press(move |s: &mut Workspace| {
                                    super::create::start(s, &create_owner)
                                })
                                .build(k)
                                .key("ssh-create-checkout")
                        } else {
                            ui::Button::new("Open checkout")
                                .variant(ButtonVariant::Contrast)
                                .disabled(pending)
                                .on_press(move |s: &mut Workspace| super::open_current(s, &owner))
                                .build(k)
                                .key("ssh-open-checkout")
                        }),
                )
                .children(create_hint(s, k)),
        )
        .children(super::browse::view(s, k, id));
    view = view
        .children(l.remote.personal.create.error.as_ref().map(|error| {
            ui::notice("Couldn’t create the SSH checkout", error, k)
                .role("alert")
                .key("ssh-create-error")
        }))
        .children(
            l.remote
                .personal
                .error
                .as_ref()
                .map(|error| ui::notice("Couldn’t open the SSH checkout", error, k).role("alert")),
        );
    let checkouts: Vec<_> = l
        .app
        .remote
        .saved
        .checkouts
        .iter()
        .filter(|(_, checkout)| checkout.ssh_machine_id() == Some(id))
        .collect();
    if !checkouts.is_empty() {
        let mut rows = col().w_full().gap(0.0);
        for (index, (checkout_id, checkout)) in checkouts.into_iter().enumerate() {
            if index > 0 {
                rows = rows.child(ui::divider(k));
            }
            let root = checkout
                .root
                .as_deref()
                .unwrap_or(&checkout.source.repository);
            let provider =
                super::checkout_provider(&l.app, Some(checkout_id), l.remote.personal.provider);
            let owner = checkout_id.clone();
            rows = rows.child(
                k.interactive(
                    row()
                        .w_full()
                        .min_h(40.0)
                        .py(7.0)
                        .gap(10.0)
                        .center_y()
                        .child(icon(&ui::FOLDER, 14.0).color(k.c.icon_muted))
                        .child(
                            col()
                                .min_w(0.0)
                                .grow(1.0)
                                .gap(1.0)
                                .child(
                                    text(root)
                                        .font(k.ty.ui_medium)
                                        .color(k.c.text_base)
                                        .truncate()
                                        .help(root),
                                )
                                .child(ui::caption(provider.name(), k)),
                        )
                        .child(icon(&glyphs::CARET_RIGHT, 12.0).color(k.c.icon_muted)),
                )
                .role("button")
                .label(format!("Open {root} with {}", provider.name()))
                .description(root)
                .focusable(true)
                .focus_ring(1.5, 0.0, k.c.border_focus)
                .key(format!("ssh-checkout-{checkout_id}"))
                .on_press(move |s: &mut Workspace| super::open_saved(s, &owner)),
            );
        }
        view = view
            .child(ui::divider(k))
            .child(
                text("Saved checkouts")
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted),
            )
            .child(rows);
    }
    view
}

fn create_hint(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live(s);
    let p = &l.remote.personal;
    if !p.path.text.trim().is_empty() {
        return None;
    }
    if p.create.pending() {
        return Some(
            ui::busy_text("Creating checkout…", k.ty.small, k)
                .role("status")
                .key("ssh-create-hint"),
        );
    }
    let (hint, help) = match super::create::active_source(l) {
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
