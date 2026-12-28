use rune::{El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, glyphs};

use super::{
    Section, Tab, navigation, next_waiting, on_key, pull_requests, refresh_all, sessions, worktrees,
};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    quiet_button, ui,
};

const COLUMN: f32 = 920.;

pub fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let state = &l.overview;
    state.frame.borrow_mut().reset();
    if let Some(owner) = state.pending_bookmark.get()
        && let Some(mark) = l.reading_bookmark_for("live", owner)
    {
        state.pending_bookmark.set(None);
        *state.captured_bookmark.borrow_mut() = Some(mark);
    }
    let [_, _, pane, height] = rune::memo::window_layout("conversation-overview")
        .or_else(|| rune::memo::window_layout("main-pane"))
        .unwrap_or([0., 0., l.window_width.get(), 900.]);
    let page = col()
        .key("conversation-overview")
        .w_full()
        .h_full()
        .min_h(0.)
        .min_w(0.);
    if state.tab != Tab::Sessions {
        state.hold_approval_position.set(false);
    }
    let inset = if pane < 700. { 16. } else { 24. };
    let width = pane.min(COLUMN) - 2. * inset;
    let (side_by_side, inspector_width) = match state.tab {
        Tab::PullRequests => return page.child(pull_requests::view(s, pane, height, k, layers)),
        Tab::Sessions => (width >= 820. && !l.review_in_split(), width * 0.44),
        Tab::Worktrees => (pane >= 1100., 344.),
    };
    state.frame.borrow_mut().side_by_side = side_by_side;
    let short = height < 350.;
    let compact = height < 680. || width < 700.;
    let gap = if short {
        4.
    } else if compact {
        8.
    } else {
        14.
    };
    let mut column = col()
        .w_full()
        .max_w(COLUMN)
        .self_center()
        .h_full()
        .min_h(0.)
        .px(inset)
        .pt(if short {
            4.
        } else if compact {
            12.
        } else {
            20.
        });
    let (body, preview) = if state.tab == Tab::Sessions {
        // The filters always describe live work, even when browsing the archive.
        let active = sessions::Groups::new(l, "", false);
        let counters = filters(&active, state.filter, width, k);
        let active_count = active.total();
        let query = state.search.text.trim();
        let groups = if state.archived || !query.is_empty() {
            sessions::Groups::new(l, query, state.archived)
        } else {
            active
        };
        let count = if state.archived {
            query.is_empty().then(|| groups.total())
        } else {
            Some(active_count)
        };
        column = column
            .child(tab_bar(l, count, width, k).mb(gap))
            .child(counters.mb(gap));
        sessions::view(s, groups, width, inspector_width, k)
    } else {
        column = column.child(tab_bar(l, None, width, k).mb(gap));
        worktrees::view(s, k, layers)
    };
    let mut content = row().key("overview-content").w_full().grow(1.).min_h(0.);
    let mut scroll = viewport("overview-scroll").grow(1.).child(body.pb(24.));
    if state.hold_approval_position.get() {
        // Keep the viewport here as approvals leave and re-enter Waiting.
        let hold = state.hold_approval_position.clone();
        scroll = scroll.no_scroll_anchor().on_scroll_offset(move |position| {
            if position.source != rune::ScrollSource::None {
                hold.set(false);
            }
        });
    }
    content = content.child(scroll.scroll_bar(k));
    if let Some(preview) = preview {
        content = content.child(el().w(1.).mx(16.).h_full().fill(k.c.border_weak));
        let rail = viewport("overview-rail").w(inspector_width);
        content = content.child(rail.child(preview.pb(24.)).scroll_bar(k));
    }
    page.role("region")
        .label("Overview")
        .child(column.child(content))
}

pub(super) fn viewport(key: &str) -> El {
    col()
        .key(key)
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
}

