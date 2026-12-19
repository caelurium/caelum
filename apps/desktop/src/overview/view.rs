use rune::{El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, glyphs};

use super::{
    Section, Tab, cards, next_waiting, on_key, pull_requests, refresh_all, sessions, worktrees,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    quiet_button, ui,
};

pub fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    l.overview.frame.borrow_mut().reset();
    if let Some(owner) = l.overview.pending_bookmark.get()
        && let Some(mark) = l.reading_bookmark_for("live", owner)
    {
        l.overview.pending_bookmark.set(None);
        *l.overview.captured_bookmark.borrow_mut() = Some(mark);
    }
    let pane = rune::memo::window_layout("conversation-overview")
        .or_else(|| rune::memo::window_layout("main-pane"))
        .unwrap_or([0.0, 0.0, 980.0, 900.0]);
    let wide = pane[2] >= 900.;
    let open = if wide {
        l.overview.sidebar_open.unwrap_or(pane[2] >= 1100.)
    } else {
        l.overview.summary_open
    };
    let sidebar = wide && open;
    l.overview.frame.borrow_mut().sidebar = sidebar;
    let preview = sidebar.then(|| super::inspector::view(s, k)).flatten();
    l.overview.frame.borrow_mut().metrics = open && preview.is_none();
    let pane_width = pane[2] - if sidebar { 321. } else { 0. };
    let compact = pane_width < 700.0 || pane[3] < 680.0;
    let short = pane[3] < 350.;
    let active = sessions::Groups::new(l, "", false);
    let filter = l
        .overview
        .filter
        .filter(|_| l.overview.tab == Tab::Sessions);
    let footer = status_bar(&active, filter, pane_width, k).child(summary_toggle(
        open,
        wide,
        preview.is_some(),
        pane_width < 560.,
        k,
    ));
    let tabs = tab_bar(s, active.total(), pane_width, k);
    let body = match l.overview.tab {
        Tab::Sessions => {
            let groups = if l.overview.archived || !l.overview.search.text.trim().is_empty() {
                sessions::Groups::new(l, &l.overview.search.text, l.overview.archived)
            } else {
                active
            };
            sessions::view(s, groups, pane_width, k)
        }
        Tab::PullRequests => pull_requests::view(s, pane_width, k),
        Tab::Worktrees => worktrees::view(s, k, layers),
    };
    let gap = if short {
        4.
    } else if compact {
        8.
    } else {
        12.
    };
    let page = col()
        .grow(1.)
        .min_w(0.)
        .h_full()
        .min_h(0.0)
        .px(if compact { 16.0 } else { 28.0 })
        .pt(if short {
            4.
        } else if compact {
            12.
        } else {
            18.
        })
        .pb(if short { 4. } else { 8. })
        .child(tabs.mb(gap));
    let mut scroll = col()
        .key("overview-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if l.overview.tab != Tab::Sessions {
        l.overview.hold_approval_position.set(false);
    } else if l.overview.hold_approval_position.get() {
        // Keep the viewport here as approvals leave and re-enter Waiting.
        // Resume normal row anchoring once the user navigates elsewhere.
        let hold = l.overview.hold_approval_position.clone();
        scroll = scroll.no_scroll_anchor().on_scroll_offset(move |position| {
            if position.source != rune::ScrollSource::None {
                hold.set(false);
            }
        });
    }
    let metrics = (open && !wide).then(|| cards::view(s, pane_width, compact, k));
    let page = match metrics {
        None => page.child(scroll.child(body).scroll_bar(k)),
        // A stacked split doesn't have room for two usable scroll areas.
        Some(metrics) if pane[3] < 440. => {
            let mut frame = l.overview.frame.borrow_mut();
            frame.inline_metrics = true;
            let scroll = scroll.child(metrics).child(ui::divider(k)).child(body);
            page.child(frame.ssh_viewport(scroll).scroll_bar(k))
        }
        Some(metrics) => {
            let usage = col()
                .key("overview-usage")
                .w_full()
                .max_h(pane[3] * 0.42)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(metrics)
                .scroll_bar(k);
            page.child(scroll.child(body).scroll_bar(k))
                .child(ui::divider(k))
                .child(l.overview.frame.borrow_mut().ssh_viewport(usage))
        }
    };
    let mut overview = row().key("conversation-overview").child(
        page.child(ui::divider(k))
            .child(footer.mt(if short { 2. } else { 6. })),
    );
    if sidebar {
        let rail = col()
            .key("overview-rail")
            .w(320.)
            .h_full()
            .min_h(0.)
            .fill(k.c.layer_01)
            .px(10.)
            .py(20.)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(preview.unwrap_or_else(|| cards::view(s, 300., false, k)))
            .scroll_bar(k);
        overview = overview
            .child(el().w(1.).h_full().fill(k.c.border_weak))
            .child(l.overview.frame.borrow_mut().ssh_viewport(rail));
    }
    overview
        .role("region")
        .label("Overview")
        .w_full()
        .h_full()
        .min_h(0.0)
        .min_w(0.)
}

