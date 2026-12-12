use caelum_core::application::SessionBucket;
use rune::{El, Icon, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar};

use super::{
    SETTLED, Tab, WAITING, cards, next_waiting, on_key, pull_requests, refresh_all,
    running_spinner, sessions, worktrees,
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
    let pane_width = pane[2];
    let compact = pane_width < 700.0 || pane[3] < 680.0;
    let short = pane[3] < 350.;
    let all_sessions = l.app.dashboard_sessions("", false);
    let (mut waiting, mut running, mut settled) = (0usize, 0usize, 0usize);
    for id in &all_sessions {
        match l.app.session_bucket(id) {
            SessionBucket::Waiting => waiting += 1,
            SessionBucket::Running => running += 1,
            SessionBucket::Settled => settled += 1,
        }
    }
    let pr_count = l.app.open_pull_requests().len();
    let worktree_count = worktrees::count(l);
    let header = row()
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(if pane_width < 560. { 5. } else { 14. })
        .child(status_counter(
            &WAITING,
            format!("{waiting} waiting"),
            if waiting > 0 {
                k.c.warning.fg
            } else {
                k.c.text_muted
            },
            "overview-requests",
            "Highlight the next session waiting for you",
            k,
        ))
        .child(status_filter_badge(
            running_spinner(
                13.0,
                if running > 0 {
                    k.c.text_accent
                } else {
                    k.c.text_muted
                },
                running > 0,
            ),
            format!("{running} running"),
            SessionBucket::Running,
            l.overview.bucket_filter == Some(SessionBucket::Running),
            "overview-filter-running",
            "Filter to running sessions",
            k,
        ))
        .child(status_filter_badge(
            icon(&SETTLED, 13.0).color(k.c.success.fg).a11y_hidden(),
            format!("{settled} settled"),
            SessionBucket::Settled,
            l.overview.bucket_filter == Some(SessionBucket::Settled),
            "overview-filter-settled",
            "Filter to settled sessions",
            k,
        ))
        .child(el().min_w(0.0).grow(1.0))
        .child(summary_toggle(
            l.overview.summary_open,
            pane_width < 480.,
            k,
        ));
    let tabs = tab_bar(
        s,
        all_sessions.len(),
        pr_count,
        worktree_count,
        pane_width,
        k,
    );
    let body = match l.overview.tab {
        Tab::Sessions => sessions::view(s, compact, k),
        Tab::PullRequests => pull_requests::view(s, k),
        Tab::Worktrees => worktrees::view(s, k, layers),
    };
    let gap = if short {
        4.
    } else if compact {
        12.
    } else {
        18.
    };
    let mut page = col()
        .w_full()
        .max_w(1040.0)
        .h_full()
        .min_h(0.0)
        .px(if compact { 16.0 } else { 28.0 })
        .pt(if short {
            6.
        } else if compact {
            14.
        } else {
            24.
        })
        .pb(if short {
            4.
        } else if compact {
            10.
        } else {
            18.
        })
        .gap(gap)
        .child(header);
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
    let summary = if l.overview.summary_open {
        col()
            .w_full()
            .gap(if compact { 8.0 } else { 10.0 })
            .child(ui::divider(k))
            .child(cards::view(s, pane_width, compact, k))
            .child(ui::divider(k))
    } else {
        ui::divider(k)
    };
    let mut overview = col().key("conversation-overview");
    if l.overview.summary_open && (short || pane_width < cards::SINGLE_ROW_WIDTH) {
        scroll = scroll.gap(gap).child(summary).child(tabs);
        scroll = l.overview.frame.borrow_mut().ssh_viewport(scroll);
    } else {
        page = page.child(summary).child(tabs);
        if l.overview.summary_open {
            overview = l.overview.frame.borrow_mut().ssh_viewport(overview);
        }
    }
    overview
        .role("region")
        .label("Overview")
        .w_full()
        .h_full()
        .min_h(0.0)
        .items_center()
        .child(page.child(scroll.child(body).scroll_bar(k)))
}

fn summary_toggle(open: bool, narrow: bool, k: &Kit) -> El {
    k.interactive(
        row()
            .center_y()
            .h(26.0)
            .px(7.0)
            .gap(5.0)
            .radius(6.0)
            .child(ui::caption(
                if narrow { "Usage" } else { "Activity & usage" },
                k,
            ))
            .child(ui::disclosure(open, k)),
    )
    .key("overview-summary-toggle")
    .role("button")
    .label("Activity & usage")
    .expanded(open)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press(|s: &mut Workspace| {
        let open = &mut live_mut(s).overview.summary_open;
        *open = !*open;
    })
}

fn status_counter(
    glyph: &'static Icon,
    label: String,
    tone: rune::Color,
    key: &'static str,
    help: &'static str,
    k: &Kit,
) -> El {
    k.interactive(
        row()
            .center_y()
            .gap(5.0)
            .h(26.0)
            .px(7.0)
            .radius(6.0)
            .child(icon(glyph, 13.0).color(tone).a11y_hidden())
            .child(text(&label).font(k.ty.small_medium).color(k.c.text_muted)),
    )
    .key(key)
    .role("button")
    .label(label)
    .help(help)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press_tx(next_waiting)
}

fn status_filter_badge(
    lead: El,
    label: String,
    bucket: SessionBucket,
    active: bool,
    key: &'static str,
    help: &'static str,
    k: &Kit,
) -> El {
    k.interactive(
        row()
            .center_y()
            .gap(5.0)
            .h(26.0)
            .px(7.0)
            .radius(6.0)
            .fill(if active {
                ui::tonal_fill(k)
            } else {
                rune::Color::TRANSPARENT
            })
            .child(lead)
            .child(text(&label).font(k.ty.small_medium).color(if active {
                k.c.text_base
            } else {
                k.c.text_muted
            })),
    )
    .key(key)
    .role("button")
    .label(label)
    .help(help)
    .focusable(true)
    .focus_selected(active)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press_tx(move |s: &mut Workspace, tx| {
        let o = &mut live_mut(s).overview;
        o.tab = Tab::Sessions;
        o.archived = false;
        o.bucket_filter = (o.bucket_filter != Some(bucket)).then_some(bucket);
        super::navigation::search_changed(s, tx);
    })
}

fn tab_bar(
    s: &Workspace,
    session_count: usize,
    pr_count: usize,
    worktree_count: usize,
    width: f32,
    k: &Kit,
) -> El {
    let l = live(s);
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
    let mut tabs = ui::segmented_track().label("Overview");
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
                .on_press_tx(move |s: &mut Workspace, tx| {
                    live_mut(s).overview.tab = tab;
                    super::navigation::search_changed(s, tx);
                }),
        );
    }
    let controls = row()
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
            .on_press_tx(|s: &mut Workspace, tx| {
                let o = &mut live_mut(s).overview;
                o.archived = !o.archived;
                o.bucket_filter = None;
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
