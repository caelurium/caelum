//! Shared setup for new, duplicated and existing automations.
use caelum_core::{automations::ExecutionTarget, remote::Connection};
use rune::{El, Tx, col, el, row, text_input};
use rune_kit::Kit;

use super::{
    choices, controls,
    form::{self, Editor, Menu, PolicyChoice, TriggerKind, provider_choices, target_label},
    format::provider as provider_label,
};
use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    ui::{self, Button},
};

pub(super) fn view(
    s: &Workspace,
    k: &Kit,
    layers: &mut Vec<El>,
    editor: &Editor,
    compact: bool,
) -> El {
    let l = live(s);
    let a = &l.automations;
    let barrier = form::barrier(l, a.project.as_deref().unwrap_or(""), editor);
    let editing = editor.id.is_some();
    let (title, action, label) = if editing {
        ("Edit automation", "Save", "Save changes")
    } else {
        ("New automation", "Create", "Create automation")
    };
    let header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(super::view::title(title, compact, k))
        .child(el().min_w(0.).grow(1.))
        .child(
            controls::secondary(Button::new("Cancel").on_press_tx(super::cancel_editor), k)
                .key("automation-cancel"),
        )
        .child(
            controls::primary(
                Button::new(action).on_press_tx(super::save),
                barrier.is_some(),
                k,
            )
            .label(label)
            .help(format!("{label} ({})", ui::shortcut("⌘S")))
            .key("automation-save"),
        );
    let page = col()
        .key("automation-editor")
        .w_full()
        .max_w(720.)
        .grow(1.)
        .min_h(0.)
        .gap(12.)
        .role("form")
        .label(title)
        .child(header);
    let pristine = editor.name.text.trim().is_empty() && editor.prompt.text.trim().is_empty();
    let mut feedback = None;
    if let Some(gate) = barrier.filter(|g| !g.validation || !pristine) {
        let mut line = row().w_full().gap(8.).center_y().child(
            ui::caption(&gate.message, k)
                .wrap()
                .min_w(0.)
                .grow(1.)
                .max_lines(3)
                .help(&gate.message)
                .color(if gate.danger {
                    k.c.danger.fg
                } else {
                    k.c.text_muted
                })
                .role(if gate.danger { "alert" } else { "status" })
                .key("automation-barrier"),
        );
        if !gate.validation
            && editor.target == ExecutionTarget::FreshVm
            && a.project.is_some()
            && l.app.remote.inventory.is_none()
            && !matches!(l.app.remote.connection, Connection::Loading(_))
        {
            line = line.child(
                controls::secondary(
                    Button::new("Check Boat connection")
                        .on_press(|s: &mut Workspace| live_mut(s).app.list_machines()),
                    k,
                )
                .key("automation-check-boat"),
            );
        }
        feedback = Some(line);
    } else if let Some(error) = &a.form_error {
        feedback = Some(
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .wrap()
                .max_lines(3)
                .help(error)
                .role("alert")
                .key("automation-form-error"),
        );
    }
    let task = col()
        .w_full()
        .gap(if compact { 10. } else { 18. })
        .child(choices::fields(s, k, layers, editor))
        .child(field(
            "Name",
            ui::field(
                &editor.name,
                "Automation name",
                "Nightly dependency audit",
                k,
            )
            .edit_menu_changed(
                "automation-name",
                |s| Some(&mut editor_mut(s).name),
                changed,
            ),
            k,
        ))
        .child(field("Prompt", prompt(editor, k), k));
    let trigger = trigger(s, k, layers, editor, compact);
    let execution = execution(s, k, layers, editor, compact);
    let body = task.child(trigger).child(ui::divider(k)).child(execution);
    page.child(super::view::scroll(
        "automations-scroll",
        body.pt(if compact { 4. } else { 12. }).pb(4.),
        k,
    ))
    .children(feedback.map(|line| line.pb(14.)))
}

fn editor_mut(s: &mut Workspace) -> &mut Editor {
    live_mut(s)
        .automations
        .editor
        .as_mut()
        .expect("mounted automation editor")
}

fn changed(s: &mut Workspace, _: &mut Tx) {
    live_mut(s).automations.form_error = None;
}

fn choose(s: &mut Workspace) -> &mut Editor {
    let a = &mut live_mut(s).automations;
    a.menu = None;
    a.form_error = None;
    editor_mut(s)
}

pub(super) fn field(label: &str, input: El, k: &Kit) -> El {
    col()
        .min_w(0.)
        .grow(1.)
        .gap(4.)
        .child(ui::caption(label, k).truncate())
        .child(input)
}

