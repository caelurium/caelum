//! Cross-project run results, with inline evidence even when no checkout exists.
use caelum_core::{
    application::presentation,
    automations::{ExecutionTarget, RunView},
};
use rune::{El, col, icon, row, text};
use rune_kit::Kit;

use super::{State, choices, controls, format};
use crate::{
    Workspace,
    live::{live, live_mut},
    quiet_button,
    ui::{self, Button},
};

pub(super) fn rows(a: &State, k: &Kit, compact: bool) -> El {
    let mut runs = a
        .runs
        .iter()
        .filter(|run| {
            a.project_filter.as_ref().is_none_or(|p| p == &run.project)
                && a.definition_filter
                    .as_ref()
                    .is_none_or(|id| id == &run.definition_id)
                && matches_status(run, a.status.as_deref())
        })
        .peekable();
    if runs.peek().is_none() {
        let filtered =
            a.project_filter.is_some() || a.definition_filter.is_some() || a.status.is_some();
        return super::view::empty(
            if filtered {
                "No matching runs"
            } else {
                "No runs yet"
            },
            filtered,
            k,
        );
    }
    let mut list = col().w_full().pt(8.);
    for (i, run) in runs.enumerate() {
        if i != 0 {
            list = list.child(ui::divider(k));
        }
        list = list.child(result(
            run,
            a.expanded_run.as_ref() == Some(&run.id),
            compact,
            k,
        ));
    }
    list
}

pub(super) fn matches_status(run: &RunView, status: Option<&str>) -> bool {
    match status {
        Some("Archived") => run.archived,
        _ if run.archived => false,
        Some("Unread") => run.terminal && !run.read,
        Some(status) => run.status.eq_ignore_ascii_case(status),
        None => true,
    }
}

pub(super) fn age(run: &RunView) -> String {
    presentation::relative(run.timestamp_ms.max(0) as u64, super::now_ms() as u64)
}

fn result(run: &RunView, expanded: bool, compact: bool, k: &Kit) -> El {
    let project = choices::project_name(&run.project);
    let meta = if compact {
        format!("{project} · {}", age(run))
    } else {
        format!(
            "{project} · {} · {} · {}",
            format::provider(run.provider),
            format::target(run.target),
            age(run)
        )
    };
    let title = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(read_toggle(run, k))
        .child(open_result(run, k))
        .child(
            ui::caption(meta, k)
                .max_w(if compact { 116. } else { 300. })
                .truncate()
                .shrink()
                .min_w(0.)
                .help(format!(
                    "{} · {}",
                    run.project,
                    format::utc(run.timestamp_ms)
                )),
        )
        .child(
            row().w(70.).justify_end().child(
                text(super::run_status(run))
                    .font(k.ty.small_medium)
                    .color(super::run_tone(run, k))
                    .truncate(),
            ),
        )
        .child(actions(run, k).min_w(82.).justify_end());
    let mut result = col()
        .key(format!("automation-row-{}", run.id))
        .w_full()
        .py(8.)
        .child(title)
        .child(disclosure(run, expanded, compact, k));
    if expanded {
        let unread_id = (run.terminal && !run.read && !run.archived).then(|| run.id.clone());
        result = result.child(
            col()
                .w_full()
                .pl(26.)
                .py(6.)
                .gap(5.)
                .children((!run.detail.trim().is_empty()).then(|| {
                    text(run.detail.trim())
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .selectable(true)
                        .key(format!("automation-detail-{}", run.id))
                }))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .flex_wrap()
                        .gap(8.)
                        .child(
                            ui::caption(format::run_context(run), k)
                                .wrap_anywhere()
                                .selectable(true)
                                .min_w(0.)
                                .grow(1.),
                        )
                        .children(unread_id.map(|id| {
                            controls::action(
                                Button::new("Mark read").on_press(move |s: &mut Workspace| {
                                    super::mark(s, &id, true, false);
                                }),
                                k,
                            )
                            .key(format!("automation-detail-read-{}", run.id))
                        })),
                ),
        );
    }
    result
}

