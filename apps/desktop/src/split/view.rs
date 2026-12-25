use rune::{Cursor, Cx, Drag, El, Phase, Tx, col, row, text};
use rune_kit::{Kit, glyphs};

use crate::{
    Workspace,
    live::{live, live_mut},
    quiet_button, ui,
};

use super::{
    ActivePane, SecondaryPane, SplitOrientation, bring_to_view, close, focus_pane, swap,
    toggle_orientation,
};

static SWAP: rune::Icon = rune::Icon {
    name: "swap-panes",
    view: 16.,
    body: r#"<path d="M2 5h11l-3-3m4 9H3l3 3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

impl SplitOrientation {
    pub(crate) fn icon(self) -> &'static rune::Icon {
        static COLUMNS: rune::Icon = rune::Icon {
            name: "split-columns",
            view: 16.,
            body: r#"<rect x="1.5" y="2" width="13" height="12" rx="2" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M8 2v12" stroke="currentColor" stroke-width="1.3"/>"#,
        };
        static ROWS: rune::Icon = rune::Icon {
            name: "split-rows",
            view: 16.,
            body: r#"<rect x="1.5" y="2" width="13" height="12" rx="2" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M1.5 8h13" stroke="currentColor" stroke-width="1.3"/>"#,
        };
        match self {
            Self::Vertical => &COLUMNS,
            Self::Horizontal => &ROWS,
        }
    }
}

fn pane_actions(s: &Workspace, k: &Kit, can_swap: bool) -> El {
    let l = live(s);
    let conversation = l.panels.screen == crate::panels::Screen::Conversation;
    let next = l.split.orientation.opposite();
    let toggle_label = match next {
        SplitOrientation::Horizontal => "Stack panes",
        SplitOrientation::Vertical => "Show panes side by side",
    };
    row()
        .center_y()
        .gap(2.0)
        .children(
            ((!can_swap || l.panels.screen == crate::panels::Screen::Overview)
                && l.split.offscreen(l.window_width.get()).next().is_some())
            .then(|| switcher(s, k)),
        )
        .children(l.review_in_split().then(|| {
            quiet_button(&ui::EXPAND, "Expand review")
                .on_press(crate::panels::expand_review)
                .build(k)
                .key("review-expand")
        }))
        .children((conversation && can_swap && !l.managed_primary()).then(|| {
            quiet_button(&SWAP, "Swap split panes")
                .on_press(swap)
                .build(k)
                .key("split-swap")
        }))
        .children(l.split.can_toggle(l.window_width.get()).then(|| {
            quiet_button(next.icon(), toggle_label)
                .on_press(toggle_orientation)
                .build(k)
                .key("split-toggle-orientation")
        }))
        .child(
            quiet_button(&glyphs::CLOSE, "Close split pane")
                .on_press(close)
                .build(k)
                .key("split-close"),
        )
}

fn secondary_title(s: &Workspace, k: &Kit, secondary: &SecondaryPane) -> (El, bool) {
    match secondary {
        SecondaryPane::Session(index) => (crate::live::session_heading(s, k, *index, true), true),
        SecondaryPane::Review(_, _) => (
            text("Pull request")
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate()
                .min_w(0.0),
            false,
        ),
        SecondaryPane::Overview => (
            text(live(s).overview.title())
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate()
                .min_w(0.0),
            false,
        ),
    }
}

