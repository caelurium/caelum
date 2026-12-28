use super::{
    Mode, chart,
    format::{compact, cost, percent, sessions},
    heading, label,
};
use crate::{live::Live, theme, ui};
use caelum_core::{application::presentation::duration, telemetry::estimated_cost_by_type};
use caelum_protocol::OpenCodeStats;
use rune::{El, TextStyle, col, el, icon, row, text};
use rune_kit::Kit;

pub(super) fn hero(l: &Live, stats: &OpenCodeStats, width: f32, k: &Kit) -> El {
    let side_by_side = width >= 760.;
    let left = providers(stats, l.commands.stats.mode, k);
    let plot = chart::view(l, stats, side_by_side, k);
    if side_by_side {
        row()
            .w_full()
            .gap(40.)
            .child(left.w(0.).min_w(0.).grow(36.))
            .child(plot.w(0.).min_w(0.).grow(64.))
    } else {
        col()
            .w_full()
            .gap(24.)
            .child(left.w_full().gap(12.))
            .child(plot.w_full())
    }
}

fn providers(stats: &OpenCodeStats, mode: Mode, k: &Kit) -> El {
    let total = mode.total(stats);
    let mut subtitle = sessions(stats.sessions);
    let value = if mode == Mode::Cost {
        subtitle.push_str(" · API estimate");
        cost(stats.cost, stats.has_unpriced_usage())
    } else {
        compact(total)
    };
    let mut block = col().key("usage-hero").gap(16.).child(
        col()
            .gap(2.)
            .child(
                text(value)
                    .key("usage-total")
                    .font(
                        TextStyle::new(38., 650.)
                            .lh(46.)
                            .tracking(-1.14)
                            .features("'tnum' 1"),
                    )
                    .color(k.c.text_base),
            )
            .child(text(subtitle).font(k.ty.ui).color(k.c.text_muted)),
    );
    let mut providers: Vec<_> = stats.providers.iter().collect();
    let amount = |p: &caelum_protocol::StatsProviderUsage| mode.amount(p.tokens, p.cost);
    providers.sort_by(|a, b| amount(b).total_cmp(&amount(a)));
    for (i, p) in providers.into_iter().enumerate() {
        let value = amount(p);
        let price = cost(p.cost, p.unpriced);
        let share = if total > 0. {
            percent(value / total)
        } else {
            "—".into()
        };
        let detail = if mode == Mode::Cost && p.unpriced && p.cost == 0. {
            format!("Unpriced · {} tokens", compact(p.tokens))
        } else if mode == Mode::Cost {
            format!("{share} of cost · {} tokens", compact(p.tokens))
        } else {
            format!("{share} of tokens · {price}")
        };
        let name = p.provider.name();
        let dot = k.alpha(k.c.text_accent, [1., 0.65, 0.45, 0.3][i.min(3)]);
        let title = row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(el().size(6., 6.).radius(3.).fill(dot))
            .child(
                icon(ui::provider_glyph_named(name), 14.)
                    .color(k.c.icon_base)
                    .a11y_hidden(),
            )
            .child(text(name).font(k.ty.ui_medium).color(k.c.text_base))
            .child(label(sessions(p.sessions), k).shrink().min_w(0.).truncate())
            .child(el().grow(1.))
            .child(
                text(if mode == Mode::Cost {
                    price
                } else {
                    compact(value)
                })
                .font(k.ty.ui_medium.features("'tnum' 1"))
                .color(k.c.text_base),
            );
        block = block.child(
            col()
                .w_full()
                .gap(2.)
                .child(title)
                .child(label(detail, k).ml(12.)),
        );
    }
    block
}

pub(super) fn notes(stats: &OpenCodeStats, k: &Kit) -> Option<El> {
    let mut parts = Vec::new();
    if stats.recorded_only {
        parts.push("OpenCode history unavailable · Locally recorded turns only".into());
    }
    for (n, detail) in [
        (stats.estimated_turns, "with approximate text tokens"),
        (stats.unpriced, "without a price"),
    ] {
        if n > 0 {
            parts.push(format!(
                "{n} {} {detail}",
                if n == 1 { "turn" } else { "turns" }
            ));
        }
    }
    if stats.dropped > 0 {
        parts.push(format!(
            "Local storage missed {} usage samples",
            stats.dropped
        ));
    }
    (!parts.is_empty()).then(|| ui::caption(parts.join(" · "), k))
}