fn open_result(run: &RunView, k: &Kit) -> El {
    let open = match run.target {
        ExecutionTarget::FreshVm => run.terminal,
        ExecutionTarget::LocalWorktree => run.checkout.is_some(),
    };
    let title = row()
        .center_y()
        .gap(5.)
        .grow(1.)
        .min_w(0.)
        .h(26.)
        .child(
            text(&run.name)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .min_w(0.)
                .shrink()
                .help_when_truncated(&run.name)
                .truncate(),
        )
        .key(format!("automation-run-result-{}", run.id))
        .label(&run.name)
        .description(format!(
            "{} · {} · {}",
            super::run_status(run),
            run.project,
            age(run)
        ));
    if !open {
        return title.role("group");
    }
    let id = run.id.clone();
    let help = if run.target == ExecutionTarget::FreshVm {
        "Open saved transcript and patch"
    } else if run.session_id.is_some() {
        "Open session and changes"
    } else {
        "Open checkout changes"
    };
    ui::inline_action(
        title.child(
            icon(&ui::EXTERNAL, 12.)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base),
        ),
        k,
    )
    .press_on_return()
    .help(format!("{help} · {}", run.name))
    .on_press(move |s: &mut Workspace| super::open_run(s, &id))
}

fn disclosure(run: &RunView, expanded: bool, compact: bool, k: &Kit) -> El {
    let id = run.id.clone();
    let summary = if run.detail.trim().is_empty() {
        format::run_meta(run)
    } else {
        run.detail.trim().to_owned()
    };
    let preview = ui::caption(if expanded { "Run details" } else { &summary }, k)
        .min_w(0.)
        .grow(1.)
        .group_color(k.c.text_base);
    let preview = if !expanded && (compact || format::attention(run)) {
        preview.wrap_anywhere().max_lines(2)
    } else {
        preview.truncate()
    };
    ui::inline_action(
        row()
            .w_full()
            .items_start()
            .gap(6.)
            .min_h(22.)
            .child(
                row()
                    .size(20., 22.)
                    .center()
                    .child(controls::disclosure(expanded, k)),
            )
            .child(preview.pt(3.)),
        k,
    )
    .key(format!("automation-details-{id}"))
    .radius(4.)
    .focus_ring(1.5, -1.5, k.c.border_focus)
    .press_on_return()
    .expanded(expanded)
    .label(format!("Run details for {}", run.name))
    .description(&summary)
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
        live_mut(s).automations.expanded_run = (!expanded).then(|| id.clone());
        if !expanded {
            tx.scroll_into_view(format!("automation-row-{id}"));
        }
    })
}

fn read_toggle(run: &RunView, k: &Kit) -> El {
    let slot = row().size(20., 24.).center().radius(5.);
    if !run.terminal {
        return slot.child(
            ui::busy_icon(&ui::CLOCK, 14., k)
                .key(format!("automation-active-{}", run.id))
                .a11y_hidden(),
        );
    }
    if run.archived {
        return slot;
    }
    let id = run.id.clone();
    let read = run.read;
    let label = if read { "Mark unread" } else { "Mark read" };
    let dot = ui::status_dot(if read {
        rune::Color::TRANSPARENT
    } else {
        k.c.text_accent
    });
    k.interactive(slot.child(if read {
        dot.border(1., k.c.icon_muted)
    } else {
        dot
    }))
    .role("button")
    .focusable(true)
    .press_on_return()
    .key(format!("automation-read-{id}"))
    .label(format!("{label}: {}", run.name))
    .help(label)
    .focus_ring(1.5, -1.5, k.c.border_focus)
    .on_press(move |s: &mut Workspace| super::mark(s, &id, !read, false))
}

fn actions(run: &RunView, k: &Kit) -> El {
    let mut actions = row().gap(2.).center_y();
    if !run.terminal {
        let id = run.id.clone();
        return actions.child(
            controls::action(
                Button::new("Cancel").on_press(move |s: &mut Workspace| {
                    if let Some(service) = live(s).automations.service() {
                        service.cancel(&id);
                    }
                }),
                k,
            )
            .key(format!("automation-cancel-{}", run.id)),
        );
    }
    if run.archived {
        let id = run.id.clone();
        return actions.child(
            controls::action(
                Button::new("Restore")
                    .on_press(move |s: &mut Workspace| super::mark(s, &id, true, false)),
                k,
            )
            .label("Restore result")
            .key(format!("automation-archive-{}", run.id)),
        );
    }
    if run.status == "failed" {
        let id = run.id.clone();
        actions = actions.child(
            controls::action(
                Button::new("Retry").on_press(move |s: &mut Workspace| {
                    if let Some(service) = live(s).automations.service() {
                        service.retry(&id);
                    }
                }),
                k,
            )
            .key(format!("automation-retry-{}", run.id)),
        );
    }
    let id = run.id.clone();
    actions.child(
        quiet_button(&ui::ARCHIVE, "Archive result")
            .help("Archive result")
            .side(26.)
            .on_press(move |s: &mut Workspace| super::mark(s, &id, true, true))
            .build(k)
            .focus_ring(1.5, -1.5, k.c.border_focus)
            .press_on_return()
            .key(format!("automation-archive-{}", run.id)),
    )
}
