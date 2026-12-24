use super::{Status, answer, belongs, has_input, key, scroll_key, submit};
use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    ui,
};
use caelum_protocol::QuestionPrompt;
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use serde_json::Value;

pub fn view(
    s: &Workspace,
    k: &Kit,
    index: usize,
    prompt: &QuestionPrompt,
    padding: f32,
    external: Option<El>,
) -> El {
    let l = live(s);
    let owner = key(prompt);
    let Some(draft) = l.forms.drafts.get(&owner) else {
        return col();
    };
    let checked = answer(prompt, draft);
    let pending = draft.submitting();
    let count = l
        .app
        .questions
        .iter()
        .filter(|p| belongs(p, &l.app.sessions[index]))
        .count();
    let mut fields = col().w_full().gap(12.0).px(4.0).py(4.0).child(
        text(&prompt.title)
            .font(k.ty.ui_medium)
            .color(k.c.text_base)
            .wrap(),
    );
    if let Status::Failed(error) = &draft.status {
        fields = fields.child(
            ui::notice("Couldn't submit answers", error, k)
                .role("alert")
                .key("question-error"),
        );
    }
    for field in &prompt.fields {
        let name = field["key"].as_str().unwrap_or_default();
        if !checked.active.iter().any(|key| key == name) {
            continue;
        }
        let label = field["label"]
            .as_str()
            .or(field["title"].as_str())
            .unwrap_or(name);
        let mut group = col()
            .w_full()
            .gap(6.0)
            .child(text(label).font(k.ty.ui_medium).color(k.c.text_base).wrap());
        if matches!(draft.status, Status::Invalid)
            && let Some(error) = checked.errors.get(name)
        {
            group = group.child(
                ui::caption(error, k)
                    .key(format!("question-validation-{name}"))
                    .color(k.c.danger.fg)
                    .role("alert"),
            );
        }
        if let Some(description) = field["description"].as_str() {
            group = group.child(ui::caption(description, k));
        }
        let multiple = field["type"] == "multiselect";
        let mut choices = col()
            .w_full()
            .gap(4.0)
            .focus_group()
            .role(if multiple { "group" } else { "radiogroup" })
            .label(label);
        let options = if field["type"] == "boolean" {
            vec![
                serde_json::json!({"label":"Yes","value":true}),
                serde_json::json!({"label":"No","value":false}),
            ]
        } else {
            field["options"].as_array().cloned().unwrap_or_default()
        };
        for (i, option) in options.iter().enumerate() {
            if i > 0 {
                choices = choices.child(ui::divider(k));
            }
            let value = option["value"].clone();
            let owner = owner.clone();
            let name = name.to_owned();
            let selected = draft
                .values
                .get(&name)
                .is_some_and(|v| *v == value || v.as_array().is_some_and(|v| v.contains(&value)));
            let label = option["label"]
                .as_str()
                .or(option["value"].as_str())
                .unwrap_or("Answer");

            let indicator = row()
                .size(16.0, 16.0)
                .center()
                .radius(if multiple { 4.0 } else { 8.0 })
                .fill(if selected {
                    k.alpha(k.c.text_accent, 0.16)
                } else {
                    rune::Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if selected {
                        k.c.text_accent
                    } else {
                        k.c.border_strong
                    },
                )
                .children(selected.then(|| {
                    if multiple {
                        rune::icon(k.glyph.check_small, 11.0).color(k.c.text_accent)
                    } else {
                        rune::el().size(6.0, 6.0).radius(3.0).fill(k.c.text_accent)
                    }
                }))
                .a11y_hidden();

            let choice = k
                .interactive(
                    row()
                        .w_full()
                        .min_h(40.0)
                        .px(10.0)
                        .py(8.0)
                        .gap(10.0)
                        .center_y()
                        .child(indicator)
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(label)
                                        .font(if selected { k.ty.ui_medium } else { k.ty.ui })
                                        .color(k.c.text_base)
                                        .wrap(),
                                )
                                .children(
                                    option["description"]
                                        .as_str()
                                        .map(|description| ui::caption(description, k)),
                                ),
                        ),
                )
                .role(if multiple { "checkbox" } else { "radio" })
                .label(label)
                .checked(selected)
                .disabled(pending)
                .focusable(!pending)
                .focus_selected(selected)
                .focus_ring(1.5, 0.0, k.c.border_focus)
                .on_press(move |s: &mut Workspace| {
                    let Some(draft) = live_mut(s).forms.drafts.get_mut(&owner) else {
                        return;
                    };
                    if draft.submitting() {
                        return;
                    }
                    if multiple {
                        let mut values = draft
                            .values
                            .get(&name)
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        if values.contains(&value) {
                            values.retain(|v| v != &value);
                        } else {
                            values.push(value.clone());
                        }
                        draft.values.insert(name.clone(), Value::Array(values));
                    } else {
                        draft.values.insert(name.clone(), value.clone());
                        draft.editors.get_mut(&name).unwrap().clear();
                    }
                })
                .key(format!(
                    "question-{}-{}-{i}",
                    prompt.request_id,
                    field["key"].as_str().unwrap_or_default()
                ))
                .radius(6.0);
            let choice = if selected {
                choice.fill(k.alpha(k.c.text_accent, 0.10))
            } else {
                choice
            };
            choices = choices.child(choice);
        }
        if !options.is_empty() {
            group = group.child(choices);
        }
        if field["type"] == "external" {
            if let Some(url) = field["url"]
                .as_str()
                .filter(|v| v.starts_with("https://") || v.starts_with("http://"))
            {
                let url = url.to_owned();
                group = group.child(
                    ui::Button::new("Open link")
                        .icon(&ui::EXTERNAL)
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(move |_: &mut Workspace, tx| {
                            let _ = tx.open_url(&url);
                        })
                        .build(k)
                        .key(format!(
                            "question-external-{}-{}",
                            prompt.request_id,
                            field["key"].as_str().unwrap_or_default()
                        )),
                );
            }
        } else if has_input(field) {
            let owner = owner.clone();
            let name = name.to_owned();
            let submit_prompt = prompt.clone();
            let input = ui::field(
                &draft.editors[&name],
                if field["custom"] == true {
                    "Custom answer"
                } else {
                    label
                },
                if field["custom"] == true {
                    "Other answer…"
                } else {
                    "Your answer…"
                },
                k,
            )
            .disabled(pending)
            .edit_menu(
                format!("question-input-{}-{name}", prompt.request_id),
                move |s| {
                    live_mut(s)
                        .forms
                        .drafts
                        .get_mut(&owner)?
                        .editors
                        .get_mut(&name)
                },
            )
            .on_input_key(crate::on_key)
            .on_submit(move |s: &mut Workspace, tx| submit(s, &submit_prompt, false, tx));
            group = group.child(if pending { input.inert() } else { input });
        }
        fields = fields.child(group);
    }
    let pane = rune::memo::window_layout("main-pane").map_or(700.0, |r| r[3]);
    let height = (pane - 148.0 - (pane * 0.3).max(140.0)).clamp(100.0, 420.0);
    let position = draft.position.clone();
    let restored = l.forms.shown.as_ref() == Some(&(index, owner));
    let submit_prompt = prompt.clone();
    let dismiss = prompt.clone();
    let submit_label = if pending {
        "Sending…"
    } else if matches!(draft.status, Status::Failed(_)) {
        "Retry answers"
    } else {
        "Submit answers"
    };
    let mut shortcuts = ui::shortcut("⌘↵ Submit · Esc Dismiss");
    if rune::memo::window_layout_with("question-shortcuts", |r| r[2])
        .is_some_and(|width| rune::text::measure(&shortcuts, &[], k.ty.small, None).0 > width)
    {
        shortcuts = ui::shortcut("⌘↵ Submit");
    }
    ui::composer_dock(
        s,
        col()
            .key("question-composer")
            .focusable(pending || matches!(draft.status, Status::Failed(_)))
            .tab_index(-1)
            .role("form")
            .label("Answer agent question")
            .focus_return(l.composer_key(index))
            .children(external.map(|bar| {
                col()
                    .w_full()
                    .gap(6.0)
                    .pb(6.0)
                    .child(bar)
                    .child(ui::divider(k).opacity(0.5))
            }))
            .children(crate::split::composer_target_bar(s, k))
            .children((count > 1).then(|| {
                col()
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .justify_end()
                            .px(4.0)
                            .pb(8.0)
                            .child(
                                text(format!("{count} pending"))
                                    .font(k.ty.small)
                                    .color(k.c.warning.fg)
                                    .px(6.0)
                                    .py(1.0)
                                    .radius(4.0)
                                    .fill(k.alpha(k.c.warning.fg, 0.14))
                                    .key("question-count"),
                            ),
                    )
                    .child(ui::divider(k).opacity(0.5).mb(6.0))
            }))
            .child(
                col()
                    .key(scroll_key(index, prompt))
                    .w_full()
                    .max_h(height)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .on_scroll_offset(move |at| {
                        if restored {
                            position.set(at);
                        }
                    })
                    .child(fields)
                    .scroll_bar(k),
            )
            .child(ui::divider(k).opacity(0.5).mt(8.0).mb(8.0))
            .child(
                row()
                    .key("question-actions")
                    .w_full()
                    .center_y()
                    .justify_between()
                    .gap(8.0)
                    .min_h(32.0)
                    .child(
                        ui::caption(shortcuts, k)
                            .key("question-shortcuts")
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(
                        row()
                            .center_y()
                            .gap(6.0)
                            .child(
                                ui::Button::new(
                                    if matches!(
                                        draft.status,
                                        Status::Submitting { dismiss: true, .. }
                                    ) {
                                        "Dismissing…"
                                    } else {
                                        "Dismiss"
                                    },
                                )
                                .variant(ButtonVariant::GhostMuted)
                                .disabled(
                                    pending
                                        || !crate::remote::native::project_ready(
                                            l,
                                            &prompt.project_path,
                                        ),
                                )
                                .on_press_tx(move |s: &mut Workspace, tx| {
                                    submit(s, &dismiss, true, tx)
                                })
                                .build(k)
                                .key(format!("question-dismiss-{}", prompt.request_id))
                                .help("Dismiss this question · Escape"),
                            )
                            .child(
                                ui::Button::new(submit_label)
                                    .variant(ButtonVariant::Contrast)
                                    .disabled(
                                        pending
                                            || !crate::remote::native::project_ready(
                                                l,
                                                &prompt.project_path,
                                            ),
                                    )
                                    .on_press_tx(move |s: &mut Workspace, tx| {
                                        submit(s, &submit_prompt, false, tx)
                                    })
                                    .build(k)
                                    .key(format!("question-submit-{}", prompt.request_id))
                                    .help(ui::shortcut("Submit answers · ⌘Enter")),
                            ),
                    ),
            ),
        padding,
        k,
    )
}