fn summary_toggle(open: bool, wide: bool, preview: bool, narrow: bool, k: &Kit) -> El {
    let expanded = open && !preview;
    let chevron = match (wide, expanded) {
        (true, true) => &glyphs::CHEVRON_RIGHT,
        (true, false) => &glyphs::CHEVRON_LEFT,
        (false, true) => &glyphs::CHEVRON_DOWN,
        (false, false) => &glyphs::CHEVRON_UP,
    };
    ui::inline_action(
        row()
            .center_y()
            .h(26.0)
            .px(7.0)
            .gap(5.0)
            .radius(6.0)
            .child(
                ui::caption(if narrow { "Usage" } else { "Activity & usage" }, k)
                    .group_color(k.c.text_base),
            )
            .child(
                icon(chevron, 12.)
                    .color(k.c.icon_muted)
                    .group_color(k.c.icon_base)
                    .a11y_hidden(),
            ),
        k,
    )
    .key("overview-summary-toggle")
    .label("Activity & usage")
    .expanded(expanded)
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
        let state = &mut live_mut(s).overview;
        if preview {
            state.cursor = None;
        } else if wide {
            state.sidebar_open = Some(!open);
        } else {
            state.summary_open = !open;
            if !open {
                tx.scroll_key_to("overview-cards", 0.);
            }
        }
    })
}

fn status_bar(groups: &sessions::Groups, filter: Option<Section>, width: f32, k: &Kit) -> El {
    let narrow = width < 560.;
    let mut bar = row()
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(if narrow { 2. } else { 6. });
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
        let mut action = row()
            .center_y()
            .gap(4.)
            .h(26.)
            .px(if narrow { 4. } else { 7. })
            .radius(k.radius.md)
            .child(
                text(&label)
                    .font(k.ty.small_medium)
                    .color(ink)
                    .group_color(k.c.text_base),
            );
        if section == Section::Waiting {
            action = action.child(icon(&glyphs::ARROW_RIGHT, 12.).color(ink).a11y_hidden());
        } else if selected {
            action = action
                .fill(ui::tonal_fill(k))
                .child(icon(&glyphs::CLOSE, 12.).color(ink).a11y_hidden());
        }
        let button = ui::inline_action(action, k).key(key).label(label);
        bar = bar.child(if section == Section::Waiting {
            button
                .help("Highlight the next session waiting for you")
                .on_press(next_waiting)
        } else {
            button
                .help(if selected {
                    "Show all sessions".into()
                } else {
                    format!("Show only {name} sessions")
                })
                .focus_selected(selected)
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    let o = &mut live_mut(s).overview;
                    o.tab = Tab::Sessions;
                    o.archived = false;
                    o.filter = (!selected).then_some(section);
                    super::navigation::search_changed(s, tx);
                })
        });
    }
    bar.child(el().min_w(0.).grow(1.))
}

fn tab_bar(s: &Workspace, session_count: usize, width: f32, k: &Kit) -> El {
    let l = live(s);
    let pr_count = l.app.open_pull_requests().len();
    let worktree_count = worktrees::count(l);
    let placeholder = match l.overview.tab {
        Tab::Sessions => "Filter sessions…",
        Tab::PullRequests => "Filter pull requests…",
        Tab::Worktrees => "Filter worktrees…",
    };
    let search = ui::picker::sidebar(
        ui::picker::input(&l.overview.search, "Filter overview", placeholder, k)
            .on_input_key(on_key),
        "overview-search",
        &l.overview.search,
        |s| Some(&mut live_mut(s).overview.search),
        super::navigation::search_changed,
        k,
    );
    let (sessions, session_count) = if l.overview.archived {
        ("Archived", l.app.dashboard_sessions("", true).len())
    } else {
        ("Sessions", session_count)
    };
    let mut tabs = ui::segmented_track().key("overview-tabs").label("Overview");
    for (tab, key, title, count) in [
        (
            Tab::Sessions,
            "overview-tab-sessions",
            sessions,
            Some(session_count),
        ),
        (
            Tab::PullRequests,
            "overview-tab-prs",
            "Pull requests",
            (pr_count > 0).then_some(pr_count),
        ),
        (
            Tab::Worktrees,
            "overview-tab-worktrees",
            "Worktrees",
            (worktree_count > 0).then_some(worktree_count),
        ),
    ] {
        tabs = tabs.child(
            ui::segment(title, l.overview.tab == tab, k)
                .key(key)
                .gap(5.0)
                .children(count.map(|n| text(n.to_string()).font(k.ty.small).color(k.c.text_muted)))
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    live_mut(s).overview.tab = tab;
                    super::navigation::search_changed(s, tx);
                }),
        );
    }
    let controls = row()
        .key("overview-controls")
        .w_full()
        .center_y()
        .gap(if width < 700. { 5. } else { 8. })
        .child(tabs)
        .child(el().grow(1.0).min_w(0.0))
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
                super::navigation::search_changed(s, tx);
            })
            .build(k)
            .key("overview-archived")
        }));
    let refresh = quiet_button(&ui::REFRESH, "Refresh overview")
        .on_press(refresh_all)
        .build(k)
        .key("overview-refresh");
    if width < 560. {
        col()
            .w_full()
            .gap(4.)
            .child(controls.child(refresh))
            .child(search)
    } else {
        controls
            .child(search.w(if width < 700. { 152. } else { 232. }))
            .child(refresh)
    }
}
