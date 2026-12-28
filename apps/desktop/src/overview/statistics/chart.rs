use super::{
    Mode,
    format::{compact, daily_cost},
};
use crate::{
    Workspace,
    live::{Live, live_mut},
    ui,
};
use caelum_protocol::{OpenCodeStats, StatsActivity};
use chrono::NaiveDate;
use rune::{El, Key, LineCap, Path, Shape, ShapeGradient, TextStyle, canvas, col, row, text};
use rune_kit::Kit;

const PLOT: &str = "stats-activity";

pub(super) fn available(stats: &OpenCodeStats, mode: Mode) -> bool {
    // Priced days remain useful even if another provider has no price or
    // only a total. A wholly unpriced history isn't a series of free days.
    if mode == Mode::Cost {
        return stats.activity.iter().any(|d| d.cost > 0.)
            || (stats.cost == 0.
                && !stats.has_unpriced_usage()
                && stats.activity.iter().any(|d| d.tokens > 0. || d.steps > 0)
                && stats.tokens.total() > 0.);
    }
    let sum: f64 = stats.activity.iter().map(|d| d.tokens).sum();
    let total = stats.tokens.total();
    if sum == 0. {
        return total == 0. && stats.activity.iter().any(|d| d.tokens > 0. || d.cost > 0.);
    }
    stats.providers.len() <= 1 || sum >= total * (1. - 1e-6)
}

fn ticks(peak: f64) -> (f64, usize) {
    if peak <= 0. {
        return (1., 3);
    }
    let scale = 10_f64.powf(peak.log10().floor());
    for (top, count) in [
        (1., 2),
        (1.2, 3),
        (1.5, 3),
        (2., 2),
        (2.4, 3),
        (3., 3),
        (4., 2),
        (6., 3),
        (8., 2),
        (10., 2),
    ] {
        if peak <= top * scale {
            return (top * scale / count as f64, count);
        }
    }
    (peak / 3., 3)
}

fn axis(value: f64, cost: bool) -> String {
    let amount = if value == 0. || value >= 1000. {
        compact(value)
    } else if value < 0.01 {
        format!("{value:.2e}")
    } else {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    };
    if cost { format!("${amount}") } else { amount }
}

// Monotone cubic Hermite interpolation. A flat tangent at a local extremum
// keeps the spline within each pair of samples, including runs of zeroes.
fn spline(points: &[[f32; 2]]) -> Path {
    let slope = |i: usize| points[i + 1][1] - points[i][1];
    let tangent = |i: usize| {
        if i == 0 {
            return slope(0);
        }
        if i + 1 == points.len() {
            return slope(i - 1);
        }
        let (a, b) = (slope(i - 1), slope(i));
        if a * b <= 0. {
            0.
        } else {
            2. * a * b / (a + b)
        }
    };
    let mut path = Path::new().move_to(points[0]);
    let mut start_tangent = tangent(0);
    for (i, pair) in points.windows(2).enumerate() {
        let [x, y] = pair[0];
        let [next, end] = pair[1];
        let dx = (next - x) / 3.;
        let end_tangent = tangent(i + 1);
        path = path.cubic_to(
            [x + dx, y + start_tangent / 3.],
            [next - dx, end - end_tangent / 3.],
            pair[1],
        );
        start_tangent = end_tangent;
    }
    path
}

fn plot(points: &[[f32; 2]], selected: Option<usize>, size: [f32; 2], count: usize, k: &Kit) -> El {
    let [width, height] = size;
    let last = points.len() - 1;
    let stroke = k.c.text_accent;
    let mut shape = Shape::new().view_box(width, height);
    for i in 0..=count {
        let y = (height - 1.) * i as f32 / count as f32;
        shape = shape.rect([0., y.round(), width, 1.], k.alpha(k.c.border_weak, 0.7));
    }
    if last > 0 {
        let line = spline(points);
        let area = line
            .clone()
            .line_to([width, height])
            .line_to([0., height])
            .close();
        let fill = ShapeGradient::linear(
            [0., 0.],
            [0., height],
            [(0., k.alpha(stroke, 0.16)), (1., k.alpha(stroke, 0.))],
        );
        shape =
            shape
                .fill_path_gradient(&area, fill)
                .stroke_path(&line, 2., LineCap::Round, stroke);
    }
    if let Some(index) = selected.or((last == 0).then_some(0)) {
        let [x, y] = points[index];
        shape = shape
            .segment(
                [x, 0.],
                [x, height],
                1.,
                LineCap::Butt,
                k.alpha(stroke, 0.5),
            )
            .rounded_rect([x - 5., y - 5., 10., 10.], 5., k.c.surface_base)
            .rounded_rect([x - 3.5, y - 3.5, 7., 7.], 3.5, stroke);
    }
    canvas(shape)
        .key(PLOT)
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .h(height)
        .focusable(true)
        .focus_ring(1., 4., k.c.border_focus)
        .on_focus_change(|s: &mut Workspace, focused, _| {
            let state = &mut live_mut(s).commands.stats;
            state.cursor = focused.then_some(state.hover.unwrap_or(0));
        })
        .on_pointer_move_local(move |s: &mut Workspace, p, tx| {
            let hover = &mut live_mut(s).commands.stats.hover;
            let index = ((p.x / p.w.max(1.)).clamp(0., 1.) * last as f32).round() as usize;
            if *hover == Some(index) {
                tx.live_only();
            }
            *hover = Some(index);
        })
        .on_hover_change(|s: &mut Workspace, inside, _| {
            if !inside {
                live_mut(s).commands.stats.hover = None;
            }
        })
        .on_key(move |s: &mut Workspace, ev, _| {
            let state = &mut live_mut(s).commands.stats;
            let current = state.hover.or(state.cursor).unwrap_or(0).min(last);
            state.cursor = Some(match ev.key {
                Key::Left => current.saturating_sub(1),
                Key::Right => (current + 1).min(last),
                Key::Home => 0,
                Key::End => last,
                _ => return false,
            });
            state.hover = None;
            true
        })
}

