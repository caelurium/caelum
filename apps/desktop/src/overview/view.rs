use rune::{El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, glyphs};

use super::{
    PreviewMode, Section, Tab, cards, inspector, navigation, next_waiting, on_key, pull_requests,
    refresh_all, sessions, statistics, worktrees,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    quiet_button, ui,
};

const COLUMN: f32 = 920.;
const INSPECTOR: f32 = 344.;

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
    let inset = if pane < 700. { 16. } else { 24. };
    let width = pane.min(COLUMN) - 2. * inset;
    let short = height < 350.;
    let compact = height < 680. || width < 700.;
    let gap = if short {
        4.
    } else if compact {
        8.
    } else {
        14.
    };
    let side_by_side = match state.tab {
        Tab::Sessions | Tab::PullRequests => width >= 820. && !l.review_in_split(),
        Tab::Worktrees => pane >= 1100.,
        Tab::Activity => false,
    };
    let active = sessions::Groups::new(l, "", false);
    let mut page = col()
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
        })
        .child(tab_bar(s, active.total(), width, k).mb(gap));
    if state.tab == Tab::Sessions {
        page = page.child(filters(&active, state.filter, width, k).mb(gap));
    } else {
        state.hold_approval_position.set(false);
    }

    let groups =
        if state.tab == Tab::Sessions && (state.archived || !state.search.text.trim().is_empty()) {
            sessions::Groups::new(l, &state.search.text, state.archived)
        } else {
            active
        };
    let preview = (side_by_side
        || (state.tab == Tab::PullRequests
            && state.preview_mode == PreviewMode::Requested
            && !l.review_in_split()))
    .then(|| inspector::view(s, &groups, k))
    .flatten();
    let inspector_width = if state.tab == Tab::Sessions {
        width * 0.44
    } else {
        INSPECTOR
    };
    state.frame.borrow_mut().side_by_side = side_by_side;
    let mut content = row().key("overview-content").w_full().grow(1.).min_h(0.);
    if preview.is_none() || side_by_side {
        let list_width = width
            - if preview.is_some() {
                inspector_width + 33.
            } else {
                0.
            };
        let body = match state.tab {
            Tab::Sessions => sessions::view(s, groups, list_width, k),
            Tab::PullRequests => pull_requests::view(s, list_width, k),
            Tab::Worktrees => worktrees::view(s, k, layers),
            Tab::Activity => col()
                .w_full()
                .gap(20.)
                .child(cards::view(s, width, compact, k))
                .child(statistics::inline(s, k, layers, width)),
        };
        let mut scroll = viewport("overview-scroll").grow(1.).child(body.pb(24.));
        if state.tab == Tab::Activity {
            scroll = state.frame.borrow_mut().ssh_viewport(scroll);
        } else if state.hold_approval_position.get() {
            // Keep the viewport here as approvals leave and re-enter Waiting.
            let hold = state.hold_approval_position.clone();
            scroll = scroll.no_scroll_anchor().on_scroll_offset(move |position| {
                if position.source != rune::ScrollSource::None {
                    hold.set(false);
                }
            });
        }
        content = content.child(scroll.scroll_bar(k));
    }
    if let Some(preview) = preview {
        let mut rail = viewport("overview-rail");
        if side_by_side {
            content = content.child(el().w(1.).mx(16.).h_full().fill(k.c.border_weak));
            rail = rail.w(inspector_width);
        } else {
            rail = rail.w_full();
        }
        content = content.child(rail.child(preview.pb(24.)).scroll_bar(k));
    }
    col()
        .key("conversation-overview")
        .role("region")
        .label("Overview")
        .w_full()
        .h_full()
        .min_h(0.)
        .min_w(0.)
        .child(page.child(content))
}

fn viewport(key: &str) -> El {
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

fn tab_bar(s: &Workspace, session_count: usize, width: f32, k: &Kit) -> El {
    let l = live(s);
    let pr_count = l.app.open_pull_requests().len();
    let worktree_count = worktrees::count(l);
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
            session_count,
        ),
        (
            Tab::PullRequests,
            "overview-tab-prs",
            "Pull requests",
            pr_count,
        ),
        (
            Tab::Worktrees,
            "overview-tab-worktrees",
            "Worktrees",
            worktree_count,
        ),
        (
            Tab::Activity,
            "overview-tab-activity",
            "Activity & usage",
            0,
        ),
    ] {
        tabs = tabs.child(
            ui::segment(title, l.overview.tab == tab, k)
                .key(key)
                .gap(5.)
                .children(
                    (count > 0 && (width >= 520. || (tab == Tab::Sessions && l.overview.archived)))
                        .then(|| {
                            text(count.to_string())
                                .font(k.ty.small)
                                .color(k.c.text_muted)
                        }),
                )
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    let o = &mut live_mut(s).overview;
                    o.tab = tab;
                    o.search.focused = tab != Tab::Activity;
                    navigation::search_changed(s, tx);
                    if tab == Tab::Activity {
                        statistics::load(s);
                    } else {
                        tx.focus_when_shown("overview-search", false);
                    }
                }),
        );
    }
    let controls = row()
        .key("overview-controls")
        .w_full()
        .center_y()
        .gap(6.)
        .child(tabs.flex_wrap().shrink().min_w(0.))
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
    let refresh = if l.overview.tab == Tab::Worktrees {
        quiet_button(&ui::REFRESH, "Refresh worktrees and cleanup eligibility")
            .on_press(worktrees::refresh)
    } else {
        quiet_button(&ui::REFRESH, "Refresh overview").on_press(refresh_all)
    }
    .build(k)
    .key("overview-refresh");
    let placeholder = match l.overview.tab {
        Tab::Sessions => "Filter sessions…",
        Tab::PullRequests => "Filter pull requests…",
        Tab::Worktrees => "Filter worktrees…",
        Tab::Activity => return controls.child(refresh),
    };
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
