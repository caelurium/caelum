use caelum_core::application::{
    ContextBreakdown, ContextCategory, ContextCategoryShare, ContextItem, ContextLevel, EntryKind,
    TokenUsage,
};
use rune::{Color, El, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ProgressCircle, ScrollBar};

use crate::live::{live, live_mut};
use crate::panels::Screen;
use crate::ui::Button;
use crate::{Workspace, ui};

fn inspecting(l: &crate::live::Live, index: usize) -> bool {
    l.panels.overlay() == Some(Screen::Context)
        && l.panels
            .context_owner
            .as_ref()
            .is_some_and(|(i, scope, remote)| {
                *i == index
                    && l.app.sessions.get(index).is_some_and(|s| {
                        &s.scope == scope
                            && !s.forgotten()
                            && remote
                                .as_ref()
                                .is_none_or(|id| s.remote_id.as_ref() == Some(id))
                    })
            })
}

fn toggle(s: &mut Workspace, index: usize, tx: &mut Tx) {
    if inspecting(live(s), index) {
        super::back(s, tx);
    } else {
        let l = live_mut(s);
        let session = &l.app.sessions[index];
        l.panels.context_owner = Some((index, session.scope.clone(), session.remote_id.clone()));
        super::open_detail(l, Screen::Context);
    }
}

struct MeterState {
    percent: Option<f64>,
    level: ContextLevel,
    reported: bool,
    empty: bool,
    summary: String,
    compact_label: Option<String>,
    details: String,
}

fn meter_state(s: &Workspace, index: usize) -> MeterState {
    let l = live(s);
    let session = &l.app.sessions[index];
    let usage = &session.conversation;
    let model = resolved_model(s, index);
    let limit = resolved_limit(s, index);
    let percent = usage
        .used_tokens
        .zip(limit)
        .map(|(used, max)| (used as f64 / max as f64) * 100.0);
    let level = l.app.preferences.context_thresholds().level(percent);
    let summary = match (percent, usage.used_tokens) {
        (Some(p), _) => format!("Context {p:.0}%"),
        (_, Some(n)) => format!("Context {}", compact_tokens(n)),
        _ => "Context —".into(),
    };
    let compact_label = match (percent, usage.used_tokens) {
        (Some(p), _) => Some(format!("{p:.0}%")),
        (_, Some(n)) => Some(compact_tokens(n)),
        _ => None,
    };
    let mut details = match usage.used_tokens {
        Some(n) => format!(
            "Context window\n{}{} tokens\n{}\nClick to inspect breakdown and manage context.",
            format_tokens(n),
            limit
                .map(|max| format!(" / {}", format_tokens(max)))
                .unwrap_or_default(),
            model
                .map(|m| m.name.as_str())
                .unwrap_or("Model capacity unavailable"),
        ),
        None => "Context usage has not been reported yet.\nClick to inspect estimated transcript breakdown."
            .into(),
    };
    let spend = l.session_spend(index);
    if spend.turns > 0 {
        details.push_str(&format!(
            "\nSession cost · {}",
            crate::live::spend::amount(spend)
        ));
    }
    MeterState {
        percent,
        level,
        reported: usage.used_tokens.is_some(),
        empty: usage.entries.is_empty(),
        summary,
        compact_label,
        details,
    }
}

pub fn context_pill(s: &Workspace, k: &Kit, index: usize, wide: bool) -> Option<El> {
    let l = live(s);
    let state = meter_state(s, index);
    let open = inspecting(l, index);
    if !state.reported && state.empty && state.level == ContextLevel::Normal && !open {
        return None;
    }
    let (_, _, fg) = meter_colors(state.level, open, k);
    let show_label = (wide && state.reported) || state.level != ContextLevel::Normal;
    let ring = ProgressCircle::new(state.percent.unwrap_or(0.0).min(100.0) as f32 / 100.0)
        .label("Context usage")
        .build(k)
        .opacity(if state.reported { 1.0 } else { 0.85 });
    let mut meter = row().center_y().gap(5.).child(ring);
    if show_label && let Some(label) = &state.compact_label {
        let label = text(label).font(k.ty.small_medium).color(fg);
        meter = meter.child(if state.level == ContextLevel::Normal {
            label.group_color(k.c.text_base)
        } else {
            label
        });
    }
    Some(
        ui::composer_control(meter, open, k)
            .key("context-usage")
            .role("button")
            .label(state.summary)
            .description(&state.details)
            .help(state.details)
            .expanded(open)
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| toggle(s, index, tx)),
    )
}

