//! Automation rows, run attention and the project-scoped entry surface.
use caelum_core::automations::{AutomationView, ExecutionTarget, RunView};
use rune::{El, Icon, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

use crate::{
    Workspace,
    live::live,
    quiet_button,
    ui::{self, Button},
};

static PLAY: Icon = Icon {
    name: "automation-run",
    view: 16.0,
    body: r#"<path d="M5.5 3.8v8.4L12.4 8Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
static PAUSE: Icon = Icon {
    name: "automation-pause",
    view: 16.0,
    body: r#"<path d="M6 4v8M10 4v8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};
static RESUME: Icon = Icon {
    name: "automation-resume",
    view: 16.0,
    body: r#"<path d="M4.2 4.2v7.6" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><path d="M6.6 4.1v7.8L12.2 8Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
static DELETE: Icon = Icon {
    name: "automation-delete",
    view: 16.0,
    body: r#"<path d="M3.5 5h9M6.5 5V3.8h3V5M5 5l.6 8h4.8L11 5M6.8 7v4M9.2 7v4" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let mut body = col().w_full().gap(12.0);
    if l.automations.editor.is_some() {
        body = body.child(super::editor::view(s, k, layers));
    } else if l.automations.attention_only {
        body = body.child(attention(s, k));
    } else {
        body = body.child(definitions(s, k));
        body = body.child(ui::divider(k));
        body = body.child(runs(s, k));
    }
    if let Some(error) = &l.automations.error {
        body = body.child(
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .wrap()
                .role("alert")
                .key("automation-error"),
        );
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .justify_start()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .key("automations-scroll")
        .child(body.pr(6.0))
        .scroll_bar(k)
}

fn attention(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let pending: Vec<_> = l
        .automations
        .runs
        .iter()
        .filter(|run| super::format::attention(run) && run.terminal)
        .collect();
    let completed: Vec<_> = l
        .automations
        .runs
        .iter()
        .filter(|run| run.terminal && !super::format::attention(run))
        .take(20)
        .collect();
    let mut section = col().w_full().gap(6.0).child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                text("Needs attention")
                    .font(k.ty.ui_medium)
                    .color(k.c.warning.fg)
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                text(pending.len().to_string())
                    .font(k.ty.small)
                    .color(k.c.text_faint),
            )
            .child(
                Button::new("Show all automations")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(super::show_all)
                    .build(k)
                    .h(24.0)
                    .key("automation-show-all"),
            ),
    );
    if pending.is_empty() {
        section = section.child(
            ui::caption("No automation runs need attention.", k)
                .color(k.c.text_faint)
                .py(8.0),
        );
    } else {
        let mut rows = col().w_full().gap(0.0);
        for (index, run) in pending.into_iter().enumerate() {
            if index > 0 {
                rows = rows.child(ui::divider(k));
            }
            rows = rows.child(run_row(k, run));
        }
        section = section.child(rows);
    }
    if !completed.is_empty() {
        section = section
            .child(run_heading("Completed runs", completed.len(), k.c.text_muted, k).pt(10.0));
        let mut rows = col().w_full().gap(0.0);
        for (index, run) in completed.into_iter().enumerate() {
            if index > 0 {
                rows = rows.child(ui::divider(k));
            }
            rows = rows.child(run_row(k, run));
        }
        section = section.child(rows);
    }
    section
}

fn definitions(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let project = l
        .automations
        .project
        .as_deref()
        .map(|path| {
            std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(path)
        })
        .unwrap_or("Project");
    let mut section = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(project)
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .truncate(),
                    )
                    .child(
                        ui::caption(
                            format!(
                                "{} automation{}",
                                l.automations.definitions.len(),
                                if l.automations.definitions.len() == 1 {
                                    ""
                                } else {
                                    "s"
                                }
                            ),
                            k,
                        )
                        .truncate(),
                    ),
            )
            .child(
                quiet_button(&ui::REFRESH, "Refresh automations")
                    .on_press(super::refresh)
                    .build(k)
                    .key("automations-refresh"),
            )
            .child(
                Button::new("New automation")
                    .icon(&crate::PLUS)
                    .variant(ButtonVariant::Outline)
                    .on_press(super::new)
                    .build(k)
                    .key("automation-new")
                    .label("New automation"),
            ),
    );
    if l.automations.definitions.is_empty() {
        section = section.child(
            ui::empty(
                "No automations yet",
                "Create one to run a saved prompt on demand, on a UTC schedule, or from a project event.",
                k,
            )
            .py(18.0),
        );
        return section;
    }
    let mut rows = col().w_full().gap(0.0);
    for (index, definition) in l.automations.definitions.iter().enumerate() {
        if index > 0 {
            rows = rows.child(ui::divider(k));
        }
        rows = rows.child(definition_row(s, k, definition));
    }
    section.child(rows)
}