pub fn toolbar_heading(
    s: &Workspace,
    k: &Kit,
    cx: &Cx<Workspace>,
    window_width: f32,
    pane_border: rune::Color,
) -> El {
    let Some(l) = s.live.as_ref() else {
        return crate::live::heading(s, k);
    };
    if !l.split.is_visible(window_width) {
        return crate::live::heading(s, k);
    }
    let Some(secondary) = l.split.visible_secondary().cloned() else {
        return crate::live::heading(s, k);
    };
    let primary_active = l.split.active == ActivePane::Primary;
    let dim_inactive = l.app.preferences.dim_inactive_split;

    let primary_slot = row()
        .min_w(0.0)
        .gap(6.0)
        .px(6.0)
        .py(2.0)
        .radius(6.0)
        .fill(if primary_active {
            k.c.layer_01
        } else {
            rune::Color::TRANSPARENT
        })
        .center_y()
        .opacity(if primary_active || !dim_inactive {
            1.0
        } else {
            0.58
        })
        .on_press(|s: &mut Workspace| {
            if live(s).split.active != ActivePane::Primary {
                focus_pane(s, ActivePane::Primary);
            }
        })
        .child(crate::live::heading(s, k));

    if l.split.orientation == SplitOrientation::Horizontal {
        return primary_slot.grow(1.0);
    }

    let left_ratio = l.split.ratio.clamp(0.25, 0.75);
    let (sec_heading, can_swap) = secondary_title(s, k, &secondary);
    let secondary_slot = row()
        .min_w(0.0)
        .gap(6.0)
        .px(6.0)
        .py(2.0)
        .radius(6.0)
        .fill(if !primary_active {
            k.c.layer_01
        } else {
            rune::Color::TRANSPARENT
        })
        .center_y()
        .opacity(if !primary_active || !dim_inactive {
            1.0
        } else {
            0.58
        })
        .on_press(|s: &mut Workspace| {
            if live(s).split.active != ActivePane::Secondary {
                focus_pane(s, ActivePane::Secondary);
            }
        })
        .child(sec_heading)
        .child(rune::el().grow(1.0))
        .child(pane_actions(s, k, can_swap));

    let exact_left = cx
        .layout("split-left-pane")
        .zip(cx.layout("split-toolbar-heading"))
        .map(|(pane, bar)| (pane[0] + pane[2] - bar[0]).max(120.0));

    let left = match exact_left {
        Some(w) => primary_slot.w(w).pr(12.0),
        None => primary_slot.grow(left_ratio).pr(12.0),
    };
    let right = secondary_slot.grow(1.0).pl(12.0);

    row()
        .key("split-toolbar-heading")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .child(left)
        .child(rune::el().w(1.0).h(26.0).fill(pane_border).a11y_hidden())
        .child(right)
}

pub fn composer_target_bar(s: &Workspace, k: &Kit) -> Option<El> {
    let l = s.live.as_ref()?;
    if l.panels.screen != crate::panels::Screen::Conversation
        || !l.shows_split(l.window_width.get())
    {
        return None;
    }
    let Some(SecondaryPane::Session(sec)) = l.split.visible_secondary().cloned() else {
        return None;
    };
    let prim = l.app.selected;
    if prim == Some(sec)
        || prim.is_some_and(|i| i >= l.app.sessions.len())
        || sec >= l.app.sessions.len()
    {
        return None;
    }
    let active = l.split.active;
    let primary_title =
        ui::tabs::title_line(prim.map_or_else(|| s.title(), |i| l.app.sessions[i].display_title()));
    let same_title = primary_title == ui::tabs::title_line(l.app.sessions[sec].display_title());
    let target = |key: String,
                  aria_prefix: &'static str,
                  index: Option<usize>,
                  selected: bool,
                  on_click: Box<dyn Fn(&mut Workspace)>| {
        let session = index.map(|i| &l.app.sessions[i]);
        let title = session.map_or(primary_title, |session| {
            ui::tabs::title_line(session.display_title())
        });
        let position = match (l.split.orientation, index == prim) {
            (SplitOrientation::Vertical, true) => "Left",
            (SplitOrientation::Vertical, false) => "Right",
            (SplitOrientation::Horizontal, true) => "Top",
            (SplitOrientation::Horizontal, false) => "Bottom",
        };
        let label = if same_title && (index == prim || index == Some(sec)) {
            format!("{position} · {title}")
        } else {
            title.to_owned()
        };
        let location = session.map_or_else(
            || s.title().to_owned(),
            |session| crate::checkouts::session_context(l, session),
        );
        let working = session.map_or_else(
            || {
                l.app
                    .selected_feed_session()
                    .is_some_and(|o| o.working(&l.app))
            },
            |session| session.working(),
        );
        ui::inline_choice(&label, selected, k.ty.small, k)
            .gap(6.0)
            .min_w(0.0)
            .max_w(200.0)
            .shrink()
            .children(working.then(|| ui::busy_icon(&ui::CLOCK, 11.0, k)))
            .key(key)
            .label(format!("{aria_prefix}: {label}"))
            .description(&location)
            .help(session.map_or_else(
                || location.clone(),
                |session| format!("{label}\n{location} · {}", session.scope.provider.name()),
            ))
            .on_press(move |s: &mut Workspace| on_click(s))
    };

    let mut track = ui::segmented_track()
        .min_w(0.0)
        .shrink()
        .label("Send target")
        .child(target(
            "split-target-primary".into(),
            "Send to primary pane",
            prim,
            active == ActivePane::Primary,
            Box::new(|s| focus_pane(s, ActivePane::Primary)),
        ))
        .child(target(
            "split-target-secondary".into(),
            "Send to secondary pane",
            Some(sec),
            active == ActivePane::Secondary,
            Box::new(|s| focus_pane(s, ActivePane::Secondary)),
        ));

    // Keep the two send targets readable. One extra session can fit inline;
    // a larger deck shares the same keyboard switcher as crowded thread tabs.
    let mut others = l.split.offscreen(l.window_width.get());
    let first = others.next();
    let inline = match (first, others.next()) {
        (Some((_, SecondaryPane::Session(idx))), None) => Some(*idx),
        _ => None,
    };
    if let Some(idx) = inline {
        track = track
            .child(
                rune::el()
                    .w(1.0)
                    .h(14.0)
                    .fill(k.c.border_base)
                    .a11y_hidden(),
            )
            .child(target(
                format!("split-target-offscreen-{idx}"),
                "Rotate off-screen pane into view",
                Some(idx),
                false,
                Box::new(move |s| bring_to_view(s, idx)),
            ));
    }

    // Leave room for both session titles before showing shortcut hints.
    let width = rune::memo::window_layout("split-composer-target")
        .map_or(l.window_width.get(), |rect| rect[2]);
    let hint = match (l.split.orientation, first.is_some() && width >= 600.) {
        (SplitOrientation::Vertical, true) => "⌥⌘←/→ · ⌥⌘[/] rotate",
        (SplitOrientation::Vertical, false) => "⌥⌘← / ⌥⌘→",
        (SplitOrientation::Horizontal, true) => "⌥⌘↑/↓ · ⌥⌘[/] rotate",
        (SplitOrientation::Horizontal, false) => "⌥⌘↑ / ⌥⌘↓",
    };

    Some(
        row()
            .key("split-composer-target")
            .w_full()
            .center_y()
            .gap(8.0)
            .pb(2.0)
            .child(track)
            .children((first.is_some() && inline.is_none()).then(|| switcher(s, k)))
            .child(rune::el().grow(1.0))
            .children((width >= 500.).then(|| {
                text(ui::shortcut(hint))
                    .font(k.ty.small)
                    .color(k.c.text_muted)
            })),
    )
}