pub fn context_meter(s: &Workspace, k: &Kit, index: usize, wide: bool, interactive: bool) -> El {
    let l = live(s);
    let state = meter_state(s, index);
    let open = interactive && inspecting(l, index);
    let (fill, border, fg) = meter_colors(state.level, open, k);

    let mut meter = row().gap(5.0).center_y().child(
        ProgressCircle::new(state.percent.unwrap_or(0.0).min(100.0) as f32 / 100.0)
            .label("Context usage")
            .build(k)
            .opacity(if state.reported { 1.0 } else { 0.55 }),
    );
    if wide && (state.reported || state.level != ContextLevel::Normal) {
        meter = meter.child(
            text(&state.summary)
                .font(if state.level == ContextLevel::Normal {
                    k.ty.small
                } else {
                    k.ty.small_medium
                })
                .color(fg),
        );
    }

    if !interactive {
        return meter
            .key("context-usage")
            .label(state.summary)
            .description(&state.details)
            .help(state.details)
            .focusable(true);
    }

    let highlighted = state.level != ContextLevel::Normal || open;
    let pad_x = if highlighted { 5.0 } else { 2.0 };
    let border_w = if highlighted { 1.0 } else { 0.0 };
    k.interactive(
        meter
            .h(24.0)
            .px(pad_x)
            .radius(12.0)
            .fill(fill)
            .border(border_w, border),
    )
    .key("context-usage")
    .role("button")
    .label(state.summary)
    .description(&state.details)
    .help(state.details)
    .expanded(open)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| toggle(s, index, tx))
}

pub(super) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(index) = l
        .panels
        .context_owner
        .as_ref()
        .map(|(i, _, _)| *i)
        .filter(|i| inspecting(l, *i))
    else {
        return ui::caption("Session unavailable", k);
    };
    let session = &l.app.sessions[index];
    let limit = resolved_limit(s, index);
    let model_name = resolved_model(s, index)
        .map(|m| m.name.as_str())
        .or(session.options.model.as_deref())
        .or(session.conversation.usage_model.as_deref());
    let thresholds = l.app.preferences.context_thresholds();
    let breakdown = session
        .conversation
        .context_breakdown_for_limit(limit, thresholds);
    let spend = l.session_spend(index);

    let subtitle = match model_name {
        Some(name) => format!("{name} · {}", session.scope.provider.name()),
        None => session.scope.provider.name().to_owned(),
    };
    let mut content = col()
        .key("context-breakdown")
        .w_full()
        .gap(10.0)
        .child(
            text(&session.title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .wrap(),
        )
        .child(ui::caption(subtitle, k).wrap())
        .child(
            row()
                .key("session-spend")
                .w_full()
                .px(8.)
                .gap(6.)
                .center_y()
                .justify_between()
                .flex_wrap()
                .child(
                    text("Session cost")
                        .font(k.ty.small_medium)
                        .color(k.c.text_base),
                )
                .child(ui::caption(crate::live::spend::amount(spend), k).wrap())
                .help(format!(
                    "{} completed turns recorded on this device",
                    spend.turns
                )),
        )
        .child(ui::divider(k))
        .child(totals_section(&breakdown, k))
        .child(categories_section(&breakdown, k));

    if !breakdown.largest_items.is_empty() {
        content = content.child(ui::divider(k)).child(largest_items_section(
            index,
            &breakdown.largest_items,
            k,
        ));
    }

    content
        .child(ui::divider(k))
        .child(actions_section(s, k, index))
        .h_full()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_bar(k)
}

