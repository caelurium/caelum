//! Selection belongs to Rune. Keep only the originating transcript and anchor
//! while its actions are visible, never a second copy of the selected text.
use super::{Live, live, live_mut};
use crate::{Workspace, panels::Screen, split::ActivePane};
use caelum_core::application::FeedSession;
use rune::{Cx, El, Icon, Tx, icon, row};
use rune_kit::{IconButton, IconButtonVariant, Kit, glyphs};

const BUTTON: f32 = 28.;
const INSET: f32 = 3.;
const WIDTH: f32 = BUTTON * 3. + INSET * 2.;
const HEIGHT: f32 = BUTTON + INSET * 2.;
const GAP: f32 = 6.;

static QUOTE: Icon = Icon {
    name: "quote-in-prompt",
    view: 16.,
    body: r#"<path d="M2.5 2.5v11M6 4h7.5M6 8h7.5M6 12h4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub(super) struct Popover {
    owner: FeedSession,
    viewport: String,
    split: bool,
    screen: Screen,
    route: Option<u64>,
    origin: Option<[f32; 2]>,
}

impl Popover {
    fn current(&self, l: &Live) -> bool {
        let owner = if self.split {
            l.secondary_session().map(FeedSession::Local)
        } else {
            l.app.selected_feed_session()
        };
        owner.as_ref() == Some(&self.owner)
            && l.panels.screen == self.screen
            && l.panels.route_id() == self.route
            && !l.base_obscured()
            && !crate::context::is_open_in(l)
    }
}

pub(super) fn observe(el: El, key: String, owner: FeedSession, split: bool) -> El {
    el.key(&key)
        .on_selection_change(move |s: &mut Workspace, change, tx| {
            let l = live_mut(s);
            if change.dragging() || change.selection().is_none_or(|sel| sel.text().is_empty()) {
                let active = l.selection.get_mut();
                if active.as_ref().is_some_and(|p| p.viewport == key) {
                    *active = None;
                } else {
                    tx.live_only();
                }
                return;
            }
            *l.selection.get_mut() = Some(Popover {
                owner: owner.clone(),
                viewport: key.clone(),
                split,
                screen: l.panels.screen,
                route: l.panels.route_id(),
                origin: None,
            });
        })
}

pub(crate) fn dismiss(s: &mut Workspace) -> bool {
    s.live
        .as_mut()
        .is_some_and(|l| l.selection.take().is_some())
}

/// Use the union of the visible line boxes, including wrapped and reversed selections.
fn position([x, y, w, h]: [f32; 4], rects: &[[f32; 4]]) -> Option<[f32; 2]> {
    if w < WIDTH || h < HEIGHT {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom) = (x + w, y + h, x, y);
    for &[a, b, width, height] in rects {
        if a < x + w && a + width > x && b < y + h && b + height > y {
            left = left.min(a.max(x));
            top = top.min(b.max(y));
            right = right.max((a + width).min(x + w));
            bottom = bottom.max((b + height).min(y + h));
        }
    }
    if left >= right || top >= bottom {
        return None;
    }
    let above = top - GAP - HEIGHT;
    let py = if above >= y { above } else { bottom + GAP };
    Some([
        ((left + right - WIDTH) / 2.).clamp(x, x + w - WIDTH),
        py.clamp(y, y + h - HEIGHT),
    ])
}

pub(crate) fn view(s: &Workspace, cx: &Cx<Workspace>, k: &Kit) -> Option<El> {
    let l = live(s);
    let mut active = l.selection.borrow_mut();
    let popup = active.as_mut()?;
    if !popup.current(l) {
        *active = None;
        return None;
    }
    // Rune invalidates this read on scroll, including inside nested code and
    // tool viewports. Ignore subpixel settling after a row changes height, but
    // compare to the original position so small scrolls add up.
    let rects = cx.selection_rects();
    if let Some([x, y]) = popup.origin {
        if rects
            .first()
            .is_none_or(|r| (r[0] - x).abs() > 1. || (r[1] - y).abs() > 1.)
        {
            *active = None;
            return None;
        }
    } else if let Some(first) = rects.first() {
        popup.origin = Some([first[0], first[1]]);
    }
    let mut viewport = cx.window_layout(&popup.viewport)?;
    // The floating composer covers the bottom of the transcript's scroll area.
    if let Some([_, top, _, _]) = cx.window_layout("composer-overlay") {
        viewport[3] = viewport[3].min(top - viewport[1]);
    }
    let [x, y] = position(viewport, &rects)?;
    let button = |key, label: &'static str, glyph: &'static Icon, action| {
        IconButton::from_el_with(move |ink| icon(glyph, 14.).color(ink))
            .variant(IconButtonVariant::Ghost)
            .side(BUTTON)
            .label(label)
            .help(label)
            .on_press(move |s: &mut Workspace, tx: &mut Tx| apply(s, tx, action))
            .build(k)
            .key(key)
    };
    Some(
        row()
            .key("selection-popover")
            .role("toolbar")
            .label("Text selection")
            .absolute(x, y)
            .size(WIDTH, HEIGHT)
            .padding(INSET)
            .fill(k.c.layer_02)
            .border(1., k.c.border_base)
            .radius(6.)
            .shadow(2., 8., k.dark_a(0.14))
            .transition(rune::Transition::none())
            .keeps_text_selection()
            .on_any_press(|s: &mut Workspace, _, p, _| {
                if p.x < 0. || p.x > p.w || p.y < 0. || p.y > p.h {
                    dismiss(s);
                }
            })
            .child(button(
                "selection-copy",
                "Copy",
                &glyphs::COPY,
                Action::Copy,
            ))
            .child(button(
                "selection-quote",
                "Quote in prompt",
                &QUOTE,
                Action::Quote,
            ))
            .child(button(
                "selection-search",
                "Search",
                &glyphs::SEARCH,
                Action::Search,
            )),
    )
}

#[derive(Clone, Copy)]
enum Action {
    Copy,
    Quote,
    Search,
}

fn apply(s: &mut Workspace, tx: &mut Tx, action: Action) {
    let Some(popup) = live_mut(s).selection.take() else {
        return;
    };
    let Some(selection) = tx.text_selection().filter(|_| popup.current(live(s))) else {
        return;
    };
    let text = selection.text().to_owned();
    tx.clear_text_selection();
    match action {
        Action::Copy => tx.copy(text),
        Action::Quote => {
            let pane = if popup.split {
                ActivePane::Secondary
            } else {
                ActivePane::Primary
            };
            if live(s).split.active != pane {
                crate::split::focus_pane(s, pane);
            }
            super::composer::quote(s, tx, &text);
        }
        Action::Search => {
            let query = text.split_whitespace().collect::<Vec<_>>().join(" ");
            match popup.owner {
                FeedSession::Local(i) => crate::commands::search_timeline(live_mut(s), i, &query),
                FeedSession::Vm(_) => {
                    live_mut(s).panels.sessions.replace_text(query);
                    super::sidebar::open_search(s, tx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_over_visible_lines_flips_below_and_clamps_to_the_pane() {
        let viewport = [200., 60., 300., 400.];
        let lines = [[290., 180., 150., 20.], [260., 200., 70., 20.]];
        assert_eq!(position(viewport, &lines), Some([305., 140.]));
        assert_eq!(
            position(viewport, &[[195., 50., 20., 30.]]),
            Some([200., 86.])
        );
        assert_eq!(
            position(viewport, &[[470., 110., 50., 24.]]),
            Some([410., 70.])
        );
        assert_eq!(position(viewport, &[[230., 20., 160., 24.]]), None);
        assert_eq!(position(viewport, &[]), None);
    }
}
