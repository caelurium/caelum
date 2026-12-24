use caelum_core::automations::{CheckoutActivity, CheckoutStorage, RetainedCheckout};
use rune::{El, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, Switch};

use super::controls;
use crate::{
    Workspace,
    live::{Live, live_mut},
    ui::{self, Button},
};

#[derive(Default)]
pub(super) struct State {
    pub open: bool,
    pub reviewing: bool,
    pub view: CheckoutStorage,
    expanded: Option<String>,
    next_cleanup: u64,
}

impl State {
    pub fn close(&mut self) {
        self.open = false;
        self.reviewing = false;
        self.expanded = None;
    }
}

pub(crate) fn poll(l: &mut Live, now: u64, tx: &mut Tx) {
    let Some(service) = l.automations.service.as_ref() else {
        return;
    };
    let storage = &mut l.automations.storage;
    if storage.view.busy {
        service.update_checkout_activity(CheckoutActivity::capture(
            &l.app,
            l.panels.terminals.owners(),
        ));
    }
    if !l.app.restored() || !storage.view.automatic || storage.view.busy || storage.reviewing {
        return;
    }
    if now >= storage.next_cleanup {
        service.clean_orphans(CheckoutActivity::capture(
            &l.app,
            l.panels.terminals.owners(),
        ));
        storage.view.busy = true;
        storage.next_cleanup = now.saturating_add(86_400_000);
    }
    tx.wake_at_unix_key(
        crate::state::wake::AUTOMATION_CLEANUP,
        i64::try_from(storage.next_cleanup).unwrap_or(i64::MAX),
    );
}

pub(super) fn refresh(l: &mut Live) {
    let Some(service) = l.automations.service() else {
        return;
    };
    l.automations.storage.reviewing = false;
    l.automations.storage.view.busy = true;
    service.inspect_checkouts(CheckoutActivity::capture(
        &l.app,
        l.panels.terminals.owners(),
    ));
}

fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GiB", bytes as f64 / (1_u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / (1_u64 << 20) as f64)
    } else {
        format!("{} KiB", bytes.div_ceil(1024))
    }
}

fn summary(entries: &[RetainedCheckout]) -> String {
    let count = entries.iter().filter(|e| e.bytes.is_some()).count();
    let bytes = entries.iter().filter_map(|e| e.bytes).sum();
    let noun = if count == 1 { "checkout" } else { "checkouts" };
    let mut label = format!("{count} {noun} · {}", size(bytes));
    if count < entries.len() {
        label.push_str(&format!(" · {} unavailable", entries.len() - count));
    }
    label
}