fn totals_section(breakdown: &ContextBreakdown, k: &Kit) -> El {
    let total_label = match breakdown.context_window {
        Some(max) => format!(
            "{} / {} tokens",
            format_tokens(breakdown.total_tokens),
            format_tokens(max)
        ),
        None if breakdown.total_tokens > 0 => {
            format!("{} tokens", format_tokens(breakdown.total_tokens))
        }
        None => "No usage yet".into(),
    };
    let source_label = if breakdown.reported.is_some() {
        breakdown
            .percent
            .map_or_else(|| "Reported".into(), |p| format!("Reported · {p:.0}%"))
    } else {
        "Estimated from transcript".into()
    };

    let mut section = col().w_full().px(8.0).gap(6.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .flex_wrap()
            .gap(6.0)
            .child(
                text(total_label)
                    .font(k.ty.mono)
                    .color(k.c.text_base)
                    .truncate()
                    .min_w(0.0),
            )
            .child(ui::caption(source_label, k).color(meter_colors(breakdown.level, false, k).2)),
    );

    if let Some(usage) = breakdown.reported.filter(TokenUsage::has_breakdown) {
        section = section.child(provider_tokens_strip(usage, k));
    }

    section
}

fn provider_tokens_strip(usage: TokenUsage, k: &Kit) -> El {
    let mut chips = row().w_full().flex_wrap().gap(6.0);
    if let Some(input) = usage.input {
        chips = chips.child(token_chip("Input", input, k));
    }
    if let Some(cached) = usage.cached_input.filter(|&n| n > 0) {
        chips = chips.child(token_chip("Cached", cached, k));
    }
    if let Some(write) = usage.cache_write.filter(|&n| n > 0) {
        chips = chips.child(token_chip("Cache write", write, k));
    }
    if let Some(output) = usage.output {
        chips = chips.child(token_chip("Output", output, k));
    }
    if let Some(reasoning) = usage.reasoning.filter(|&n| n > 0) {
        chips = chips.child(token_chip("Reasoning", reasoning, k));
    }
    chips
}

fn token_chip(label: &str, count: u64, k: &Kit) -> El {
    row()
        .center_y()
        .gap(4.0)
        .px(6.0)
        .py(2.0)
        .radius(4.0)
        .fill(k.c.layer_03)
        .child(text(label).font(k.ty.small).color(k.c.text_muted))
        .child(
            text(compact_tokens(count))
                .font(k.ty.mono)
                .color(k.c.text_base),
        )
}

fn categories_section(breakdown: &ContextBreakdown, k: &Kit) -> El {
    let mut section = col().w_full().px(8.0).gap(6.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(8.0)
            .child(
                text("Category share")
                    .font(k.ty.small_medium)
                    .color(k.c.text_base),
            )
            .child(ui::caption("Estimated", k)),
    );

    section = section.child(segmented_bar(breakdown, k));

    if breakdown.categories.is_empty() {
        section = section.child(ui::caption("Send a message to inspect category shares.", k));
    } else {
        let mut rows = col().w_full().gap(4.0);
        for share in &breakdown.categories {
            rows = rows.child(category_row(share, k));
        }
        section = section.child(rows);
    }

    if breakdown.compacted_entries > 0 {
        section = section.child(ui::caption(
            "Showing active context since the last compaction.",
            k,
        ));
    }

    section
}

fn segmented_bar(breakdown: &ContextBreakdown, k: &Kit) -> El {
    let mut bar = row()
        .w_full()
        .h(8.0)
        .radius(4.0)
        .fill(k.c.layer_03)
        .border(1.0, k.alpha(k.c.text_base, 0.05))
        .clip_rounded(4.0)
        .role("progressbar")
        .label("Context category breakdown");

    let use_window = breakdown.context_window.is_some();
    for share in &breakdown.categories {
        let frac = if use_window {
            share.fraction_of_window.unwrap_or(0.0)
        } else {
            share.fraction_of_used
        }
        .clamp(0.0, 1.0) as f32;
        if frac > 0.0 {
            bar = bar.child(
                rune::el()
                    .w_frac(frac)
                    .min_w(2.0)
                    .h_full()
                    .fill(category_color(share.category, k)),
            );
        }
    }
    bar
}

