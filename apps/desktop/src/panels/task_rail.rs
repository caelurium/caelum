use std::collections::HashSet;

use caelum_core::application::{TaskRail, TaskStep, TaskStepStatus};
use rune::{El, TextEdit, TextStyle, col, icon, row, text, text_input};
use rune_kit::{ButtonVariant, Kit, glyphs};

use crate::context::EditMenu;
use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

#[derive(Default)]
pub struct State {
    pub expanded: HashSet<usize>,
    pub steering: Option<(usize, String, TextEdit)>,
    last_tick_second: Option<u64>,
}

/// Schedules a 1-second wakeup only while a visible elapsed time is ticking.
pub fn poll(live: &mut crate::live::Live, tx: &mut rune::Tx) -> bool {
    if live.panels.screen != crate::panels::Screen::Conversation || live.panels.overlay().is_some()
    {
        live.task_rail.last_tick_second = None;
        return false;
    }
    let mut active = false;
    if let Some(index) = live.app.selected {
        active |= is_ticking(live, index);
    }
    if let Some(crate::split::SecondaryPane::Session(index)) = live.split.visible_secondary()
        && live.split.is_visible(live.window_width.get())
    {
        active |= is_ticking(live, *index);
    }
    if !active {
        live.task_rail.last_tick_second = None;
        return false;
    }
    let now_sec = caelum_core::application::presentation::now() / 1_000;
    tx.wake_after(std::time::Duration::from_secs(1));
    if live.task_rail.last_tick_second != Some(now_sec) {
        live.task_rail.last_tick_second = Some(now_sec);
        true
    } else {
        false
    }
}

fn is_ticking(live: &crate::live::Live, index: usize) -> bool {
    live.app.sessions.get(index).is_some_and(|session| {
        let rail = &session.conversation.tasks;
        let ticking = |step: &TaskStep| {
            step.status == TaskStepStatus::InProgress
                && step.started_at.is_some()
                && step.ended_at.is_none()
        };
        session.working()
            && rail.is_visible()
            && if live.task_rail.expanded.contains(&index) {
                rail.steps.iter().any(ticking)
            } else {
                rail.active_step().is_some_and(ticking)
            }
    })
}