pub(super) fn view(a: &super::State, k: &Kit) -> El {
    let state = &a.storage;
    let storage = &state.view;
    let mut body = col().w_full().gap(10.).pt(12.);
    let toggle = Switch::new(storage.automatic)
        .label("Remove safe orphaned checkouts daily")
        .on_toggle(|s: &mut Workspace| {
            let a = &mut live_mut(s).automations;
            let enabled = !a.storage.view.automatic;
            if let Some(service) = a.service() {
                service.set_orphan_cleanup(enabled);
            } else if a.fixture {
                a.storage.view.automatic = enabled;
            }
        })
        .build(k)
        .key("automation-orphans");
    let mut tools = row().w_full().center_y().flex_wrap().gap(8.);
    if storage.busy {
        tools = tools
            .child(toggle)
            .child(rune::el().grow(1.))
            .child(ui::caption("Checking local checkouts…", k));
    } else if state.reviewing {
        let eligible = storage.entries.iter().filter(|e| e.skip.is_none());
        let count = eligible.clone().count();
        let bytes = eligible.filter_map(|e| e.bytes).sum();
        tools = tools
            .child(
                controls::secondary(
                    Button::new("Cancel").on_press(|s: &mut Workspace| {
                        live_mut(s).automations.storage.reviewing = false
                    }),
                    k,
                )
                .key("automation-cleanup-cancel"),
            )
            .child(
                Button::new(format!("Remove {count} · {}", size(bytes)))
                    .variant(ButtonVariant::Danger)
                    .disabled(count == 0)
                    .on_press(|s: &mut Workspace| {
                        let l = live_mut(s);
                        if let Some(service) = l.automations.service() {
                            let state = &mut l.automations.storage;
                            service.remove_reviewed(
                                CheckoutActivity::capture(&l.app, l.panels.terminals.owners()),
                                &state.view,
                            );
                            state.reviewing = false;
                            state.view.busy = true;
                        }
                    })
                    .build(k)
                    .press_on_return()
                    .key("automation-cleanup-confirm"),
            )
            .child(ui::caption("Branches kept", k));
    } else {
        tools = tools
            .child(toggle)
            .child(rune::el().grow(1.))
            .child(
                crate::quiet_button(&ui::REFRESH, "Refresh checkout storage")
                    .on_press(|s: &mut Workspace| refresh(live_mut(s)))
                    .build(k)
                    .key("automation-storage-refresh"),
            )
            .child(
                controls::secondary(
                    Button::new("Review cleanup")
                        .disabled(!storage.entries.iter().any(|e| e.skip.is_none()))
                        .on_press(|s: &mut Workspace| {
                            live_mut(s).automations.storage.reviewing = true
                        }),
                    k,
                )
                .key("automation-cleanup-review"),
            );
    }
    body = body.child(tools);
    if storage.busy {
        return body;
    }
    if storage.removed > 0 {
        body = body.child(ui::caption(
            format!("Removed {} · branches kept", storage.removed),
            k,
        ));
    }
    if storage.entries.is_empty() {
        return body.child(super::view::empty("No retained local checkouts", false, k));
    }
    for project in storage.entries.chunk_by(|a, b| a.project == b.project) {
        let project_name = super::choices::project_name(&project[0].project);
        body = body.child(ui::divider(k)).child(
            row()
                .w_full()
                .gap(8.)
                .center_y()
                .flex_wrap()
                .child(
                    text(project_name)
                        .font(crate::theme::row_title(k))
                        .color(k.c.text_muted)
                        .min_w(0.)
                        .grow(1.)
                        .truncate()
                        .help(&project[0].project),
                )
                .child(ui::caption(summary(project), k)),
        );
        for group in project.chunk_by(|a, b| a.definition == b.definition) {
            let id = group[0].definition.clone();
            let has_removable = group.iter().any(|item| item.skip.is_none());
            let expanded =
                (state.reviewing && has_removable) || state.expanded.as_ref() == Some(&id);
            let name = a
                .definition(&id)
                .map_or(&group[0].name, |def| &def.spec.name);
            let mut line = row()
                .w_full()
                .center_y()
                .gap(6.)
                .px(4.)
                .min_h(30.)
                .radius(6.)
                .hover_group();
            if !state.reviewing {
                line = line.child(controls::disclosure(expanded, k));
            }
            line = line
                .child(
                    text(name)
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .grow(1.)
                        .min_w(0.)
                        .truncate()
                        .help_when_truncated(name),
                )
                .child(ui::caption(summary(group), k));
            if !state.reviewing {
                line = k
                    .interactive(line)
                    .role("button")
                    .label(name)
                    .expanded(expanded)
                    .focusable(true)
                    .focus_ring(1.5, -1.5, k.c.border_focus)
                    .press_on_return()
                    .key(format!("automation-storage-{id}"))
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).automations.storage.expanded = (!expanded).then(|| id.clone());
                    });
            }
            body = body.child(line);
            if expanded {
                for item in group {
                    let mut details = Vec::new();
                    if item.orphan {
                        details.push("Orphan".to_string());
                    }
                    if let Some(bytes) = item.bytes {
                        details.push(size(bytes));
                    }
                    let removing = state.reviewing && item.skip.is_none();
                    if let Some(reason) = &item.skip {
                        details.push(format!("Kept: {reason}"));
                    }
                    let mut meta = row().w_full().center_y().flex_wrap().gap(6.);
                    if !details.is_empty() {
                        meta = meta.child(ui::caption(details.join(" · "), k).wrap());
                    }
                    if removing {
                        meta =
                            meta.child(text("Remove").font(k.ty.small_medium).color(k.c.danger.fg));
                    }
                    body = body.child(
                        col()
                            .w_full()
                            .gap(3.)
                            .pl(20.)
                            .child(
                                ui::metadata(item.root.display().to_string(), k)
                                    .wrap()
                                    .w_full()
                                    .selectable(true),
                            )
                            .child(meta),
                    );
                }
            }
        }
    }
    body
}