fn category_row(share: &ContextCategoryShare, k: &Kit) -> El {
    let pct = (share.fraction_of_used * 100.0).round() as u64;
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            rune::el()
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(category_color(share.category, k))
                .a11y_hidden(),
        )
        .child(
            text(share.category.label())
                .font(k.ty.small)
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            row().w(52.0).justify_end().child(
                text(format!("~{}", compact_tokens(share.estimated_tokens)))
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

fn largest_items_section(index: usize, items: &[ContextItem], k: &Kit) -> El {
    let mut section = col().w_full().px(4.0).gap(2.0).child(
        row().w_full().px(6.0).pb(2.0).center_y().child(
            text("Largest items")
                .font(k.ty.small_medium)
                .color(k.c.text_base),
        ),
    );

    for item in items {
        let entry_id = item.entry_id.clone();
        let subtitle = if item.preview.is_empty() {
            item.category.label().to_owned()
        } else {
            item.preview.replace("**", "").replace('`', "")
        };
        section = section.child(
            k.interactive(
                row()
                    .w_full()
                    .px(6.0)
                    .py(5.0)
                    .gap(8.0)
                    .center_y()
                    .radius(6.0)
                    .child(
                        rune::el()
                            .size(6.0, 6.0)
                            .radius(3.0)
                            .fill(category_color(item.category, k))
                            .a11y_hidden(),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(&item.title)
                                    .font(k.ty.small_medium)
                                    .color(k.c.text_base)
                                    .truncate(),
                            )
                            .child(
                                text(subtitle)
                                    .font(k.ty.small)
                                    .color(k.c.text_muted)
                                    .truncate(),
                            ),
                    )
                    .child(
                        row().w(52.0).justify_end().child(
                            text(format!("~{}", compact_tokens(item.estimated_tokens)))
                                .font(k.ty.mono)
                                .color(k.c.text_muted),
                        ),
                    ),
            )
            .key(format!("context-item-{index}-{}", item.entry_id))
            .role("button")
            .label(format!("Jump to {}", item.title))
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut Tx| {
                jump_to_entry(s, index, &entry_id, tx);
            }),
        );
    }

    section
}

fn actions_section(s: &Workspace, k: &Kit, index: usize) -> El {
    let l = live(s);
    let session = &l.app.sessions[index];
    let can_compact = l.app.supports_compaction(index);
    let compact_disabled =
        !can_compact || session.working() || session.commanding() || !session.can_submit();
    let fresh_disabled = session.conversation.entries.is_empty();

    let mut actions = col().w_full().px(6.0).pb(2.0).gap(6.0);
    let mut buttons = row().w_full().gap(6.0).center_y().flex_wrap();
    if can_compact {
        buttons = buttons.child(
            Button::new("Compact session")
                .variant(ButtonVariant::Neutral)
                .disabled(compact_disabled)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if inspecting(l, index)
                        && !l.app.sessions[index].working()
                        && !l.app.sessions[index].commanding()
                    {
                        l.schedule();
                        l.app.compact_session(index);
                    }
                })
                .build(k)
                .grow(1.0)
                .key("context-action-compact"),
        );
    }
    buttons = buttons.child(
        Button::new("Start fresh with summary")
            .variant(ButtonVariant::Neutral)
            .disabled(fresh_disabled)
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                if !inspecting(l, index) {
                    return;
                }
                let primary = l.app.selected;
                let secondary = l.split.visible_secondary()
                    == Some(&crate::split::SecondaryPane::Session(index));
                l.schedule();
                if let Some(next) = l.app.start_fresh_with_summary(index) {
                    l.panels.clear_routes();
                    l.panels.screen = Screen::Conversation;
                    if secondary && let Some(primary) = primary {
                        l.app.select(primary);
                        l.split.push_pane(
                            crate::split::SecondaryPane::Session(next),
                            l.split.orientation,
                        );
                    } else {
                        l.split.active = crate::split::ActivePane::Primary;
                    }
                    l.sync_editors();
                    l.focus();
                }
            })
            .build(k)
            .grow(1.0)
            .key("context-action-fresh"),
    );
    actions = actions.child(buttons);
    if !can_compact {
        actions = actions.child(ui::caption(
            "Provider compaction unavailable — start fresh to carry over a summary.",
            k,
        ));
    }
    actions
}

