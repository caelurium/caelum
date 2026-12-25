use super::{
    Mode,
    format::{compact, cost, dollars, model_name, percent},
    heading, ink, label,
};
use crate::{
    Workspace,
    live::{Live, live_mut},
    ui,
};
use caelum_protocol::{OpenCodeStats, StatsModelUsage};
use rune::{Color, El, col, el, icon, row, text};
use rune_kit::{Kit, glyphs};

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Cost,
    Tokens,
    Steps,
}

#[derive(Default)]
pub(super) struct Table {
    days: bool,
    sort: Option<Column>,
    ascending: bool,
}

impl Table {
    pub(super) fn reset_sort(&mut self) {
        self.sort = None;
        self.ascending = false;
    }

    fn header(&self, column: Column, k: &Kit) -> El {
        let title = match column {
            Column::Cost => "Cost",
            Column::Tokens => "Tokens",
            Column::Steps => "Steps",
        };
        let active = self.sort == Some(column);
        let ascending = active && !self.ascending;
        let glyph = if self.ascending {
            &glyphs::CHEVRON_UP
        } else {
            &glyphs::CHEVRON_DOWN
        };
        ui::inline_action(
            row()
                .center_y()
                .h(26.)
                .gap(4.)
                .children(active.then(|| icon(glyph, 11.).color(k.c.icon_muted)))
                .child(label(title, k).group_color(k.c.text_base)),
            k,
        )
        .key(format!("stats-sort-{title}"))
        .label(format!(
            "Sort by {title}, {}",
            if ascending { "ascending" } else { "descending" }
        ))
        .on_press(move |s: &mut Workspace| {
            let table = &mut live_mut(s).commands.stats.table;
            table.sort = Some(column);
            table.ascending = ascending;
        })
    }
}