fn switcher(s: &Workspace, k: &Kit) -> El {
    crate::context::tab_switcher(
        s,
        k,
        "split-switcher",
        "Split panes",
        split_tabs,
        select_split_tab,
    )
}

fn split_tabs(l: &crate::live::Live) -> Vec<crate::context::Tab> {
    let primary = if l.panels.screen == crate::panels::Screen::Overview {
        Some(SecondaryPane::Overview)
    } else {
        l.app.selected.map(SecondaryPane::Session)
    };
    let current = match l.split.active {
        ActivePane::Primary => primary.clone(),
        ActivePane::Secondary => l.split.visible_secondary().cloned(),
    };
    primary
        .into_iter()
        .chain(
            l.split
                .deck
                .iter()
                .filter(|pane| pane.fits(l.window_width.get()))
                .cloned(),
        )
        .filter_map(|pane| {
            let selected = current.as_ref() == Some(&pane);
            let (id, title, detail) = match pane {
                SecondaryPane::Session(i) => {
                    let session = l.app.sessions.get(i)?;
                    (
                        format!("session-{i}"),
                        ui::tabs::title_line(session.display_title()).to_owned(),
                        Some(format!(
                            "{} · {}",
                            crate::checkouts::session_context(l, session),
                            session.scope.provider.name()
                        )),
                    )
                }
                SecondaryPane::Overview => ("overview".into(), l.overview.title().into(), None),
                SecondaryPane::Review(project, url) => (
                    url.clone(),
                    format!("Pull request #{}", url.rsplit('/').next()?),
                    Some(crate::checkouts::project_name(&l.app, &project).into()),
                ),
            };
            Some(crate::context::Tab {
                id,
                title,
                detail,
                selected,
            })
        })
        .collect()
}