fn jump_to_entry(s: &mut Workspace, index: usize, entry_id: &str, tx: &mut Tx) {
    let l = live_mut(s);
    if !inspecting(l, index) {
        return;
    }
    let Some(session) = l.app.sessions.get(index) else {
        return;
    };
    let entries = &session.conversation.entries;
    let Some(row) = crate::subagents::transcript_rows(entries)
        .find(|row| entries[row.clone()].iter().any(|e| e.id == entry_id))
    else {
        return;
    };
    let entry = &entries[row.start];
    let hidden_by_peaceful = l.app.preferences.peaceful_mode
        && !caelum_core::application::presentation::entry_visible_in_mode(entry, true);
    if hidden_by_peaceful {
        l.app.preferences.peaceful_mode = false;
    }
    let transcript_id = session.transcript_id(entry).into_owned();
    if matches!(
        entry.kind(),
        EntryKind::Tool | EntryKind::Reasoning | EntryKind::Compaction
    ) {
        let disclosure = if row.len() > 1 {
            format!("batch-{transcript_id}")
        } else {
            transcript_id.clone()
        };
        l.expanded.insert((index, disclosure));
    }
    l.reveal_entry(index, &transcript_id, tx);
}

fn resolved_model(s: &Workspace, index: usize) -> Option<&caelum_protocol::ProviderModelChoice> {
    let l = live(s);
    let session = &l.app.sessions[index];
    let choices = l.app.choices.get(&session.scope)?;
    let target = session
        .options
        .model
        .as_ref()
        .or(session.conversation.usage_model.as_ref())
        .or(choices.default_model.as_ref());
    choices.models.iter().find(|m| Some(&m.id) == target)
}

pub(crate) fn resolved_limit(s: &Workspace, index: usize) -> Option<u64> {
    let l = live(s);
    let session = &l.app.sessions[index];
    let usage = &session.conversation;
    let switched = session
        .options
        .model
        .as_ref()
        .zip(usage.usage_model.as_ref())
        .is_some_and(|(next, last)| next != last);
    usage
        .context_window
        .filter(|_| !switched)
        .or_else(|| resolved_model(s, index).and_then(|m| m.context_window))
        .filter(|&n| n > 0)
}

fn meter_colors(level: ContextLevel, open: bool, k: &Kit) -> (Color, Color, Color) {
    match level {
        ContextLevel::Critical => (
            k.alpha(k.c.danger.fg, 0.12),
            k.alpha(k.c.danger.fg, 0.28),
            k.c.danger.fg,
        ),
        ContextLevel::Warning => (
            k.alpha(k.c.warning.fg, 0.12),
            k.alpha(k.c.warning.fg, 0.28),
            k.c.warning.fg,
        ),
        ContextLevel::Normal if open => (k.c.pressed, Color::TRANSPARENT, k.c.text_base),
        ContextLevel::Normal => (Color::TRANSPARENT, Color::TRANSPARENT, k.c.text_muted),
    }
}

fn category_color(category: ContextCategory, k: &Kit) -> Color {
    match category {
        ContextCategory::Conversation => k.c.text_accent,
        ContextCategory::Tools => k.c.warning.fg,
        ContextCategory::Reasoning => k.alpha(k.c.text_accent, 0.52),
        ContextCategory::Attachments => k.c.success.fg,
        ContextCategory::System => k.alpha(k.c.text_muted, 0.55),
    }
}

pub(crate) fn compact_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_tokens(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}