pub(super) fn view(l: &Live, stats: &OpenCodeStats, wide: bool, k: &Kit) -> El {
    let state = &l.commands.stats;
    let mode = state.mode;
    let measured = available(stats, mode);
    let cost = measured && mode == Mode::Cost;
    let title = if !measured {
        "Daily steps"
    } else if cost {
        "Daily cost"
    } else {
        "Daily processed tokens"
    };
    let mut days: Vec<(NaiveDate, f64, Option<&StatsActivity>)> =
        Vec::with_capacity(stats.activity.len());
    let mut peak = 0_f64;
    for day in &stats.activity {
        let Ok(date) = day.date.parse::<NaiveDate>() else {
            continue;
        };
        if let Some(&(previous, _, _)) = days.last() {
            for gap in 1..(date - previous).num_days() {
                days.push((previous + chrono::Duration::days(gap), 0., None));
            }
        }
        let value = if measured {
            mode.amount(day.tokens, day.cost)
        } else {
            day.steps as f64
        };
        peak = peak.max(value);
        days.push((date, value, Some(day)));
    }
    if days.is_empty() {
        return col().child(ui::caption("No daily activity reported", k));
    }
    let last = days.len() - 1;
    let (unit, count) = ticks(peak);
    let height = if wide { 156. } else { 108. };
    let width = rune::memo::window_layout(PLOT)
        .map_or(600., |r| r[2])
        .max(1.);
    let points: Vec<_> = days
        .iter()
        .enumerate()
        .map(|(i, &(_, value, _))| {
            let x = if last == 0 {
                width * 0.5
            } else {
                i as f32 * width / last as f32
            };
            let y = height - 0.5 - (value / (unit * count as f64)) as f32 * (height - 1.);
            [x, y]
        })
        .collect();
    let selected = state.hover.or(state.cursor).map(|i| i.min(last));
    let readout = selected
        .map(|i| {
            let (date, value, day) = days[i];
            let number = if !measured {
                format!("{value:.0} {}", if value == 1. { "step" } else { "steps" })
            } else if cost && let Some(day) = day {
                daily_cost(day)
            } else {
                mode.format(value)
            };
            format!("{date} · {number}")
        })
        .unwrap_or_default();
    let tick = |value: String| {
        text(value)
            .font(TextStyle::new(11., 450.).lh(14.).features("'tnum' 1"))
            .color(k.c.text_muted)
    };
    let gutter = 56.;
    let y_labels = col()
        .w(gutter)
        .h(height + 14.)
        .justify_between()
        .items_end()
        .pr(12.)
        .children((0..=count).rev().map(|i| tick(axis(unit * i as f64, cost))));
    let date = |i: usize| tick(days[i].0.format("%b %-d").to_string().to_uppercase());
    let x_labels = row()
        .w_full()
        .pl(gutter)
        .justify_between()
        .child(date(0))
        .children((last >= 2).then(|| date(last.div_ceil(2))))
        .children((last > 0).then(|| date(last)));
    let mut heading = text(title).font(k.ty.ui_medium).color(k.c.text_base);
    if cost && stats.activity.iter().any(|d| d.estimated_cost) {
        heading = heading.help("≈ Daily estimates use each day’s share of tokens or steps.");
    }
    col()
        .key("usage-chart")
        .gap(8.)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .h(22.)
                .child(heading)
                .child(
                    tick(readout.clone())
                        .key("stats-activity-readout")
                        .truncate()
                        .shrink()
                        .min_w(0.),
                ),
        )
        .child(
            row().w_full().center_y().child(y_labels).child(
                plot(&points, selected, [width, height], count, k)
                    .role("img")
                    .label(title)
                    .a11y_value(readout),
            ),
        )
        .child(x_labels)
}