fn prompt(editor: &Editor, k: &Kit) -> El {
    rune::auto_grow(
        text_input(&editor.prompt, k.ty.ui.lh(20.))
            .label("Automation prompt")
            .placeholder(
                "Describe the task and the result you expect…",
                k.c.text_muted,
            )
            .color(k.c.text_base)
            .selection_color(crate::theme::selection(k))
            .w_full()
            .min_h(64.)
            .edit_menu_changed(
                "automation-prompt-input",
                |s| Some(&mut editor_mut(s).prompt),
                changed,
            )
            .on_input_key(crate::on_key),
        3,
        10,
    )
    .key("automation-prompt")
    .min_h(82.)
    .px(10.)
    .py(8.)
    .radius(7.)
    .fill(k.c.bg_base)
    .border(
        1.,
        if editor.prompt.focused {
            k.c.border_focus
        } else {
            k.c.border_base
        },
    )
}

fn trigger(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor, compact: bool) -> El {
    let gap = if compact { 8. } else { 12. };
    let values = TriggerKind::ALL.map(TriggerKind::label);
    let select = choices::select(s, Menu::Trigger, &values, Some(editor.trigger.label()))
        .on_choose(|s: &mut Workspace, value, _| {
            if let Some(kind) = TriggerKind::ALL.into_iter().find(|v| v.label() == value) {
                choose(s).trigger = kind;
            }
        })
        .build(k, layers)
        .help(editor.trigger.detail());
    let controls = row()
        .key("automation-trigger-row")
        .w_full()
        .gap(gap)
        .child(field("Trigger", select, k));
    match editor.trigger {
        TriggerKind::Cron => {
            let schedule = &editor.schedule;
            let repeat = choices::select(
                s,
                Menu::Repeat,
                &super::schedule::options(),
                Some(schedule.repeat),
            )
            .on_choose(|s: &mut Workspace, value, _| {
                choose(s).schedule.select(value);
            })
            .build(k, layers);
            let (label, key, placeholder) = if schedule.custom() {
                ("Cron (UTC)", "automation-cron", "0 9 * * 1-5")
            } else {
                ("Time (UTC)", "automation-time", "09:00")
            };
            let input = ui::field(&schedule.input, label, placeholder, k).edit_menu_changed(
                key,
                |s| Some(&mut editor_mut(s).schedule.input),
                changed,
            );
            let controls =
                controls.child(field("Repeat", repeat, k).key("automation-repeat-field"));
            if schedule.custom() {
                col()
                    .key("automation-custom-cron")
                    .w_full()
                    .gap(10.)
                    // Keep Repeat in the same column when the cron input moves
                    // below it, so the menu still clears the header actions.
                    .child(controls.child(el().min_w(0.).grow(1.)))
                    .child(field(
                        "Cron (UTC) · Minute, hour, day, month, weekday",
                        input,
                        k,
                    ))
            } else {
                controls.child(field(label, input, k).key("automation-time-field"))
            }
        }
        TriggerKind::IssueLabeled => controls.child(
            field(
                "Issue label",
                ui::field(&editor.label, "Issue label", "automation", k).edit_menu_changed(
                    "automation-label",
                    |s| Some(&mut editor_mut(s).label),
                    changed,
                ),
                k,
            )
            .key("automation-issue-field"),
        ),
        _ => controls,
    }
}

fn execution(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor, compact: bool) -> El {
    let gap = if compact { 8. } else { 12. };
    let providers = provider_choices().map(provider_label);
    let provider = choices::select(
        s,
        Menu::Provider,
        &providers,
        Some(provider_label(editor.provider)),
    )
    .on_choose(|s: &mut Workspace, value, _| {
        if let Some(provider) = provider_choices()
            .into_iter()
            .find(|p| provider_label(*p) == value)
        {
            let e = choose(s);
            if e.provider != provider {
                e.provider = provider;
                e.model.clear();
                e.effort.clear();
            }
        }
    })
    .build(k, layers);
    let targets = [ExecutionTarget::LocalWorktree, ExecutionTarget::FreshVm];
    let target = choices::select(
        s,
        Menu::Target,
        &targets.map(target_label),
        Some(target_label(editor.target)),
    )
    .display(super::format::target(editor.target))
    .on_choose(move |s: &mut Workspace, value, _| {
        if let Some(target) = targets.into_iter().find(|t| target_label(*t) == value) {
            choose(s).target = target;
        }
    })
    .build(k, layers);
    let policies = [PolicyChoice::ReadOnly, PolicyChoice::WorktreeWrite];
    let policy = choices::select(
        s,
        Menu::Policy,
        &policies.map(PolicyChoice::label),
        Some(editor.policy.label()),
    )
    .on_choose(move |s: &mut Workspace, value, _| {
        if let Some(policy) = policies.into_iter().find(|p| p.label() == value) {
            choose(s).policy = policy;
        }
    })
    .build(k, layers)
    .help(editor.policy.detail());
    let (model_control, effort_control) = model_and_effort(s, k, layers, editor);
    col()
        .w_full()
        .gap(12.)
        .child(
            row()
                .w_full()
                .gap(gap)
                .child(field("Provider", provider, k))
                .child(field("Target", target, k))
                .child(field("Permission", policy, k)),
        )
        .child(
            row()
                .w_full()
                .gap(gap)
                .child(field("Model", model_control, k))
                .child(field("Reasoning effort", effort_control, k)),
        )
}

