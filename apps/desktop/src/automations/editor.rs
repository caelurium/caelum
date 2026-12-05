//! The create/edit form shared by project automation rows.
use caelum_core::automations::{AutomationProvider, ExecutionTarget};
use rune::{El, TextStyle, col, row, text, text_input};
use rune_kit::{ButtonVariant, Kit, SelectAppearance};

use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    select::Select,
    ui::{self, Button},
};

use super::form::{
    self, Editor, Menu, PolicyChoice, TriggerKind, provider_choices, provider_label, target_label,
};

pub(super) fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let Some(editor) = &l.automations.editor else {
        return col();
    };
    let barrier = form::barrier(l, l.automations.project.as_deref().unwrap_or(""), editor);
    let pristine = editor.name.text.trim().is_empty()
        && editor.prompt.text.trim().is_empty()
        && editor.cron.text.trim().is_empty()
        && editor.label.text.trim().is_empty();
    let visible_barrier = barrier
        .as_ref()
        .filter(|barrier| !barrier.validation || !pristine);
    let mut body = col()
        .w_full()
        .gap(14.0)
        .role("form")
        .label(if editor.id.is_some() {
            "Edit automation"
        } else {
            "New automation"
        })
        .child(
            row().w_full().center_y().gap(8.0).child(
                text(if editor.id.is_some() {
                    "Edit automation"
                } else {
                    "New automation"
                })
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .grow(1.0)
                .min_w(0.0),
            ),
        )
        .child(
            col().w_full().gap(5.0).child(ui::caption("Name", k)).child(
                ui::field(
                    &editor.name,
                    "Automation name",
                    "Nightly dependency audit",
                    k,
                )
                .key("automation-name")
                .on_edit(|s: &mut Workspace| &mut editor_mut(s).name)
                .edit_menu("automation-name", |s| Some(&mut editor_mut(s).name)),
            ),
        )
        .child(
            col()
                .w_full()
                .gap(5.0)
                .child(ui::caption("Prompt", k))
                .child(
                    rune::auto_grow(
                        text_input(&editor.prompt, TextStyle::new(13.0, 400.0).lh(20.0))
                            .label("Automation prompt")
                            .placeholder(
                                "Describe the task and the result you expect…",
                                k.c.text_muted,
                            )
                            .color(k.c.text_base)
                            .selection_color(k.selection())
                            .w_full()
                            .min_h(82.0)
                            .px(10.0)
                            .py(8.0)
                            .radius(7.0)
                            .fill(k.c.bg_base)
                            .border(
                                1.0,
                                if editor.prompt.focused {
                                    k.c.border_focus
                                } else {
                                    k.c.border_base
                                },
                            )
                            .key("automation-prompt-input")
                            .on_edit(|s: &mut Workspace| &mut editor_mut(s).prompt)
                            .edit_menu("automation-prompt", |s| Some(&mut editor_mut(s).prompt))
                            .on_input_key(crate::on_key),
                        3,
                        10,
                    )
                    .key("automation-prompt"),
                ),
        )
        .child(trigger(s, k, layers, editor));
    body = body.child(execution(s, k, layers, editor));
    body = body.child(policy(s, k, layers, editor));
    if let Some(barrier) = visible_barrier {
        body = body.child(
            ui::caption(&barrier.message, k)
                .color(if barrier.danger {
                    k.c.danger.fg
                } else {
                    k.c.text_muted
                })
                .wrap()
                .role(if barrier.danger { "alert" } else { "status" })
                .key("automation-barrier"),
        );
    }
    if let Some(error) = &l.automations.form_error {
        body = body.child(
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .wrap()
                .role("alert")
                .key("automation-form-error"),
        );
    }
    body.child(ui::divider(k)).child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                Button::new(if editor.id.is_some() {
                    "Save changes"
                } else {
                    "Create automation"
                })
                .variant(ButtonVariant::Contrast)
                .disabled(barrier.is_some())
                .on_press(super::save)
                .build(k)
                .key("automation-save"),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(super::cancel_editor)
                    .build(k)
                    .key("automation-cancel"),
            ),
    )
}

