//! The shared personal-host detail: path input, one contextual primary action,
//! source/default hint and the saved checkout rows.
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    ui,
};
use rune::{El, Key, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

fn header(l: &Live, k: &Kit, id: &str, machine: &caelum_core::remote::SshMachine) -> El {
    let picker = super::in_picker(l);
    let stats = super::active(l).show_stats;
    let identity = super::super::machine_identity(
        &machine.name,
        &machine.display_address(),
        if picker {
            crate::theme::page_title()
        } else {
            crate::theme::section_title()
        },
        k,
    );
    let header = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .children((!picker).then(|| {
            crate::quiet_button(&ui::BACK, "All SSH machines")
                .on_press(super::back)
                .build(k)
                .key("ssh-back")
        }))
        .child(identity)
        .child(
            ui::Button::new("Machine stats")
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| {
                    let state = super::active_mut(live_mut(s));
                    state.show_stats = !state.show_stats;
                })
                .build(k)
                .gap(4.)
                .px(8.)
                .child(ui::disclosure(stats, k))
                .expanded(stats)
                .key("ssh-show-stats"),
        );
    if picker {
        return header;
    }
    let edit = id.to_owned();
    let forget = id.to_owned();
    header
        .child(
            ui::Button::new("Edit")
                .variant(ButtonVariant::Neutral)
                .on_press(move |s: &mut Workspace| super::start_edit(s, &edit))
                .build(k)
                .key("ssh-edit-machine"),
        )
        .child(
            ui::Button::new("Forget…")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| super::start_forget(s, &forget))
                .build(k)
                .key("ssh-forget-machine"),
        )
}

pub(super) fn folders(s: &Workspace, k: &Kit, id: &str) -> El {
    let l = live(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return ui::caption("Saved SSH machine removed.", k);
    };
    let owner = id.to_owned();
    let enter_owner = owner.clone();
    let browse_owner = owner.clone();
    let create_owner = owner.clone();
    let p = super::active(l);
    let browsing = p.browse.is_open(id);
    let pending = p.browse.pending(id);
    let creating = p.create.pending();
    let empty = p.path.text.trim().is_empty();
    let placeholder = if p.source.is_some() {
        "~/.caelum/checkouts/…"
    } else {
        "~/.caelum/checkouts/workspace"
    };
    let mut view = col()
        .w_full()
        .gap(if super::in_picker(l) { 16.0 } else { 10.0 })
        .child(header(l, k, id, machine))
        .children(
            p.show_stats
                .then(|| super::super::ssh_stats::details(l, id, k)),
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
                            ui::field(&p.path, "Checkout folder", placeholder, k)
                                .grow(1.0)
                                .min_w(160.0)
                                .key("ssh-checkout-path")
                                .help(p.path.text.clone())
                                .on_edit(|s: &mut Workspace| {
                                    &mut super::active_mut(live_mut(s)).path
                                })
                                .on_input_change(|s: &mut Workspace, _| {
                                    super::browse::path_edited(s);
                                    super::create::cancel(s);
                                })
                                .on_input_key(move |s: &mut Workspace, event, _| {
                                    if event.key != Key::Enter {
                                        return false;
                                    }
                                    let p = super::active(live(s));
                                    if p.browse.pending(&enter_owner) {
                                        return true;
                                    }
                                    if p.path.text.trim().is_empty() {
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
                                .expanded(browsing)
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
        .children(p.create.error.as_ref().map(|error| {
            ui::notice("Couldn’t create the SSH checkout", error, k)
                .role("alert")
                .key("ssh-create-error")
        }))
        .children(
            p.error
                .as_ref()
                .map(|error| ui::notice("Couldn’t open the SSH checkout", error, k).role("alert")),
        );
    let mut checkouts: Vec<_> = l
        .app
        .remote
        .saved
        .checkouts
        .iter()
        .filter(|(_, checkout)| checkout.ssh_machine_id() == Some(id))
        .collect();
    checkouts.sort_by_key(|(_, c)| c.root.as_deref().unwrap_or(&c.source.repository));
    if !checkouts.is_empty() {
        let mut rows = col()
            .w_full()
            .focus_group()
            .role("list")
            .label("Saved checkouts");
        for (index, (checkout_id, checkout)) in checkouts.into_iter().enumerate() {
            if index > 0 {
                rows = rows.child(ui::divider(k));
            }
            let root = checkout
                .root
                .as_deref()
                .unwrap_or(&checkout.source.repository);
            let provider = super::checkout_provider(&l.app, Some(checkout_id), p.provider);
            let lane = crate::remote::native::personal_lane(&l.app, checkout_id, Some(provider));
            let branch = crate::checkouts::branch_label(
                &l.app,
                &caelum_core::remote::native::project_key(&lane),
            )
            .or_else(|| checkout.branch())
            .filter(|b| Some(*b) != checkout.personal_folder());
            let connection = l.native.status(&lane);
            let owner = checkout_id.clone();
            let key = format!("ssh-checkout-{checkout_id}");
            let focused = l.focus_key.as_deref() == Some(&key);
            rows = rows.child(
                k.interactive(
                    row()
                        .w_full()
                        .min_h(40.0)
                        .py(7.0)
                        .px(8.0)
                        .radius(k.radius.md)
                        .fill(if focused {
                            k.c.hover
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .hover_group()
                        .gap(10.0)
                        .center_y()
                        .child(icon(&ui::FOLDER, 14.0).color(k.c.icon_muted).a11y_hidden())
                        .child(
                            text(root)
                                .font(k.ty.mono)
                                .color(k.c.text_base)
                                .min_w(0.0)
                                .grow(1.0)
                                .truncate_middle()
                                .help_when_truncated(root),
                        )
                        .children(branch.map(|branch| {
                            ui::metadata(branch, k)
                                .max_w(144.)
                                .min_w(0.)
                                .shrink()
                                .truncate_middle()
                                .help_when_truncated(branch)
                        }))
                        .children(connection.map(|status| {
                            crate::remote::status::status_with(
                                &l.app.remote,
                                checkout_id,
                                checkout,
                                Some(status),
                            )
                            .view(k)
                        }))
                        .child(ui::caption(provider.name(), k))
                        .child(
                            icon(&glyphs::CARET_RIGHT, 12.0)
                                .color(k.c.icon_muted)
                                .group_color(k.c.icon_base)
                                .a11y_hidden(),
                        ),
                )
                .role("button")
                .label(format!("Open {root} with {}", provider.name()))
                .description(branch.map_or_else(|| root.to_owned(), |b| format!("{root} · {b}")))
                .focusable(true)
                .focus_ring(1.5, -1.5, k.c.border_focus)
                .key(key)
                .on_press(move |s: &mut Workspace| super::open_saved(s, &owner)),
            );
        }
        view = view
            .child(ui::divider(k))
            .child(
                text("Saved checkouts")
                    .font(crate::theme::row_title(k))
                    .color(k.c.text_base),
            )
            .child(rows);
    }
    view
}

fn create_hint(s: &Workspace, k: &Kit) -> Option<El> {
    let p = super::active(live(s));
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
