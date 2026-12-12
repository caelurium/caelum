use super::{Browser, Destination, Turn, entries::excerpt, select, timeline_key};
use crate::{
    Workspace,
    context::EditMenu,
    live::{Live, live, live_mut},
    quiet_button, ui,
};
use caelum_core::application::{Entry, EntryKind, HistoryAction};
use chrono::{DateTime, Datelike, Local, NaiveDate};
use regex::Regex;
use rune::{Color, El, Icon, Span, col, el, icon, row, text, text_input};
use rune_kit::{IconButtonVariant, Kit, glyphs};
use std::rc::Rc;

const BOOKMARK_FILLED: Icon = Icon {
    name: "bookmark-filled",
    view: 16.0,
    body: r#"<path d="M4 2.5h8v11L8 10.7 4 13.5z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="currentColor"/>"#,
};

const REPLY: Icon = Icon {
    name: "timeline-reply",
    view: 16.0,
    body: r#"<path d="M3 3v5a2 2 0 0 0 2 2h8m-3.5-3.5L13 10l-3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn bookmark_filter(b: &Browser, k: &Kit) -> El {
    let button = if b.bookmarks {
        quiet_button(&BOOKMARK_FILLED, "Show all turns")
            .variant(IconButtonVariant::Ghost)
            .help("Show all turns")
    } else {
        quiet_button(&ui::BOOKMARK, "Show bookmarked turns only")
            .help("Show only bookmarked prompts and replies")
    };
    button
        .on_press_tx(|s: &mut Workspace, tx| {
            if let Some(b) = &mut live_mut(s).commands.turns {
                b.bookmarks = !b.bookmarks;
                b.selected = None;
                tx.scroll_to_y("timeline-scroll", 0.);
                tx.focus_when_shown("timeline-search", true);
            }
        })
        .build(k)
        .checked(b.bookmarks)
        .key("timeline-filter-bookmarked")
}

pub(super) fn search(b: &Browser, count: usize, loading: bool, creating: bool, k: &Kit) -> El {
    let label = if b.action.is_some() {
        "Find a turn"
    } else if b.bookmarks {
        "Search bookmarks"
    } else {
        "Find a prompt or reply"
    };
    let status = if creating {
        if matches!(b.action, Some((HistoryAction::Rewind, _))) {
            "Rewinding…".into()
        } else {
            "Creating branch…".into()
        }
    } else if loading {
        "Loading turns…".into()
    } else if !b.search.text.trim().is_empty() {
        format!("{count} match{}", if count == 1 { "" } else { "es" })
    } else {
        let item = if b.bookmarks { "bookmark" } else { "turn" };
        format!("{count} {item}{}", if count == 1 { "" } else { "s" })
    };
    row()
        .w_full()
        .h(32.)
        .pl(9.)
        .pr(if b.action.is_some() { 9. } else { 4. })
        .gap(7.)
        .center_y()
        .radius(6.)
        .fill(ui::tonal_fill(k))
        .focus_within_ring(1., 0., k.c.border_base)
        .child(
            icon(&glyphs::SEARCH, 14.)
                .color(k.c.icon_muted)
                .a11y_hidden(),
        )
        .child(
            text_input(&b.search, k.ty.ui)
                .single_line()
                .label(label)
                .placeholder(format!("{label}…"), k.c.text_muted)
                .color(k.c.text_base)
                .selection_color(k.selection())
                .min_w(0.)
                .grow(1.)
                .h(30.)
                .py(5.)
                .edit_menu_changed(
                    "timeline-search",
                    |s| Some(&mut live_mut(s).commands.turns.as_mut()?.search),
                    |s, tx| {
                        if let Some(b) = &mut live_mut(s).commands.turns {
                            b.selected = None;
                        }
                        tx.scroll_to_y("timeline-scroll", 0.);
                    },
                )
                .on_input_key(timeline_key),
        )
        .children(
            (count > 0 || loading || creating)
                .then(|| ui::caption(status, k).truncate().role("status")),
        )
        .children(b.action.is_none().then(|| bookmark_filter(b, k)))
}

pub(super) fn list(
    l: &Live,
    b: &Browser,
    rows: Vec<Turn>,
    query: Option<Regex>,
    disabled: bool,
    k: &Kit,
) -> El {
    let index = b.index;
    let route = l.panels.route_id();
    let active = rows
        .iter()
        .position(|t| Some(&t.key) == b.selected.as_ref());
    let filtered = b.bookmarks;
    let today = local_time(l.feed.displayed_at()).map(|at| at.date_naive());
    let k = k.clone();
    let rows = Rc::new(rows);
    let keys = rows.clone();
    col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .role("list")
        .label("Conversation turns")
        .virtual_rows(
            rows.len(),
            58.,
            move |_: &Workspace, i| keys[i].key.clone().into(),
            move |s: &Workspace, i| {
                let turn = &rows[i];
                let date = day_change(&rows, i, today);
                let marker = matches!(turn.destination, Destination::Entry { .. }).then(|| {
                    let first = i == 0 || date.is_some();
                    let last = i + 1 == rows.len() || day_change(&rows, i + 1, today).is_some();
                    rail(turn.current, first, last, &k)
                });
                let entries = &live(s).app.sessions[index].conversation.entries;
                let target = rows.clone();
                let button = turn_button(
                    entries,
                    turn,
                    marker,
                    active == Some(i),
                    filtered,
                    query.as_ref(),
                    &k,
                )
                .key(format!("choose-{}", turn.key))
                .disabled(disabled)
                .on_press_tx(move |s: &mut Workspace, tx| select(s, &target[i], route, tx));
                col()
                    .w_full()
                    .children(date.map(|day| heading(day, today, &k)))
                    .child(button)
            },
        )
}