fn editor_mut(s: &mut Workspace) -> &mut Editor {
    live_mut(s)
        .automations
        .editor
        .as_mut()
        .expect("mounted automation editor")
}

fn trigger(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor) -> El {
    let l = live(s);
    let values: Vec<&str> = TriggerKind::ALL.iter().map(|kind| kind.label()).collect();
    let menu = l.automations.menu == Some(Menu::Trigger);
    let select = Select::new("automation-trigger", &values)
        .appearance(SelectAppearance::Field)
        .width(280.0)
        .current(Some(editor.trigger.label()))
        .label("Trigger")
        .open(menu)
        .on_toggle(|s: &mut Workspace| toggle(s, Menu::Trigger))
        .on_close(|s: &mut Workspace| live_mut(s).automations.menu = None)
        .on_choose(|s: &mut Workspace, value, _| {
            let kind = TriggerKind::ALL
                .iter()
                .copied()
                .find(|kind| kind.label() == value)
                .unwrap_or(TriggerKind::Manual);
            let state = &mut live_mut(s).automations;
            state.menu = None;
            state.form_error = None;
            if let Some(editor) = &mut state.editor {
                editor.select_trigger(kind);
            }
        })
        .build(k, layers);
    let mut body = col()
        .w_full()
        .gap(5.0)
        .child(ui::caption("Trigger", k))
        .child(select)
        .child(
            ui::caption(editor.trigger.detail(), k)
                .color(k.c.text_muted)
                .wrap(),
        );
    match editor.trigger {
        TriggerKind::Cron => {
            body = body.child(
                col()
                    .w_full()
                    .gap(5.0)
                    .pt(4.0)
                    .child(ui::caption("Cron schedule (UTC)", k))
                    .child(
                        ui::field(&editor.cron, "Cron schedule", "0 9 * * 1-5", k)
                            .key("automation-cron")
                            .on_edit(|s: &mut Workspace| &mut editor_mut(s).cron)
                            .edit_menu("automation-cron", |s| Some(&mut editor_mut(s).cron)),
                    )
                    .child(
                        ui::caption(
                            "Five fields: minute, hour, day, month, weekday. Times are UTC.",
                            k,
                        )
                        .color(k.c.text_faint),
                    ),
            );
        }
        TriggerKind::IssueLabeled => {
            body = body.child(
                col()
                    .w_full()
                    .gap(5.0)
                    .pt(4.0)
                    .child(ui::caption("Issue label", k))
                    .child(
                        ui::field(&editor.label, "Issue label", "automation", k)
                            .key("automation-label")
                            .on_edit(|s: &mut Workspace| &mut editor_mut(s).label)
                            .edit_menu("automation-label", |s| Some(&mut editor_mut(s).label)),
                    ),
            );
        }
        _ => {}
    }
    body
}