pub(super) fn view(l: &Live, stats: &OpenCodeStats, width: f32, k: &Kit) -> El {
    let table = &l.commands.stats.table;
    let mode = l.commands.stats.mode;
    let mut switcher = ui::segmented_track().label("Breakdown");
    for (title, days) in [("Model", false), ("Day", true)] {
        switcher = switcher.child(
            ui::segment(title, days == table.days, k)
                .key(format!("breakdown-{}", title.to_lowercase()))
                .on_press(move |s: &mut Workspace| {
                    let table = &mut live_mut(s).commands.stats.table;
                    if table.days != days {
                        table.days = days;
                        table.reset_sort();
                    }
                }),
        );
    }
    let wide = width >= 680.;
    let sizes = if wide {
        [128., 106., 120.]
    } else {
        [88., 60., 70.]
    };
    let line = |name: El, values: [El; 3]| {
        row()
            .w_full()
            .gap(if wide { 24. } else { 8. })
            .center_y()
            .child(name.w(0.).grow(1.).min_w(0.))
            .children(
                values
                    .into_iter()
                    .zip(sizes)
                    .map(|(value, width)| row().w(width).justify_end().child(value)),
            )
    };
    let number = |value: String, color: Color| {
        text(&value)
            .font(k.ty.ui.features("'tnum' 1"))
            .color(color)
            .min_w(0.)
            .shrink()
            .truncate()
            .help_when_truncated(value)
    };
    let (name, columns) = if table.days {
        (
            label("Date", k),
            [
                table.header(Column::Steps, k),
                table.header(Column::Cost, k),
                table.header(Column::Tokens, k),
            ],
        )
    } else {
        (
            row()
                .center_y()
                .child(label("#", k).w(32.))
                .child(label("Model", k)),
            [
                table.header(Column::Cost, k),
                label("Share", k),
                table.header(Column::Tokens, k),
            ],
        )
    };
    let mut body = col()
        .key("usage-breakdown")
        .w_full()
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .mb(10.)
                .child(heading("Breakdown", k))
                .child(switcher.mr(-ui::CHOICE_INSET)),
        )
        .child(line(name, columns).h(32.));
    if table.days {
        let mut days: Vec<_> = stats.activity.iter().rev().collect();
        if let Some(column) = table.sort {
            days.sort_by(|a, b| {
                let (a, b) = if table.ascending { (a, b) } else { (b, a) };
                match column {
                    Column::Cost => a.cost.total_cmp(&b.cost),
                    Column::Tokens => a.tokens.total_cmp(&b.tokens),
                    Column::Steps => a.steps.cmp(&b.steps),
                }
            });
        }
        let tokens = super::chart::available(stats, Mode::Tokens);
        let costs = super::chart::available(stats, Mode::Cost);
        for day in days {
            let values = [
                number(day.steps.to_string(), k.c.text_muted),
                number(
                    if costs {
                        dollars(day.cost)
                    } else {
                        "—".into()
                    },
                    k.c.text_base,
                ),
                number(
                    if tokens {
                        compact(day.tokens)
                    } else {
                        "—".into()
                    },
                    k.c.text_base,
                ),
            ];
            body = body.child(ui::divider(k)).child(
                line(number(day.date.clone(), k.c.text_base), values)
                    .h(40.)
                    .key(format!("usage-day-{}", day.date)),
            );
        }
    } else {
        let column = table.sort.unwrap_or(if mode == Mode::Cost {
            Column::Cost
        } else {
            Column::Tokens
        });
        let mut models: Vec<_> = stats.models.iter().collect();
        models.sort_by(|a, b| {
            if column == Column::Cost {
                let missing =
                    |m: &StatsModelUsage| m.unpriced > 0 && m.unpriced == m.steps && m.cost == 0.;
                let order = missing(a).cmp(&missing(b));
                if !order.is_eq() {
                    return order;
                }
            }
            let (a, b) = if table.ascending { (a, b) } else { (b, a) };
            match column {
                Column::Tokens => a.tokens.total().total_cmp(&b.tokens.total()),
                Column::Cost => a.cost.total_cmp(&b.cost),
                Column::Steps => a.steps.cmp(&b.steps),
            }
        });
        let total = mode.total(stats);
        for (i, model) in models.into_iter().enumerate() {
            let tokens = model.tokens.total();
            let share = if total > 0. {
                (mode.amount(tokens, model.cost) / total).clamp(0., 1.)
            } else {
                0.
            };
            let values = [
                number(cost(model.cost, model.unpriced, model.steps), k.c.text_base),
                number(
                    if total > 0. {
                        percent(share)
                    } else {
                        "—".into()
                    },
                    k.c.text_muted,
                ),
                number(compact(tokens), k.c.text_base).help(format!("{tokens:.0} tokens")),
            ];
            body = body.child(ui::divider(k)).child(
                line(model_cell(l, model, i + 1, share, k), values)
                    .h(48.)
                    .key(format!("usage-model-{i}")),
            );
        }
    }
    body
}

fn model_cell(l: &Live, model: &StatsModelUsage, rank: usize, share: f64, k: &Kit) -> El {
    let id = &model.model.id;
    let fallback = model_name(id);
    let name = l
        .app
        .choices
        .values()
        .flat_map(|c| &c.models)
        .find(|m| m.id == *id && m.name != *id && !m.name.is_empty())
        .map_or(fallback.as_str(), |m| m.name.as_str());
    let provider = &model.model.provider_id;
    let glyph = crate::models::brand_glyph(id.rsplit('/').next().unwrap_or(id))
        .unwrap_or_else(|| ui::provider_glyph_named(provider));
    let variant = model.model.variant.as_deref().unwrap_or_default();
    let detail = [provider.as_str(), id.as_str(), variant]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    row()
        .center_y()
        .child(label(rank.to_string(), k).w(32.))
        .child(icon(glyph, 15.).color(k.c.icon_base).a11y_hidden().mr(9.))
        .child(
            col()
                .w(0.)
                .min_w(0.)
                .grow(1.)
                .gap(4.)
                .child(
                    text(name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .help(detail),
                )
                .child(
                    el().w_frac(share as f32)
                        .h(2.)
                        .radius(1.)
                        .fill(k.alpha(ink(k), 0.8)),
                ),
        )
}