pub fn task_rail(s: &Workspace, k: &Kit, index: usize, padding: f32, split: bool) -> Option<El> {
    let l = live(s);
    let session = l.app.sessions.get(index)?;
    let rail = &session.conversation.tasks;
    if !rail.is_visible() {
        return None;
    }

    let prefix = if split { "split" } else { "live" };
    let expanded = l.task_rail.expanded.contains(&index);
    let working = session.working();
    let now = caelum_core::application::presentation::now();
    let done = rail.done_count();
    let total = rail.total_count();
    let finished = rail.all_finished();
    let active = rail.active_step();
    let summary_title = if finished {
        "All steps completed".to_owned()
    } else if let Some(step) = active {
        step.title.clone()
    } else {
        "Execution plan".to_owned()
    };
    let active_elapsed = active
        .and_then(|step| step.elapsed_ms(now, working))
        .map(format_elapsed);

    let progress_fraction = if total > 0 {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let header_trigger = k
        .interactive(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .px(8.0)
                .py(5.0)
                .radius(6.0)
                .child(status_indicator(
                    if finished {
                        TaskStepStatus::Done
                    } else if rail.has_running_step() {
                        TaskStepStatus::InProgress
                    } else {
                        TaskStepStatus::Pending
                    },
                    k,
                ))
                .child(
                    text(format!("{done}/{total} done"))
                        .font(k.ty.mono)
                        .color(if finished {
                            k.c.success.fg
                        } else {
                            k.c.text_muted
                        })
                        .px(5.0)
                        .py(1.0)
                        .radius(4.0)
                        .fill(k.c.layer_03),
                )
                .child(
                    text(summary_title)
                        .font(k.ty.small_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children(
                    active_elapsed
                        .map(|elapsed| text(elapsed).font(k.ty.mono).color(k.c.text_faint)),
                )
                .child(
                    row()
                        .w(40.0)
                        .h(4.0)
                        .radius(2.0)
                        .fill(k.c.layer_03)
                        .clip_rounded(2.0)
                        .a11y_hidden()
                        .children((progress_fraction > 0.0).then(|| {
                            rune::el()
                                .w_frac(progress_fraction)
                                .min_w(2.0)
                                .h_full()
                                .fill(if finished {
                                    k.c.success.fg
                                } else {
                                    k.c.text_accent
                                })
                        })),
                )
                .child(ui::disclosure(expanded, k)),
        )
        .key(format!("{prefix}-task-rail-toggle-{index}"))
        .role("button")
        .label(format!("Task rail: {done} of {total} done"))
        .expanded(expanded)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            if !l.task_rail.expanded.remove(&index) {
                l.task_rail.expanded.insert(index);
            } else if l
                .task_rail
                .steering
                .as_ref()
                .is_some_and(|(i, _, _)| *i == index)
            {
                l.task_rail.steering = None;
            }
        });

    let header = row()
        .w_full()
        .center_y()
        .gap(4.0)
        .child(header_trigger)
        .children(finished.then(|| {
            quiet_button(&glyphs::CLOSE, "Dismiss completed plan")
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    let now = caelum_core::application::presentation::now();
                    if let Some(session) = l.app.sessions.get_mut(index) {
                        session.conversation.tasks.dismiss(now);
                    }
                    l.task_rail.expanded.remove(&index);
                    if l.task_rail
                        .steering
                        .as_ref()
                        .is_some_and(|(i, _, _)| *i == index)
                    {
                        l.task_rail.steering = None;
                    }
                })
                .build(k)
                .key(format!("{prefix}-task-rail-dismiss-{index}"))
        }));

    let mut card = col()
        .w_full()
        .max_w(840.0)
        .px(4.0)
        .py(3.0)
        .gap(4.0)
        .radius(8.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(header);

    if expanded {
        let mut list = col().w_full().px(4.0).pb(4.0).gap(2.0);
        for step in &rail.steps {
            list = list.child(step_row(s, k, index, prefix, step, working, now));
        }
        card = card.child(ui::divider(k)).child(list);
    }

    Some(
        col()
            .key(format!("{prefix}-task-rail-{index}"))
            .role("region")
            .label("Live task rail")
            .w_full()
            .items_center()
            .px(padding)
            .pt(8.0)
            .pb(4.0)
            .child(card),
    )
}