fn model_and_effort(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor) -> (El, El) {
    const DEFAULT: &str = "Provider default";

    fn options(
        saved: &str,
        catalog: impl Iterator<Item = (String, String)>,
    ) -> (Vec<(String, String)>, Vec<String>, usize) {
        let mut items = vec![(DEFAULT.into(), String::new())];
        items.extend(catalog);
        let index = items
            .iter()
            .position(|(_, id)| id == saved)
            .unwrap_or_else(|| {
                items.push((saved.to_owned(), saved.to_owned()));
                items.len() - 1
            });
        let labels = items.iter().map(|(label, _)| label.clone()).collect();
        (items, labels, index)
    }

    let l = live(s);
    let provider = super::application_provider(editor.provider);
    let scope = l
        .automations
        .project
        .as_ref()
        .map(|project| caelum_core::application::Scope {
            provider,
            project: project.clone(),
        });
    let catalog = scope
        .as_ref()
        .and_then(|scope| l.app.choices.get(scope))
        .or_else(|| {
            l.app
                .choices
                .iter()
                .find(|(s, c)| s.provider == provider && !c.models.is_empty())
                .map(|(_, c)| c)
        });
    let Some(catalog) = catalog.filter(|c| !c.models.is_empty()) else {
        let model = ui::field(&editor.model, "Model", DEFAULT, k).edit_menu_changed(
            "automation-model",
            |s| Some(&mut editor_mut(s).model),
            changed,
        );
        let effort = ui::field(&editor.effort, "Reasoning effort", DEFAULT, k).edit_menu_changed(
            "automation-effort",
            |s| Some(&mut editor_mut(s).effort),
            changed,
        );
        return (model, effort);
    };
    let saved_model = editor.model.text.trim();
    let (model_pairs, model_labels, index) = options(
        saved_model,
        catalog
            .models
            .iter()
            .map(|m| (m.name.clone(), m.id.clone())),
    );
    let current_model_label = model_labels[index].as_str();
    let catalog_models = catalog.models.clone();
    let model_control = choices::select(s, Menu::Model, &model_labels, Some(current_model_label))
        .on_choose(move |s: &mut Workspace, value, _| {
            let e = choose(s);
            let id = model_pairs
                .iter()
                .find(|(label, _)| label == value)
                .map(|(_, id)| id.as_str())
                .unwrap_or_default();
            e.model.replace_text(id.to_owned());
            let allowed = catalog_models
                .iter()
                .find(|m| m.id == id)
                .map(|m| &m.efforts);
            let effort = e.effort.text.trim();
            if id.is_empty()
                || (!effort.is_empty()
                    && allowed.is_some_and(|list| !list.iter().any(|x| x.id == effort)))
            {
                e.effort.clear();
            }
        })
        .build(k, layers);
    let selected_model = if saved_model.is_empty() {
        catalog
            .default_model
            .as_deref()
            .and_then(|id| catalog.models.iter().find(|m| m.id == id))
    } else {
        catalog.models.iter().find(|m| m.id == saved_model)
    };
    let saved_effort = editor.effort.text.trim();
    let effort_control =
        if let Some(efforts) = selected_model.map(|m| &m.efforts).filter(|e| !e.is_empty()) {
            let (items, labels, index) = options(
                saved_effort,
                efforts.iter().map(|e| {
                    let label = if e.name.trim().is_empty() {
                        &e.id
                    } else {
                        &e.name
                    };
                    (label.clone(), e.id.clone())
                }),
            );
            let current = labels[index].as_str();
            choices::select(s, Menu::Effort, &labels, Some(current))
                .on_choose(move |s: &mut Workspace, value, _| {
                    let id = items
                        .iter()
                        .find(|(label, _)| label == value)
                        .map(|(_, id)| id.as_str())
                        .unwrap_or_default();
                    choose(s).effort.replace_text(id.to_owned());
                })
                .build(k, layers)
        } else {
            ui::field(&editor.effort, "Reasoning effort", DEFAULT, k).edit_menu_changed(
                "automation-effort",
                |s| Some(&mut editor_mut(s).effort),
                changed,
            )
        };
    (model_control, effort_control)
}