pub(super) fn totals(stats: &OpenCodeStats, width: f32, k: &Kit) -> El {
    let t = &stats.tokens;
    let metrics = [
        ("Processed tokens", compact(t.total())),
        ("Cached input", compact(t.cache.read)),
        ("Uncached input", compact(t.input + t.cache.write)),
        ("Output", compact(t.output + t.reasoning)),
        ("Observed time", duration(stats.duration_ms)),
    ];
    let columns = if width >= 640. {
        5
    } else if width >= 400. {
        3
    } else {
        2
    };
    let mut strip = col()
        .key("usage-totals")
        .w_full()
        .gap(if columns < 5 { 8. } else { 12. })
        .child(heading("Totals", k));
    for chunk in metrics.chunks(columns) {
        let mut cells = row().w_full().equal_columns(columns).gap(12.);
        for (title, value) in chunk {
            cells = cells.child(
                col().gap(4.).child(label(*title, k)).child(
                    text(value)
                        .font(theme::section_title().features("'tnum' 1"))
                        .color(k.c.text_base),
                ),
            );
        }
        strip = strip.child(cells);
    }
    strip
}

pub(super) fn by_type(stats: &OpenCodeStats, mode: Mode, k: &Kit) -> El {
    let mut values = stats.tokens.by_type();
    let total = mode.total(stats);
    let mut unpriced = [false; 5];
    let title = if mode == Mode::Cost {
        values.fill(0.);
        if stats.models.is_empty() && stats.has_unpriced_usage() {
            unpriced = stats.tokens.by_type().map(|tokens| tokens > 0.);
        }
        for model in &stats.models {
            if model.unpriced > 0 {
                for (missing, tokens) in unpriced.iter_mut().zip(model.tokens.by_type()) {
                    *missing |= tokens > 0.;
                }
            }
            if let Some(costs) = estimated_cost_by_type(model) {
                for (amount, cost) in values.iter_mut().zip(costs) {
                    *amount += cost;
                }
            }
        }
        "Cost by type"
    } else {
        "Tokens by type"
    };
    let mut bar = row()
        .key("usage-type-bar")
        .w_full()
        .h(8.)
        .radius(4.)
        .clip_rounded(4.)
        .fill(k.alpha(k.c.text_faint, 0.1));
    let mut legend = row().w_full().flex_wrap().gap(16.);
    let categories = ["Input", "Cache read", "Cache write", "Reasoning", "Output"];
    let remainder = total - values.iter().sum::<f64>();
    let parts = categories.into_iter().zip(values).zip(unpriced).chain(
        (mode == Mode::Cost && remainder > total * 1e-9)
            .then_some((("Unattributed", remainder), false)),
    );
    for (i, ((name, value), missing)) in parts.enumerate() {
        let color = k.alpha(k.c.text_accent, [1., 0.53, 0.83, 0.36, 0.7, 0.22][i]);
        if value > 0. && total > 0. {
            bar = bar.child(el().w_frac((value / total) as f32).h_full().fill(color));
        }
        legend = legend.child(
            row()
                .center_y()
                .gap(6.)
                .child(el().size(6., 6.).radius(1.).fill(color))
                .child(label(name, k))
                .child(
                    text(if mode == Mode::Cost {
                        cost(value, missing)
                    } else {
                        compact(value)
                    })
                    .font(k.ty.small_medium.features("'tnum' 1"))
                    .color(k.c.text_base),
                ),
        );
    }
    let mut title = heading(title, k);
    if mode == Mode::Cost {
        title = title.help(
            "Estimated from each model’s API rates. Models without known rates are unattributed.",
        );
    }
    col()
        .w_full()
        .gap(12.)
        .child(title)
        .child(bar)
        .child(legend)
}
