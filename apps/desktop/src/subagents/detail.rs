use super::drawer::{RowItem, short_model, status_color, status_label};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::{
    EntryKind,
    presentation::{Outcome, Tool, excerpt, latest_assistant_message, now},
};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

const MAX_RECENT_TOOLS: usize = 8;

/// Live detail pane for the selected subagent: header with docked actions,
/// task prompt, recent tool steps, and streaming output.
pub(super) fn view(s: &Workspace, k: &Kit, origin: usize, item: &RowItem) -> El {
    let l = live(s);
    let parent = item.owner_index;
    let ink = status_color(item, k);
    let status = status_label(item);

    let mut meta_parts = vec![item.agent.clone()];
    if let Some(model) = item.model.as_deref() {
        meta_parts.push(short_model(model).to_owned());
    }
    meta_parts.push(status.to_owned());
    if !item.timing.is_empty() {
        meta_parts.push(item.timing.clone());
    }
    let meta = meta_parts.join(" · ");

    let mut actions = row().center_y().gap(4.0);
    if item.session_id.is_some() {
        if item.needs_input {
            let respond_id = item.entry_id.clone();
            actions = actions.child(
                ui::Button::new("Respond")
                    .variant(ButtonVariant::Contrast)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        super::open_child(s, origin, parent, &respond_id, tx)
                    })
                    .build(k)
                    .h(24.0)
                    .px(8.0)
                    .key("subagent-detail-respond"),
            );
        }
        if item.outcome == Outcome::Running {
            let stop_id = item.entry_id.clone();
            actions = actions.child(
                ui::Button::new("Stop")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).app.stop_subagent(parent, &stop_id);
                    })
                    .build(k)
                    .h(24.0)
                    .px(8.0)
                    .key("subagent-detail-stop"),
            );
        }
        let open_id = item.entry_id.clone();
        actions = actions.child(
            ui::Button::new("Open thread")
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    super::open_child(s, origin, parent, &open_id, tx)
                })
                .build(k)
                .h(24.0)
                .px(8.0)
                .key("subagent-detail-open"),
        );
    }

    let header = row()
        .w_full()
        .items_start()
        .gap(8.0)
        .py(2.0)
        .child(
            row()
                .min_w(0.0)
                .grow(1.0)
                .gap(8.0)
                .child(
                    rune::el()
                        .mt(5.0)
                        .size(6.0, 6.0)
                        .radius(3.0)
                        .fill(ink)
                        .a11y_hidden(),
                )
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(1.0)
                        .child(
                            text(&item.description)
                                .font(k.ty.small_medium)
                                .color(k.c.text_base)
                                .wrap(),
                        )
                        .child(ui::caption(meta, k).truncate()),
                ),
        )
        .child(actions);

    let mut body = col().w_full().gap(10.0).py(6.0);

    if !item.prompt.trim().is_empty() {
        body = body.child(
            col()
                .w_full()
                .gap(3.0)
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(ui::tonal_fill(k))
                .child(ui::caption("Task", k))
                .child(
                    text(trimmed_block(&item.prompt, 420))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .wrap()
                        .selectable(true),
                ),
        );
    }

    if !item.error.is_empty() {
        body = body.child(
            col()
                .w_full()
                .gap(3.0)
                .child(ui::caption("Error", k).color(k.c.danger.fg))
                .child(
                    text(&item.error)
                        .font(k.ty.small)
                        .color(k.c.danger.fg)
                        .wrap()
                        .selectable(true),
                ),
        );
    }

    let child_idx = item
        .session_id
        .as_deref()
        .and_then(|id| l.app.subagent_session(parent, id));

    if let Some(child_idx) = child_idx {
        let child = &l.app.sessions[child_idx];
        if item.needs_input
            && let Some(question) = crate::questions::preview(l, child_idx)
        {
            body = body.child(
                col()
                    .w_full()
                    .gap(3.0)
                    .child(ui::caption("Waiting for input", k).color(k.c.warning.fg))
                    .child(text(question).font(k.ty.small).color(k.c.text_base).wrap()),
            );
        }

        let current_now = now();
        let tools: Vec<_> = child
            .conversation
            .entries
            .iter()
            .filter(|e| e.kind() == EntryKind::Tool)
            .rev()
            .take(MAX_RECENT_TOOLS)
            .collect();
        let has_tools = !tools.is_empty();
        if has_tools {
            let mut steps = col().w_full().gap(4.0).child(ui::caption("Activity", k));
            for entry in tools.into_iter().rev() {
                let tool = Tool::from_entry(entry, current_now);
                let dot = match tool.outcome {
                    Outcome::Running => k.c.text_accent,
                    Outcome::Success => k.c.success.fg,
                    Outcome::Failure => k.c.danger.fg,
                    Outcome::Interrupted => k.c.warning.fg,
                    _ => k.c.text_muted,
                };
                let summary = if tool.summary.is_empty() {
                    tool.name.clone()
                } else {
                    format!("{} · {}", tool.name, tool.summary)
                };
                let mut line = row()
                    .w_full()
                    .center_y()
                    .gap(7.0)
                    .child(
                        rune::el()
                            .size(6.0, 6.0)
                            .radius(3.0)
                            .fill(dot)
                            .a11y_hidden(),
                    )
                    .child(
                        text(summary)
                            .font(k.ty.small)
                            .color(if tool.outcome == Outcome::Running {
                                k.c.text_base
                            } else {
                                k.c.text_muted
                            })
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    );
                if !tool.timing.is_empty() {
                    line = line.child(ui::caption(tool.timing, k));
                }
                steps = steps.child(line);
            }
            body = body.child(steps);
        }

        if let Some(latest) = latest_assistant_message(&child.conversation.entries) {
            body = body.child(
                col()
                    .w_full()
                    .gap(3.0)
                    .child(ui::caption("Latest output", k))
                    .child(
                        text(latest)
                            .font(k.ty.small)
                            .color(k.c.text_base)
                            .wrap()
                            .selectable(true),
                    ),
            );
        } else if !item.output.is_empty() {
            body = body.child(
                col()
                    .w_full()
                    .gap(3.0)
                    .child(ui::caption("Output", k))
                    .child(
                        text(trimmed_block(&item.output, 1200))
                            .font(k.ty.small)
                            .color(k.c.text_base)
                            .wrap()
                            .selectable(true),
                    ),
            );
        } else if !has_tools && item.error.is_empty() {
            let status_text = if child.loading() {
                "Loading activity…"
            } else if item.outcome == Outcome::Running {
                "Working…"
            } else {
                "No recorded output."
            };
            body = body.child(ui::caption(status_text, k));
        }
    } else if !item.output.is_empty() {
        body = body.child(
            col()
                .w_full()
                .gap(3.0)
                .child(ui::caption("Output", k))
                .child(
                    text(trimmed_block(&item.output, 1200))
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .wrap()
                        .selectable(true),
                ),
        );
    } else if item.error.is_empty() {
        let fallback = if item.outcome == Outcome::Running {
            "Select to load live activity…"
        } else {
            "No recorded output."
        };
        body = body.child(ui::caption(fallback, k));
    }

    col()
        .key(format!("subagent-detail-{parent}-{}", item.entry_id))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(header)
        .child(
            col()
                .key("subagent-detail-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body)
                .scroll_bar(k),
        )
}

pub(super) fn row_live_hint(s: &Workspace, item: &RowItem) -> Option<(String, bool)> {
    if !item.error.is_empty() {
        return Some((excerpt(&item.error), false));
    }
    if item.needs_input
        && let Some(preview) = item.preview.as_deref()
    {
        return Some((preview.to_owned(), true));
    }
    let l = live(s);
    if item.outcome == Outcome::Running {
        if let Some(child_idx) = item
            .session_id
            .as_deref()
            .and_then(|id| l.app.subagent_session(item.owner_index, id))
        {
            let entries = &l.app.sessions[child_idx].conversation.entries;
            if let Some(running_tool) = entries
                .iter()
                .rev()
                .find(|e| e.kind() == EntryKind::Tool && !e.complete())
            {
                let tool = Tool::from_entry(running_tool, 0);
                let label = if tool.summary.is_empty() {
                    format!("{}…", tool.name)
                } else {
                    format!("{} · {}", tool.name, tool.summary)
                };
                return Some((label, false));
            }
        }
        if let Some(preview) = item.preview.as_deref() {
            return Some((preview.to_owned(), false));
        }
    }
    None
}

fn trimmed_block(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}