fn definition_row(s: &Workspace, k: &Kit, definition: &AutomationView) -> El {
    let now = super::now_ms();
    let due = super::definition_due(definition, now);
    let due_help = super::definition_due_help(definition);
    let id = definition.id.clone();
    let name = definition.spec.name.clone();
    let paused = definition.paused;
    let delete_id = id.clone();
    let pause_id = id.clone();
    let run_id = id.clone();
    let edit_id = id.clone();
    let confirming = live(s).automations.pending_delete.as_deref() == Some(id.as_str());
    let detail = format!(
        "{} · {} · {} · {}",
        super::format::trigger(&definition.spec.trigger),
        super::format::provider(definition.spec.provider),
        super::format::target(definition.spec.target),
        super::format::policy(&definition.spec.policy)
    );
    let run_label = format!("Run {name} now");
    let pause_label = if paused {
        format!("Resume {name}")
    } else {
        format!("Pause {name}")
    };
    let edit_label = format!("Edit {name}");
    let delete_label = format!("Delete {name}");
    let mut controls = row().center_y().gap(1.0);
    controls = controls
        .child(
            quiet_button(&PLAY, &run_label)
                .on_press(move |s: &mut Workspace| super::run_now(s, &run_id))
                .build(k)
                .size(22.0, 24.0)
                .key(format!("automation-run-{id}")),
        )
        .child(
            quiet_button(if paused { &RESUME } else { &PAUSE }, &pause_label)
                .expanded(paused)
                .on_press(move |s: &mut Workspace| {
                    let paused = live(s)
                        .automations
                        .definition(&pause_id)
                        .is_some_and(|definition| definition.paused);
                    super::pause(s, &pause_id, !paused);
                })
                .build(k)
                .size(22.0, 24.0)
                .key(format!("automation-pause-{id}")),
        )
        .child(
            quiet_button(&ui::EDIT, &edit_label)
                .on_press(move |s: &mut Workspace| super::edit(s, &edit_id))
                .build(k)
                .size(22.0, 24.0)
                .key(format!("automation-edit-{id}")),
        )
        .child(
            quiet_button(&DELETE, &delete_label)
                .on_press(move |s: &mut Workspace| super::request_delete(s, delete_id.clone()))
                .build(k)
                .size(22.0, 24.0)
                .key(format!("automation-delete-{id}")),
        );
    let mut help = format!(
        "{}\n{due}",
        super::format::trigger_help(&definition.spec.trigger)
    );
    if let Some(due) = &due_help {
        help.push('\n');
        help.push_str(due);
    }
    let mut content = col()
        .w_full()
        .gap(5.0)
        .py(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(dot(if paused {
                    k.c.text_muted
                } else if definition.next_due_ms.is_some() {
                    k.c.text_accent
                } else {
                    k.c.text_faint
                }))
                .child(
                    text(&definition.spec.name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children(paused.then(|| {
                    text("Paused")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .px(6.0)
                        .py(1.0)
                        .radius(4.0)
                        .fill(k.c.layer_02)
                }))
                .children((!paused).then(|| {
                    text(&due)
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate()
                        .help(due_help.unwrap_or_else(|| due.clone()))
                }))
                .child(controls),
        )
        .child(
            row().w_full().center_y().gap(8.0).child(
                ui::caption(&detail, k)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .help(help),
            ),
        )
        .key(format!("automation-{id}"))
        .role("group")
        .label(&definition.spec.name)
        .description(&detail);
    if confirming {
        let id = definition.id.clone();
        content = content.child(ui::divider(k)).child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    ui::caption(
                        format!("Delete “{}”? Its saved run history is removed.", name),
                        k,
                    )
                    .color(k.c.danger.fg)
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
                )
                .child(
                    Button::new("Delete")
                        .variant(ButtonVariant::Danger)
                        .on_press(move |s: &mut Workspace| super::delete(s, &id))
                        .build(k)
                        .key(format!("automation-confirm-delete-{}", definition.id)),
                )
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(super::cancel_delete)
                        .build(k)
                        .key("automation-cancel-delete"),
                ),
        );
    }
    content
}