fn step_row(
    s: &Workspace,
    k: &Kit,
    index: usize,
    prefix: &str,
    step: &TaskStep,
    working: bool,
    now: u64,
) -> El {
    let l = live(s);
    let can_steer = step.status == TaskStepStatus::Pending;
    let steering_open = l
        .task_rail
        .steering
        .as_ref()
        .is_some_and(|(i, id, _)| *i == index && id == &step.id);
    let elapsed = step.elapsed_ms(now, working).map(format_elapsed);

    let title_color = match step.status {
        TaskStepStatus::Skipped => k.c.text_faint,
        TaskStepStatus::Failed => k.c.danger.fg,
        TaskStepStatus::InProgress => k.c.text_base,
        TaskStepStatus::Done | TaskStepStatus::Pending => k.c.text_muted,
    };

    let base_row = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .px(6.0)
        .py(4.0)
        .radius(6.0)
        .child(status_indicator(step.status, k))
        .child(
            text(&step.title)
                .font(if step.status == TaskStepStatus::InProgress {
                    k.ty.small_medium
                } else {
                    k.ty.small
                })
                .color(title_color)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .children(can_steer.then(|| {
            text(if steering_open {
                "Steer"
            } else {
                "Edit / skip"
            })
            .font(TextStyle::new(10.5, 450.0))
            .color(k.c.text_faint)
        }))
        .children(elapsed.map(|dur| text(dur).font(k.ty.mono).color(k.c.text_faint)));

    let step_id = step.id.clone();
    let row_el = if can_steer {
        k.interactive(base_row)
            .key(format!("{prefix}-task-step-{index}-{}", step.id))
            .role("button")
            .label(format!("Steer pending step: {}", step.title))
            .expanded(steering_open)
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                let already = l
                    .task_rail
                    .steering
                    .as_ref()
                    .is_some_and(|(i, id, _)| *i == index && id == &step_id);
                if already {
                    l.task_rail.steering = None;
                } else {
                    let mut edit = TextEdit::new("");
                    edit.focused = true;
                    l.task_rail.steering = Some((index, step_id.clone(), edit));
                }
            })
    } else {
        base_row.key(format!("{prefix}-task-step-{index}-{}", step.id))
    };

    if !steering_open {
        return row_el;
    }

    let Some((_, _, edit)) = l.task_rail.steering.as_ref() else {
        return row_el;
    };
    let can_send_note = !edit.text.trim().is_empty();
    let step_for_note = step.clone();
    let step_for_skip = step.clone();

    let steer_bar = row()
        .w_full()
        .pl(22.0)
        .pr(6.0)
        .py(4.0)
        .gap(6.0)
        .center_y()
        .child(
            text_input(edit, k.ty.small)
                .single_line()
                .label("Steering note")
                .placeholder("Add note for this step…", k.c.text_muted)
                .color(k.c.text_base)
                .selection_color(k.selection())
                .grow(1.0)
                .min_w(0.0)
                .h(26.0)
                .px(8.0)
                .py(4.0)
                .radius(6.0)
                .fill(k.c.bg_base)
                .border(1.0, k.c.border_base)
                .edit_menu(
                    format!("{prefix}-task-steer-input-{index}-{}", step.id),
                    |s| live_mut(s).task_rail.steering.as_mut().map(|(_, _, e)| e),
                ),
        )
        .child(
            Button::new("Queue note")
                .variant(ButtonVariant::Outline)
                .disabled(!can_send_note)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    let note = l
                        .task_rail
                        .steering
                        .as_ref()
                        .map(|(_, _, e)| e.text.trim().to_owned())
                        .unwrap_or_default();
                    if note.is_empty() {
                        return;
                    }
                    let prompt = TaskRail::steering_note_prompt(&step_for_note, &note);
                    l.task_rail.steering = None;
                    l.schedule();
                    l.app.send(index, prompt);
                })
                .build(k)
                .h(26.0)
                .px(8.0)
                .key(format!("{prefix}-task-steer-note-{index}-{}", step.id)),
        )
        .child(
            Button::new("Skip step")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    let prompt = TaskRail::steering_skip_prompt(&step_for_skip);
                    l.task_rail.steering = None;
                    l.schedule();
                    l.app.send(index, prompt);
                })
                .build(k)
                .h(26.0)
                .px(8.0)
                .key(format!("{prefix}-task-steer-skip-{index}-{}", step.id)),
        );

    col().w_full().gap(2.0).child(row_el).child(steer_bar)
}

fn status_indicator(status: TaskStepStatus, k: &Kit) -> El {
    match status {
        TaskStepStatus::Done => icon(&glyphs::CHECK, 11.0)
            .color(k.c.success.fg)
            .a11y_hidden(),
        TaskStepStatus::InProgress => row()
            .size(11.0, 11.0)
            .center()
            .radius(5.5)
            .fill(k.alpha(k.c.text_accent, 0.2))
            .a11y_hidden()
            .child(rune::el().size(5.0, 5.0).radius(2.5).fill(k.c.text_accent)),
        TaskStepStatus::Failed => rune::el()
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(k.c.danger.fg)
            .a11y_hidden(),
        TaskStepStatus::Skipped => rune::el()
            .w(8.0)
            .h(2.0)
            .radius(1.0)
            .fill(k.c.text_faint)
            .a11y_hidden(),
        TaskStepStatus::Pending => rune::el()
            .size(8.0, 8.0)
            .radius(4.0)
            .border(1.25, k.c.border_strong)
            .a11y_hidden(),
    }
}

fn format_elapsed(ms: u64) -> String {
    let secs = ms / 1_000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3_600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3_600, (secs % 3_600) / 60)
    }
}
