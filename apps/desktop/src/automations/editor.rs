//! Shared setup for new, duplicated and existing automations.
use caelum_core::{automations::ExecutionTarget, remote::Connection};
use caelum_protocol::ProviderChoices;
use rune::{El, Tx, col, el, row, text_input};
use rune_kit::Kit;
use std::rc::Rc;

use super::{
    choices, controls,
    form::{self, Editor, Menu, PolicyChoice, TriggerKind, provider_choices, target_label},
    format::provider as provider_label,
};
use crate::{
    Workspace,
    context::EditMenu,
    live::{Live, live, live_mut},
    select::Select,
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
    let body = col()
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
        .child(field("Prompt", prompt(editor, k), k))
        .child(trigger(s, k, layers, editor, compact))
        .child(ui::divider(k))
        .child(execution(s, k, layers, editor, compact));
    page.child(super::view::scroll(
        "automations-scroll",
        body.pt(if compact { 4. } else { 12. }).pb(4.),
        k,
    ))
    .children(feedback(l, k, editor, barrier).map(|line| line.pb(14.)))
}

fn feedback(l: &Live, k: &Kit, editor: &Editor, barrier: Option<form::Barrier>) -> Option<El> {
    let a = &l.automations;
    let pristine = editor.name.text.trim().is_empty() && editor.prompt.text.trim().is_empty();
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
        return Some(line);
    }
    a.form_error.as_ref().map(|error| {
        ui::caption(error, k)
            .color(k.c.danger.fg)
            .wrap()
            .max_lines(3)
            .help(error)
            .role("alert")
            .key("automation-form-error")
    })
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
            .selection_color(k.selection())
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

const DEFAULT: &str = "Provider default";

fn catalog<'a>(l: &'a Live, editor: &Editor) -> Option<&'a ProviderChoices> {
    let provider = super::application_provider(editor.provider);
    let scope = l
        .automations
        .project
        .as_ref()
        .map(|project| caelum_core::application::Scope {
            provider,
            project: project.clone(),
        });
    scope
        .as_ref()
        .and_then(|scope| l.app.choices.get(scope))
        .or_else(|| {
            l.app
                .choices
                .iter()
                .find(|(s, c)| s.provider == provider && !c.models.is_empty())
                .map(|(_, c)| c)
        })
        .filter(|c| !c.models.is_empty())
}

/// A closed picker only needs the current label. When open, share one lookup
/// across its option handlers and keep saved IDs missing from the catalog.
fn catalog_select<'a>(
    s: &Workspace,
    menu: Menu,
    saved: &'a str,
    options: impl Iterator<Item = (&'a str, &'a str)> + Clone,
    apply: fn(&mut Workspace, &str),
) -> Select {
    let options = std::iter::once((DEFAULT, "")).chain(options);
    let selected = options.clone().find(|&(_, id)| id == saved);
    let current = Some(selected.map_or(saved, |(label, _)| label));
    if live(s).automations.menu != Some(menu) {
        return choices::select(s, menu, &[] as &[&str], current);
    }
    let pairs: Rc<[_]> = options
        .chain(selected.is_none().then_some((saved, saved)))
        .map(|(label, id)| (label.to_owned(), id.to_owned()))
        .collect();
    let labels: Vec<_> = pairs.iter().map(|(label, _)| label.as_str()).collect();
    choices::select(s, menu, &labels, current).on_choose(move |s: &mut Workspace, value, _| {
        let id = pairs
            .iter()
            .find(|(label, _)| label == value)
            .map_or("", |(_, id)| id.as_str());
        apply(s, id);
    })
}

fn choose_model(s: &mut Workspace, id: &str) {
    let l = live(s);
    let Some(editor) = &l.automations.editor else {
        return;
    };
    let effort = editor.effort.text.trim();
    let clear = id.is_empty()
        || (!effort.is_empty()
            && catalog(l, editor)
                .and_then(|c| c.models.iter().find(|m| m.id == id))
                .is_some_and(|m| !m.efforts.iter().any(|e| e.id == effort)));
    let editor = choose(s);
    editor.model.replace_text(id);
    if clear {
        editor.effort.clear();
    }
}

fn model_and_effort(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor) -> (El, El) {
    let effort_input = || {
        ui::field(&editor.effort, "Reasoning effort", DEFAULT, k).edit_menu_changed(
            "automation-effort",
            |s| Some(&mut editor_mut(s).effort),
            changed,
        )
    };
    let Some(catalog) = catalog(live(s), editor) else {
        let model = ui::field(&editor.model, "Model", DEFAULT, k).edit_menu_changed(
            "automation-model",
            |s| Some(&mut editor_mut(s).model),
            changed,
        );
        return (model, effort_input());
    };
    let saved_model = editor.model.text.trim();
    let model = catalog_select(
        s,
        Menu::Model,
        saved_model,
        catalog
            .models
            .iter()
            .map(|m| (m.name.as_str(), m.id.as_str())),
        choose_model,
    )
    .build(k, layers);
    let selected = if saved_model.is_empty() {
        catalog.default_model.as_deref()
    } else {
        Some(saved_model)
    };
    let Some(selected) = selected
        .and_then(|id| catalog.models.iter().find(|m| m.id == id))
        .filter(|m| !m.efforts.is_empty())
    else {
        return (model, effort_input());
    };
    let effort = catalog_select(
        s,
        Menu::Effort,
        editor.effort.text.trim(),
        selected.efforts.iter().map(|e| {
            let label = if e.name.trim().is_empty() {
                &e.id
            } else {
                &e.name
            };
            (label.as_str(), e.id.as_str())
        }),
        |s, id| choose(s).effort.replace_text(id),
    )
    .build(k, layers);
    (model, effort)
}