fn select_split_tab(s: &mut Workspace, id: &str, tx: &mut Tx) {
    let l = live_mut(s);
    let overview = l.panels.screen == crate::panels::Screen::Overview;
    if overview && id == "overview" {
        focus_pane(s, ActivePane::Primary);
        return;
    }
    if let Some(index) = id.strip_prefix("session-").and_then(|i| i.parse().ok()) {
        let in_deck = l.split.deck.contains(&SecondaryPane::Session(index));
        if overview && in_deck {
            l.split
                .push_pane(SecondaryPane::Session(index), l.split.orientation);
            focus_pane(s, ActivePane::Secondary);
        } else if !overview && (l.app.selected == Some(index) || in_deck) {
            bring_to_view(s, index);
        }
    } else if let Some(pane) = l
        .split
        .deck
        .iter()
        .find(|pane| match pane {
            SecondaryPane::Overview => id == "overview",
            SecondaryPane::Review(_, url) => url == id,
            _ => false,
        })
        .cloned()
    {
        if !pane.fits(l.window_width.get()) {
            return;
        }
        let review = matches!(pane, SecondaryPane::Review(..));
        l.split.push_pane(pane, l.split.orientation);
        focus_pane(s, ActivePane::Secondary);
        if review {
            crate::panels::restore_review(s, tx);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn wrap_main(
    s: &Workspace,
    k: &Kit,
    primary: El,
    reduced: bool,
    window_width: f32,
    main_size: (f32, f32),
    padding: f32,
    pane_border: rune::Color,
    layers: &mut Vec<El>,
) -> El {
    let Some(l) = s.live.as_ref() else {
        return primary;
    };
    if !l.split.is_visible(window_width) {
        return primary;
    }
    let Some(secondary) = l.split.visible_secondary().cloned() else {
        return primary;
    };
    let column = super::composer_column(l);
    let minimum = if column.is_some() || l.panels.screen == crate::panels::Screen::Overview {
        (super::MIN_COLUMNS * 0.5 / (main_size.0 - 5.).max(1.)).clamp(0.25, 0.5)
    } else {
        0.25
    };
    let ratio = l.split.ratio.clamp(minimum, 1. - minimum);
    let orientation = l.split.orientation;
    let dim_inactive = l.app.preferences.dim_inactive_split;

    let editor = |layers: &mut Vec<El>| {
        crate::composer::overlay(crate::live::composer(s, k, padding, false, layers))
    };
    let primary_el = col()
        .key("split-primary-pane")
        .w_full()
        .h_full()
        .min_h(0.0)
        .opacity(if l.split.active == ActivePane::Primary || !dim_inactive {
            1.0
        } else {
            0.72
        })
        .on_press(|s: &mut Workspace| {
            if live(s).split.active != ActivePane::Primary {
                focus_pane(s, ActivePane::Primary);
            }
        })
        .child(primary.grow(1.0).min_h(0.0))
        .children((column == Some(ActivePane::Primary)).then(|| editor(layers)));

    let secondary_el = secondary_pane(
        s,
        k,
        secondary,
        orientation,
        reduced,
        padding,
        pane_border,
        layers,
    )
    .children((column == Some(ActivePane::Secondary)).then(|| editor(layers)));

    match orientation {
        SplitOrientation::Vertical => {
            let main_width = main_size.0;
            let left = col()
                .key("split-left-pane")
                .grow(ratio)
                .min_w(0.0)
                .h_full()
                .min_h(0.0)
                .clip_rounded(0.0)
                .child(primary_el);
            let right = col()
                .key("split-right-pane")
                .grow(1.0 - ratio)
                .min_w(0.0)
                .h_full()
                .min_h(0.0)
                .clip_rounded(0.0)
                .child(secondary_el);
            let divider = row()
                .key("split-divider")
                .w(5.0)
                .h_full()
                .justify_center()
                .cursor(Cursor::ResizeColumn)
                .role("separator")
                .label("Resize split panes")
                .help("Drag to resize · Double-click to reset")
                .child(rune::el().w(1.0).h_full().fill(pane_border).a11y_hidden())
                .on_drag(move |s: &mut Workspace, d: &mut Drag, tx: &mut Tx| {
                    let l = live_mut(s);
                    match d.phase {
                        Phase::Down => d.data = ratio,
                        Phase::Move => {
                            tx.instant();
                            let total = main_width.max(400.0);
                            l.split.ratio = (d.data + d.dx / total).clamp(minimum, 1. - minimum);
                        }
                        Phase::Up => {
                            if d.cancelled() {
                                l.split.ratio = d.data;
                            }
                        }
                    }
                })
                .on_double_press(|s: &mut Workspace| {
                    live_mut(s).split.ratio = 0.5;
                });
            row()
                .key("split-workspace")
                .w_full()
                .h_full()
                .min_h(0.0)
                .child(left)
                .child(divider)
                .child(right)
        }
        SplitOrientation::Horizontal => {
            let main_height =
                rune::memo::window_layout("split-workspace").map_or(main_size.1, |r| r[3]);
            // A stacked Overview needs space for its filters and at least
            // one result. The lower pane has its own 35pt titlebar.
            let available = (main_height - 5.).max(1.);
            let (min, max) = match super::stacked_overview(l) {
                Some(ActivePane::Primary) => ((240. / available).clamp(0.25, 0.75), 0.75),
                Some(ActivePane::Secondary) => (0.25, (1. - 275. / available).clamp(0.25, 0.75)),
                None => (0.25, 0.75),
            };
            let ratio = ratio.clamp(min, max);
            let top = col()
                .key("split-top-pane")
                .grow(ratio)
                .w_full()
                .min_h(0.0)
                .clip_rounded(0.0)
                .child(primary_el);
            let bottom = col()
                .key("split-bottom-pane")
                .grow(1.0 - ratio)
                .w_full()
                .min_h(0.0)
                .clip_rounded(0.0)
                .child(secondary_el);
            let divider = col()
                .key("split-divider")
                .w_full()
                .h(5.0)
                .justify_center()
                .cursor(Cursor::ResizeRow)
                .role("separator")
                .label("Resize split panes")
                .help("Drag to resize · Double-click to reset")
                .child(rune::el().w_full().h(1.0).fill(pane_border).a11y_hidden())
                .on_drag(move |s: &mut Workspace, d: &mut Drag, tx: &mut Tx| {
                    let l = live_mut(s);
                    match d.phase {
                        Phase::Down => d.data = ratio,
                        Phase::Move => {
                            tx.instant();
                            l.split.ratio = (d.data + d.dy / available).clamp(min, max);
                        }
                        Phase::Up => {
                            if d.cancelled() {
                                l.split.ratio = d.data;
                            }
                        }
                    }
                })
                .on_double_press(|s: &mut Workspace| {
                    live_mut(s).split.ratio = 0.5;
                });
            col()
                .key("split-workspace")
                .w_full()
                .h_full()
                .min_h(0.0)
                .child(top)
                .child(divider)
                .child(bottom)
        }
    }
}

pub(crate) fn dock_composer(l: &crate::live::Live, panes: El, composer: El) -> El {
    let body = col().w_full().h_full().min_h(0.);
    if super::stacked_composer(l) {
        body.child(col().w_full().h(0.).grow(1.).min_h(0.).child(panes))
            .child(
                col()
                    .key("split-composer-dock")
                    .w_full()
                    .items_center()
                    .child(composer),
            )
    } else {
        body.child(panes.grow(1.).min_h(0.))
            .child(crate::composer::overlay(composer))
    }
}

#[allow(clippy::too_many_arguments)]
fn secondary_pane(
    s: &Workspace,
    k: &Kit,
    secondary: SecondaryPane,
    orientation: SplitOrientation,
    reduced: bool,
    padding: f32,
    pane_border: rune::Color,
    layers: &mut Vec<El>,
) -> El {
    let (sec_heading, can_swap) = secondary_title(s, k, &secondary);
    let content = match secondary {
        SecondaryPane::Session(index) => {
            crate::live::transcript_for(s, k, index, reduced, padding, true)
        }
        SecondaryPane::Review(_, _) => crate::panels::view(s, k, layers),
        SecondaryPane::Overview => crate::overview::view(s, k, layers),
    };
    let secondary_active = live(s).split.active == ActivePane::Secondary;
    let dim_inactive = live(s).app.preferences.dim_inactive_split;

    let mut pane = col()
        .key("split-secondary-pane")
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_press(|s: &mut Workspace| {
            if live(s).split.active != ActivePane::Secondary {
                focus_pane(s, ActivePane::Secondary);
            }
        });
    let content_opacity = if secondary_active || !dim_inactive {
        1.0
    } else {
        0.72
    };
    if orientation == SplitOrientation::Horizontal {
        pane = pane
            .child(
                row()
                    .key("split-bottom-header")
                    .w_full()
                    .h(34.0)
                    .px(16.0)
                    .gap(6.0)
                    .center_y()
                    .opacity(if secondary_active || !dim_inactive {
                        1.0
                    } else {
                        0.65
                    })
                    .child(sec_heading)
                    .child(rune::el().grow(1.0))
                    .child(pane_actions(s, k, can_swap)),
            )
            .child(rune::el().w_full().h(1.0).fill(pane_border).a11y_hidden());
    }
    pane.child(content.grow(1.0).min_h(0.0).opacity(content_opacity))
}