fn filters(groups: &sessions::Groups, filter: Option<Section>, width: f32, k: &Kit) -> El {
    let mut bar = row()
        .key("overview-filters")
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(if width < 400. { 3. } else { 6. });
    for section in Section::ALL {
        let count = groups.count(section);
        let selected = filter == Some(section);
        if count == 0 && !selected {
            continue;
        }
        let (key, name) = match section {
            Section::Waiting => ("overview-requests", "waiting"),
            Section::Unread => ("overview-filter-unread", "unread"),
            Section::Running => ("overview-filter-running", "running"),
            Section::Settled => ("overview-filter-settled", "settled"),
        };
        let label = format!("{count} {name}");
        let ink = if section == Section::Waiting {
            k.c.warning.fg
        } else if selected {
            k.c.text_base
        } else {
            k.c.text_muted
        };
        let action = row()
            .center_y()
            .gap(4.)
            .h(24.)
            .px(if width < 400. { 5. } else { 8. })
            .radius(k.radius.md)
            .hover_fill(k.c.hover)
            .fill(if selected {
                ui::tonal_fill(k)
            } else {
                rune::Color::TRANSPARENT
            })
            .child(
                text(&label)
                    .font(k.ty.small_medium)
                    .color(ink)
                    .group_color(k.c.text_base),
            );
        let button = ui::inline_action(action, k).key(key).label(label);
        bar = bar.child(if section == Section::Waiting {
            button
                .child(icon(&glyphs::ARROW_RIGHT, 12.).color(ink).a11y_hidden())
                .help("Highlight the next session waiting for you")
                .on_press(next_waiting)
        } else {
            button
                .children(selected.then(|| icon(&glyphs::CLOSE, 12.).color(ink).a11y_hidden()))
                .help(if selected {
                    "Show all sessions".into()
                } else {
                    format!("Show only {name} sessions")
                })
                .focus_selected(selected)
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    let o = &mut live_mut(s).overview;
                    o.archived = false;
                    o.filter = (!selected).then_some(section);
                    navigation::search_changed(s, tx);
                })
        });
    }
    bar
}

fn tabs(l: &Live, session_count: Option<usize>, width: f32, k: &Kit) -> El {
    let archived = l.overview.archived;
    let show_counts = width >= 520.;
    let mut tabs = ui::segmented_track().key("overview-tabs").label("Overview");
    for (tab, key, title, count) in [
        (
            Tab::Sessions,
            "overview-tab-sessions",
            if archived { "Archived" } else { "Sessions" },
            (show_counts || archived).then(|| {
                session_count.unwrap_or_else(|| l.app.dashboard_sessions("", archived).len())
            }),
        ),
        (
            Tab::Worktrees,
            "overview-tab-worktrees",
            "Worktrees",
            show_counts.then(|| worktrees::count(l)),
        ),
    ] {
        tabs = tabs.child(
            ui::segment(title, l.overview.tab == tab, k)
                .key(key)
                .gap(5.)
                .children(
                    count
                        .filter(|&n| n > 0)
                        .map(|n| text(n.to_string()).font(k.ty.small).color(k.c.text_muted)),
                )
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    super::select_tab(s, tab, tx)
                }),
        );
    }
    tabs
}

fn tab_bar(l: &Live, session_count: Option<usize>, width: f32, k: &Kit) -> El {
    let controls = row()
        .key("overview-controls")
        .w_full()
        .center_y()
        .gap(6.)
        .child(
            tabs(l, session_count, width, k)
                .flex_wrap()
                .shrink()
                .min_w(0.),
        )
        .child(el().grow(1.).min_w(0.))
        .children((l.overview.tab == Tab::Sessions).then(|| {
            quiet_button(
                &ui::ARCHIVE,
                if l.overview.archived {
                    "Show active sessions"
                } else {
                    "Show archived sessions"
                },
            )
            .expanded(l.overview.archived)
            .on_press(|s: &mut Workspace, tx: &mut rune::Tx| {
                let o = &mut live_mut(s).overview;
                o.archived = !o.archived;
                o.filter = None;
                navigation::search_changed(s, tx);
            })
            .build(k)
            .key("overview-archived")
        }));
    let (placeholder, refresh) = if l.overview.tab == Tab::Worktrees {
        (
            "Filter worktrees…",
            quiet_button(&ui::REFRESH, "Refresh worktrees and cleanup eligibility")
                .on_press(worktrees::refresh),
        )
    } else {
        (
            "Filter sessions…",
            quiet_button(&ui::REFRESH, "Refresh overview").on_press(refresh_all),
        )
    };
    let refresh = refresh.build(k).key("overview-refresh");
    let search = ui::picker::sidebar(
        ui::picker::input(&l.overview.search, "Filter overview", placeholder, k)
            .on_input_key(on_key),
        "overview-search",
        &l.overview.search,
        |s| Some(&mut live_mut(s).overview.search),
        navigation::search_changed,
        k,
    );
    if width < 740. {
        col()
            .w_full()
            .gap(4.)
            .child(controls.child(refresh))
            .child(search)
    } else {
        controls.child(search.w(232.)).child(refresh)
    }
}
