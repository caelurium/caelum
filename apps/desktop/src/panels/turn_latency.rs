use caelum_core::application::TurnLatencyBreakdown;
use rune::{Color, El, col, row, text};
use rune_kit::{Kit, Placement};

use crate::live::{live, live_mut};
use crate::{Workspace, ui};

pub fn trigger(
    s: &Workspace,
    k: &Kit,
    index: usize,
    entry_id: &str,
    row_id: &str,
    details: &str,
    has_duration: bool,
) -> El {
    let key = format!("output-details-{index}-{row_id}");
    if !has_duration {
        return text(details)
            .key(key)
            .font(k.ty.small)
            .color(k.c.text_muted);
    }
    let open = live(s)
        .panels
        .latency_entry
        .as_ref()
        .is_some_and(|(i, id, _)| *i == index && id == entry_id);
    let entry_id = entry_id.to_owned();
    let anchor = key.clone();
    k.interactive(
        text(details)
            .font(k.ty.small)
            .color(k.c.text_muted)
            .px(4.0)
            .py(1.0)
            .radius(4.0)
            .fill(if open { k.c.hover } else { Color::TRANSPARENT }),
    )
    .key(key)
    .self_start()
    .role("button")
    .label(details)
    .help("Click to inspect turn latency breakdown")
    .expanded(open)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press(move |s: &mut Workspace| {
        let l = live_mut(s);
        let next = Some((index, entry_id.clone(), anchor.clone()));
        l.panels.latency_entry = if l.panels.latency_entry == next {
            None
        } else {
            next
        };
    })
}

pub fn popover(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let l = live(s);
    let Some((index, entry_id, anchor)) = l.panels.latency_entry.as_ref() else {
        return;
    };
    let Some(session) = l.app.sessions.get(*index) else {
        return;
    };
    let Some(breakdown) = session.conversation.turn_latency_for_entry(entry_id) else {
        return;
    };

    ui::popup(
        "turn-latency-popover",
        anchor,
        popover_body(&breakdown, k).w(320.0),
        Placement::TopStart,
        |s: &mut Workspace| {
            live_mut(s).panels.latency_entry = None;
        },
        k,
        layers,
    );
}

fn popover_body(breakdown: &TurnLatencyBreakdown, k: &Kit) -> El {
    let total_label = caelum_core::application::presentation::duration(breakdown.total_ms);
    let active_label = caelum_core::application::presentation::duration(breakdown.active_ms);
    let subtitle = if breakdown.user_wait_ms > 0 {
        format!(
            "{active_label} active · {} waiting on user",
            caelum_core::application::presentation::duration(breakdown.user_wait_ms)
        )
    } else {
        format!("{total_label} active execution")
    };
    let badge = Some(
        text(total_label)
            .font(k.ty.mono)
            .color(k.c.text_muted)
            .px(6.0)
            .py(1.0)
            .radius(4.0)
            .fill(k.c.layer_03),
    );

    let mut content = col()
        .w_full()
        .gap(8.0)
        .child(ui::popup_header("Turn latency", Some(&subtitle), badge, k))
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
                        text(caelum_core::application::presentation::duration(
                            tool.duration_ms,
                        ))
                        .font(k.ty.mono)
                        .color(k.c.text_base),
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
            text(caelum_core::application::presentation::duration(ms))
                .font(k.ty.mono)
                .color(k.c.text_muted),
        )
        .child(
            text(format!("{pct}%"))
                .font(k.ty.mono)
                .color(k.c.text_faint)
                .w(32.0),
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
            text(caelum_core::application::presentation::duration(wait_ms))
                .font(k.ty.mono)
                .color(k.c.text_faint),
        )
}