fn execution(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor) -> El {
    let l = live(s);
    let providers: Vec<&str> = provider_choices()
        .iter()
        .map(|provider| provider_label(*provider))
        .collect();
    let targets = ["Local worktree", "New VM for each run"];
    let provider = Select::new("automation-provider", &providers)
        .appearance(SelectAppearance::Field)
        .width(232.0)
        .current(Some(provider_label(editor.provider)))
        .label("Provider")
        .open(l.automations.menu == Some(Menu::Provider))
        .on_toggle(|s: &mut Workspace| toggle(s, Menu::Provider))
        .on_close(|s: &mut Workspace| live_mut(s).automations.menu = None)
        .on_choose(|s: &mut Workspace, value, _| {
            let provider = provider_choices()
                .into_iter()
                .find(|provider| provider_label(*provider) == value)
                .unwrap_or(AutomationProvider::Codex);
            let state = &mut live_mut(s).automations;
            state.menu = None;
            state.form_error = None;
            if let Some(editor) = &mut state.editor {
                editor.provider = provider;
            }
        })
        .build(k, layers);
    let target = Select::new("automation-target", &targets)
        .appearance(SelectAppearance::Field)
        .width(232.0)
        .current(Some(target_label(editor.target)))
        .label("Execution target")
        .open(l.automations.menu == Some(Menu::Target))
        .on_toggle(|s: &mut Workspace| toggle(s, Menu::Target))
        .on_close(|s: &mut Workspace| live_mut(s).automations.menu = None)
        .on_choose(|s: &mut Workspace, value, _| {
            let target = if value == "New VM for each run" {
                ExecutionTarget::FreshVm
            } else {
                ExecutionTarget::LocalWorktree
            };
            let state = &mut live_mut(s).automations;
            state.menu = None;
            state.form_error = None;
            if let Some(editor) = &mut state.editor {
                editor.target = target;
            }
        })
        .build(k, layers);
    let target_detail = match editor.target {
        ExecutionTarget::LocalWorktree => {
            "Creates an isolated worktree in this project for every run."
        }
        ExecutionTarget::FreshVm => {
            "Creates a new Boat machine for every run. It is never a shared VM."
        }
    };
    let mut body = col()
        .w_full()
        .gap(5.0)
        .child(ui::caption("Execution", k))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(ui::caption("Provider", k))
                        .child(provider),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(ui::caption("Target", k))
                        .child(target),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(ui::caption("Model (optional)", k))
                        .child(
                            ui::field(&editor.model, "Model", "Provider default", k)
                                .key("automation-model")
                                .on_edit(|s: &mut Workspace| &mut editor_mut(s).model)
                                .edit_menu("automation-model", |s| {
                                    Some(&mut editor_mut(s).model)
                                }),
                        ),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(ui::caption("Reasoning effort (optional)", k))
                        .child(
                            ui::field(&editor.effort, "Reasoning effort", "Provider default", k)
                                .key("automation-effort")
                                .on_edit(|s: &mut Workspace| &mut editor_mut(s).effort)
                                .edit_menu("automation-effort", |s| {
                                    Some(&mut editor_mut(s).effort)
                                }),
                        ),
                ),
        )
        .child(
            ui::caption(
                "Model and effort are passed to the provider. Unsupported values fail before the run starts.",
                k,
            )
            .color(k.c.text_faint)
            .wrap(),
        )
        .child(ui::caption(target_detail, k).color(k.c.text_muted).wrap());
    if editor.target == ExecutionTarget::FreshVm
        && l.app.remote.inventory.is_none()
        && !matches!(
            l.app.remote.connection,
            caelum_core::remote::Connection::Loading(_)
        )
    {
        body = body.child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    Button::new("Check Boat connection")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(|s: &mut Workspace| live_mut(s).app.list_machines())
                        .build(k)
                        .key("automation-check-boat"),
                )
                .child(
                    ui::caption(
                        "Saved credentials can be reused without opening Settings.",
                        k,
                    )
                    .color(k.c.text_faint)
                    .truncate()
                    .min_w(0.0),
                ),
        );
    }
    body
}

fn policy(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor) -> El {
    let l = live(s);
    let values = ["Read only", "Write worktree"];
    let select = Select::new("automation-policy", &values)
        .appearance(SelectAppearance::Field)
        .width(232.0)
        .current(Some(editor.policy.label()))
        .label("Permission")
        .open(l.automations.menu == Some(Menu::Policy))
        .on_toggle(|s: &mut Workspace| toggle(s, Menu::Policy))
        .on_close(|s: &mut Workspace| live_mut(s).automations.menu = None)
        .on_choose(|s: &mut Workspace, value, _| {
            let policy = if value == "Write worktree" {
                PolicyChoice::WorktreeWrite
            } else {
                PolicyChoice::ReadOnly
            };
            let state = &mut live_mut(s).automations;
            state.menu = None;
            state.form_error = None;
            if let Some(editor) = &mut state.editor {
                editor.policy = policy;
            }
        })
        .build(k, layers);
    col()
        .w_full()
        .gap(5.0)
        .child(ui::caption("Permission", k))
        .child(select)
        .child(
            ui::caption(editor.policy.detail(), k)
                .color(k.c.text_muted)
                .wrap(),
        )
}

fn toggle(s: &mut Workspace, menu: Menu) {
    let state = &mut live_mut(s).automations;
    state.menu = if state.menu == Some(menu) {
        None
    } else {
        Some(menu)
    };
}