fn runs(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let mut attention = Vec::new();
    let mut history = Vec::new();
    for run in &l.automations.runs {
        if super::format::attention(run) {
            attention.push(run);
        } else {
            history.push(run);
        }
    }
    let mut section = col().w_full().gap(6.0);
    if !attention.is_empty() {
        section = section.child(run_heading(
            "Needs attention",
            attention.len(),
            k.c.warning.fg,
            k,
        ));
        let mut rows = col().w_full().gap(0.0);
        for (index, run) in attention.into_iter().enumerate() {
            if index > 0 {
                rows = rows.child(ui::divider(k));
            }
            rows = rows.child(run_row(k, run));
        }
        section = section.child(rows);
    }
    section = section.child(run_heading("Run history", history.len(), k.c.text_muted, k));
    if l.automations.runs.is_empty() {
        return section.child(
            ui::caption(
                "Runs appear here with their status, session and retained checkout.",
                k,
            )
            .color(k.c.text_faint)
            .py(8.0),
        );
    }
    if history.is_empty() {
        return section.child(
            ui::caption("No other runs yet.", k)
                .color(k.c.text_faint)
                .py(8.0),
        );
    }
    let total = history.len();
    let mut rows = col().w_full().gap(0.0);
    for (index, run) in history.into_iter().take(40).enumerate() {
        if index > 0 {
            rows = rows.child(ui::divider(k));
        }
        rows = rows.child(run_row(k, run));
    }
    section = section.child(rows);
    if total > 40 {
        section = section.child(
            ui::caption(format!("Showing the latest 40 of {total} runs."), k).color(k.c.text_faint),
        );
    }
    section
}

fn run_heading(title: &str, count: usize, tone: rune::Color, k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .gap(7.0)
        .pt(4.0)
        .child(text(title).font(k.ty.small_medium).color(tone))
        .child(
            text(count.to_string())
                .font(k.ty.small)
                .color(k.c.text_faint),
        )
}

fn run_row(k: &Kit, run: &RunView) -> El {
    let tone = super::run_tone(run, k);
    let status = super::run_status(run);
    let meta = super::format::run_meta(run);
    let detail = if run.detail.trim().is_empty() {
        meta.clone()
    } else {
        run.detail.trim().to_owned()
    };
    let help = super::format::run_help(run);
    let open = if run.target == ExecutionTarget::FreshVm {
        run.terminal
    } else {
        run.checkout.is_some()
    };
    let action = if run.target == ExecutionTarget::FreshVm {
        if run.terminal {
            "View saved session & diff"
        } else {
            ""
        }
    } else if run.checkout.is_some() && run.session_id.is_some() {
        if run.terminal {
            "Open session & changes"
        } else {
            "Open live session"
        }
    } else if run.checkout.is_some() {
        "Open retained changes"
    } else {
        ""
    };
    let name = run.name.clone();
    let run_id = run.id.clone();
    let session = run.session_id.clone();
    let checkout = run.checkout.clone();
    let provider = run.provider;
    let target = run.target;
    let interactive = k.interactive(
        row()
            .w_full()
            .min_h(46.0)
            .py(8.0)
            .gap(9.0)
            .center_y()
            .child(dot(tone))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(8.0)
                            .child(
                                text(&run.name)
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .truncate()
                                    .grow(1.0)
                                    .min_w(0.0),
                            )
                            .child(
                                text(&status)
                                    .font(k.ty.small)
                                    .color(tone)
                                    .px(6.0)
                                    .py(1.0)
                                    .radius(4.0)
                                    .fill(k.alpha(tone, 0.12)),
                            ),
                    )
                    .child(ui::caption(&detail, k).truncate().color(
                        if super::format::attention(run) {
                            k.c.text_muted
                        } else {
                            k.c.text_faint
                        },
                    ))
                    .child(ui::caption(&meta, k).truncate().color(k.c.text_faint)),
            )
            .children((!action.is_empty()).then(|| {
                text(action)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .truncate()
            })),
    );
    let interactive = interactive
        .key(format!("automation-run-result-{}", run.id))
        .role(if open { "button" } else { "group" })
        .label(&run.name)
        .description(&detail)
        .help(help)
        .focus_ring(1.5, 0.0, k.c.border_focus);
    if open {
        interactive
            .focusable(true)
            .on_press(move |s: &mut Workspace| {
                super::open_run(
                    s,
                    run_id.clone(),
                    name.clone(),
                    session.clone(),
                    checkout.clone(),
                    provider,
                    target,
                );
            })
    } else {
        interactive.opacity(if run.terminal { 1.0 } else { 0.8 })
    }
}

fn dot(tone: rune::Color) -> El {
    rune::el()
        .size(6.0, 6.0)
        .radius(3.0)
        .fill(tone)
        .a11y_hidden()
}
