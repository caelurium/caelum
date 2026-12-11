use caelum_core::application::TurnLatencyBreakdown;
use rune::{Color, El, col, row, text};
use rune_kit::Kit;

use crate::live::{live, live_mut};
use crate::{Workspace, ui};

pub fn disclosure(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    row_id: &str,
    details: &str,
    has_duration: bool,
) -> (El, Option<El>) {
    let key = format!("output-details-{index}-{row_id}");
    if !has_duration {
        return (
            text(details)
                .key(key)
                .font(k.ty.small)
                .color(k.c.text_muted),
            None,
        );
    }
    let target = (index, row_id.to_owned());
    let close_target = target.clone();
    let prefix = if live(s).app.selected == Some(index) {
        "live"
    } else {
        "split"
    };
    let open = live(s).panels.expanded_timings.contains(&target);
    let trigger = k
        .interactive(
            text(details)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .px(4.0)
                .py(1.0)
                .radius(4.0)
                .fill(if open { k.c.hover } else { Color::TRANSPARENT }),
        )
        .key(key.clone())
        .role("button")
        .label(details)
        .help("Toggle turn timing")
        .expanded(open)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_key(move |s: &mut Workspace, ev, _| {
            ev.key == rune::Key::Escape && live_mut(s).panels.expanded_timings.remove(&close_target)
        })
        .on_press_tx(move |s: &mut Workspace, tx| {
            let l = live_mut(s);
            if let (Some(row), Some(viewport)) = (
                rune::memo::window_layout(&key),
                rune::memo::window_layout(&format!("{prefix}-transcript-{index}")),
            ) {
                tx.scroll_key_to(key.clone(), row[1] - viewport[1]);
            }
            let expanded = &mut l.panels.expanded_timings;
            if !expanded.remove(&target) {
                expanded.insert(target.clone());
            }
        });
    if !open {
        return (trigger, None);
    }
    let width = rune::memo::window_layout(&format!("{prefix}-transcript-{index}"))
        .or_else(|| rune::memo::window_layout("main-pane"))
        .map_or(360.0, |rect| rect[2]);
    let width = (width - 24.0).clamp(220.0, 360.0);
    let timing = live(s).app.sessions[index]
        .conversation
        .turn_latency_at(position)
        .map_or_else(
            || ui::caption("Phase timing unavailable", k),
            |measured| breakdown_view(&measured, k, width),
        );
    (
        trigger,
        Some(timing.key(format!("turn-timing-{index}-{row_id}"))),
    )
}

fn breakdown_view(breakdown: &TurnLatencyBreakdown, k: &Kit, width: f32) -> El {
    let active_label = caelum_core::application::presentation::duration(breakdown.active_ms);
    let subtitle = if breakdown.user_wait_ms > 0 {
        format!(
            "{active_label} active · {} waiting on user",
            caelum_core::application::presentation::duration(breakdown.user_wait_ms)
        )
    } else {
        format!("{active_label} active")
    };
    let mut content = col()
        .w_full()
        .max_w(width)
        .min_w(0.0)
        .gap(8.0)
        .child(ui::caption(subtitle, k).px(8.0))
        .child(
            col()
                .w_full()
                .px(8.0)
                .gap(6.0)
                .child(segmented_bar(breakdown, k))
                .child(phase_row(
                    "Thinking / Reasoning",
                    breakdown.thinking_ms,
                    breakdown.phase_percent(breakdown.thinking_ms),
                    k.alpha(k.c.text_accent, 0.52),
                    k,
                ))
                .child(phase_row(
                    "Tool execution",
                    breakdown.tools_ms,
                    breakdown.phase_percent(breakdown.tools_ms),
                    k.c.warning.fg,
                    k,
                ))
                .child(phase_row(
                    "Response generation",
                    breakdown.generation_ms,
                    breakdown.phase_percent(breakdown.generation_ms),
                    k.c.text_accent,
                    k,
                ))
                .child(wait_row(breakdown.user_wait_ms, k)),
        );

    if !breakdown.slowest_tools.is_empty() {
        let mut tools = col().w_full().px(8.0).pb(2.0).gap(4.0).child(
            text("Slowest tool calls")
                .font(k.ty.small_medium)
                .color(k.c.text_base),
        );
        for tool in &breakdown.slowest_tools {
            tools = tools.child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(&tool.label)
                            .font(k.ty.small)
                            .color(k.c.text_muted)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(
                        row().w(52.0).justify_end().child(
                            text(caelum_core::application::presentation::duration(
                                tool.duration_ms,
                            ))
                            .font(k.ty.mono)
                            .color(k.c.text_base),
                        ),
                    ),
            );
        }
        content = content.child(ui::divider(k)).child(tools);
    }

    content
}

fn segmented_bar(breakdown: &TurnLatencyBreakdown, k: &Kit) -> El {
    let mut bar = row()
        .w_full()
        .h(8.0)
        .radius(4.0)
        .fill(k.c.layer_03)
        .border(1.0, k.alpha(k.c.text_base, 0.05))
        .clip_rounded(4.0)
        .role("progressbar")
        .label("Turn latency breakdown");

    if breakdown.active_ms == 0 {
        return bar;
    }
    let denom = breakdown.active_ms as f32;
    for (ms, color) in [
        (breakdown.thinking_ms, k.alpha(k.c.text_accent, 0.52)),
        (breakdown.tools_ms, k.c.warning.fg),
        (breakdown.generation_ms, k.c.text_accent),
    ] {
        if ms > 0 {
            bar = bar.child(
                rune::el()
                    .w_frac((ms as f32 / denom).clamp(0.0, 1.0))
                    .min_w(2.0)
                    .h_full()
                    .fill(color),
            );
        }
    }
    bar
}

fn phase_row(label: &str, ms: u64, pct: u64, color: Color, k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            rune::el()
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(color)
                .a11y_hidden(),
        )
        .child(
            text(label)
                .font(k.ty.small)
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            row().w(52.0).justify_end().child(
                text(caelum_core::application::presentation::duration(ms))
                    .font(k.ty.mono)
                    .color(k.c.text_muted),
            ),
        )
        .child(
            row().w(32.0).justify_end().child(
                text(format!("{pct}%"))
                    .font(k.ty.mono)
                    .color(k.c.text_faint),
            ),
        )
}

fn wait_row(wait_ms: u64, k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            rune::el()
                .size(7.0, 7.0)
                .radius(3.5)
                .border(1.25, k.c.border_strong)
                .a11y_hidden(),
        )
        .child(
            text("Waiting on user")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            row().w(52.0).justify_end().child(
                text(caelum_core::application::presentation::duration(wait_ms))
                    .font(k.ty.mono)
                    .color(k.c.text_faint),
            ),
        )
}