fn local_time(at: u64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp_millis(at.try_into().ok()?).map(|at| at.with_timezone(&Local))
}

// Undated turns stay in order without splitting a day or acquiring an invented date.
fn day_change(rows: &[Turn], i: usize, today: Option<NaiveDate>) -> Option<NaiveDate> {
    let day = local_time(rows[i].at?)?.date_naive();
    let previous = rows[..i].iter().rev().find_map(|turn| turn.at);
    let prior_day = previous.and_then(local_time).map(|at| at.date_naive());
    (prior_day.or(today) != Some(day)).then_some(day)
}

fn heading(day: NaiveDate, today: Option<NaiveDate>, k: &Kit) -> El {
    let title = match today {
        Some(now) if day == now => "Today".into(),
        Some(now) if now.pred_opt() == Some(day) => "Yesterday".into(),
        Some(now) if now.year() == day.year() => day.format("%b %-d").to_string(),
        _ => day.format("%b %-d, %Y").to_string(),
    };
    row()
        .w_full()
        .px(6.)
        .pt(6.)
        .pb(4.)
        .gap(10.)
        .center_y()
        .child(ui::caption(title, k).font(k.ty.small_medium))
        .child(el().grow(1.).h(1.).fill(k.c.border_weak))
}

fn rail(current: bool, first: bool, last: bool, k: &Kit) -> El {
    let line = |hidden| {
        el().w(1.).fill(if hidden {
            Color::TRANSPARENT
        } else {
            k.c.border_base
        })
    };
    let dot = el().size(6., 6.).radius(3.);
    col()
        .w(12.)
        .self_stretch()
        .items_center()
        .gap(3.)
        .child(line(first).h(11.))
        .child(if current {
            dot.fill(k.c.text_accent)
        } else {
            dot.border(1., k.c.icon_muted)
        })
        .child(line(last).grow(1.))
        .a11y_hidden()
}

fn highlighted(value: &str, query: Option<&Regex>, k: &Kit) -> El {
    let spans = query
        .into_iter()
        .flat_map(|pattern| pattern.find_iter(value))
        .map(|hit| {
            Span::new(hit.start(), hit.end())
                .color(k.c.text_accent)
                .bg(k.alpha(k.c.text_accent, 0.14), 1.)
                .bold()
        })
        .collect::<Vec<_>>();
    text(value)
        .spans(spans)
        .min_w(0.)
        .wrap_anywhere()
        .help_when_truncated(value)
}

fn turn_button(
    entries: &[Entry],
    turn: &Turn,
    marker: Option<El>,
    selected: bool,
    filtered: bool,
    query: Option<&Regex>,
    k: &Kit,
) -> El {
    let (label, context, reply) = match &turn.destination {
        Destination::Entry {
            position, context, ..
        } => {
            let Some(target) = entries.get(*position) else {
                return el();
            };
            let mut label = excerpt(target, query);
            if label.is_empty() {
                label = "Attached context".into();
            }
            let context = context
                .and_then(|pos| entries.get(pos))
                .map(|entry| excerpt(entry, query))
                .filter(|text| !text.is_empty());
            (label, context, target.kind() == EntryKind::Assistant)
        }
        Destination::Boundary {
            label, newer_turns, ..
        } => {
            let context = match newer_turns {
                0 => "Latest turn".into(),
                1 => "1 turn earlier".into(),
                n => format!("{n} turns earlier"),
            };
            (label.clone(), Some(context), false)
        }
    };
    let mut accessible = label.clone();
    if reply {
        accessible.push_str(", reply");
    }
    let mut title = row()
        .w_full()
        .gap(6.)
        .children(reply.then(|| icon(&REPLY, 14.).color(k.c.icon_muted).mt(2.).a11y_hidden()))
        .child(
            highlighted(&label, query, k)
                .max_lines(3)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .grow(1.),
        );
    if turn.bookmarked {
        accessible.push_str(", bookmarked");
        if !filtered {
            title = title.child(
                icon(&BOOKMARK_FILLED, 12.)
                    .mt(3.)
                    .color(k.c.icon_muted)
                    .a11y_hidden(),
            );
        }
    }
    if let Some(status) = turn.status {
        accessible.push_str(", ");
        accessible.push_str(status.label());
        title = title.child(
            text(status.label())
                .font(k.ty.small_medium)
                .color(status.color(k))
                .mt(1.),
        );
    } else if let Some(at) = turn.at.and_then(local_time) {
        let time = at.format("%H:%M").to_string();
        accessible.push_str(", ");
        accessible.push_str(&time);
        title = title.child(ui::metadata(time, k).mt(1.));
    }
    if turn.current {
        accessible.push_str(", current turn");
    }
    let mut copy = col().min_w(0.).grow(1.).py(8.).gap(3.).child(title);
    if let Some(context) = context {
        accessible.push_str(if reply { ", prompt: " } else { ", " });
        accessible.push_str(&context);
        copy = copy.child(
            highlighted(&context, query, k)
                .max_lines(2)
                .w_full()
                .font(k.ty.small)
                .color(k.c.text_muted),
        );
    }
    k.interactive(
        row()
            .w_full()
            .pl(6.)
            .pr(8.)
            .gap(8.)
            .radius(6.)
            .fill(if selected {
                k.c.pressed
            } else {
                Color::TRANSPARENT
            })
            .children(marker)
            .child(copy),
    )
    .role("button")
    .label(accessible)
    .focusable(true)
    .focus_ring(1.5, 0., k.c.border_focus)
}
