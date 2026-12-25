//! A route borrows the main pane or inspector. Neither the base screen nor the
//! persistent inspector is changed, including when a resize changes placement.
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    split::{ActivePane, SecondaryPane},
    ui,
};
use rune::{El, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit};

use super::{Overlay, Panels, Screen, Target};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placement {
    Detail,
    Page,
}

pub(super) struct Origin {
    screen: Screen,
    project: Option<String>,
    selected: Option<usize>,
    pane: ActivePane,
    secondary: Option<SecondaryPane>,
    remote: Option<(String, String)>,
    review: Option<Target>,
    home: Option<u64>,
    focus: Option<String>,
    trigger: Option<String>,
}

fn remote(l: &Live) -> Option<(&str, &str)> {
    let id = l.app.remote.saved.selected.as_deref()?;
    let thread = &l.app.remote.saved.checkouts.get(id)?.thread;
    Some((id, thread.editor_key(id)))
}

impl Origin {
    pub(super) fn new(l: &Live, focus: Option<String>) -> Self {
        Self {
            screen: l.panels.screen,
            project: l.app.active_project.clone(),
            selected: l.app.selected,
            pane: l.split.active,
            secondary: l.split.visible_secondary().cloned(),
            remote: remote(l).map(|(id, thread)| (id.into(), thread.into())),
            review: l.panels.review.clone(),
            home: (l.panels.screen == Screen::Home).then(|| l.app.home.generation()),
            focus,
            trigger: None,
        }
    }

    fn matches(&self, l: &Live) -> bool {
        self.screen == l.panels.screen
            && self.project == l.app.active_project
            && self.selected == l.app.selected
            && self.pane == l.split.active
            && self.secondary.as_ref() == l.split.visible_secondary()
            && self.review == l.panels.review
            && self.remote.as_ref().map(|(a, b)| (a.as_str(), b.as_str())) == remote(l)
            && self.home.is_none_or(|g| g == l.app.home.generation())
    }

    pub(super) fn into_focus(self, l: &Live) -> Option<String> {
        self.matches(l).then_some(self.focus).flatten()
    }
}

pub(super) struct Route {
    pub(super) content: Overlay,
    placement: Placement,
    origin: Origin,
    return_modal: Option<Overlay>,
    id: u64,
}

#[derive(Default)]
pub(super) struct Navigation {
    pub(super) stack: Vec<Route>,
    generation: u64,
    returning: Option<Origin>,
    focus: Option<(String, bool)>,
    was_page: bool,
}

impl Panels {
    pub(super) fn route(&self) -> Option<&Route> {
        self.navigation.stack.last()
    }

    pub(crate) fn route_screen(&self) -> Option<Screen> {
        self.route().map(|r| r.content.screen())
    }

    fn stale_page(&self, l: &Live) -> bool {
        self.navigation.stack.iter().any(|r| {
            (r.placement == Placement::Page || r.content.screen() == Screen::Recorded)
                && !r.origin.matches(l)
        })
    }

    /// Capture when building a deferred action. Replacement (even the same
    /// screen with a different payload) invalidates callbacks from the old UI.
    pub(crate) fn route_id(&self) -> Option<u64> {
        self.route().map(|r| r.id)
    }

    pub(crate) fn clear_routes(&mut self) {
        self.navigation.stack.clear();
        self.navigation.returning = None;
        self.navigation.focus = None;
        self.navigation.was_page = false;
    }

    pub(super) fn pop_route(&mut self) -> Option<Overlay> {
        let route = self.navigation.stack.pop()?;
        self.overlay = route.return_modal;
        self.navigation.returning = Some(route.origin);
        self.navigation.focus = None;
        Some(route.content)
    }

    pub(crate) fn placement(&self, width: f32) -> Option<Placement> {
        let route = self.route()?;
        Some(
            if width < crate::split::COMPACT_WIDTH || self.navigation.stack.len() > 1 {
                Placement::Page
            } else {
                route.placement
            },
        )
    }

    pub(crate) fn focus_route(&mut self, key: impl Into<String>) {
        self.navigation.focus = Some((key.into(), false));
    }

    pub(crate) fn focus_route_close(&mut self) {
        self.focus_route(if self.route_screen() == Some(Screen::Stats) {
            "stats-close"
        } else {
            "workspace-back"
        });
    }

    /// Search can land on a control far below the initial route viewport.
    pub(crate) fn reveal_route(&mut self, key: impl Into<String>) {
        self.navigation.focus = Some((key.into(), true));
    }

    pub(crate) fn return_focus_to(&mut self, key: String) {
        if let Some(route) = self.navigation.stack.last_mut() {
            route.origin.trigger = Some(key);
        }
    }
}

pub(crate) fn open_detail(l: &mut Live, screen: Screen) {
    open(l, screen, Placement::Detail);
}

pub(crate) fn open_page(l: &mut Live, screen: Screen) {
    open(l, screen, Placement::Page);
}

fn open(l: &mut Live, screen: Screen, placement: Placement) {
    if l.panels.modal() != Some(screen) {
        visit(l, placement, |p| p.set_overlay(Some(screen)));
    } else {
        super::route_current(l, placement);
    }
}

pub(crate) fn visit(l: &mut Live, placement: Placement, prepare: impl FnOnce(&mut Panels)) {
    let return_modal = l.panels.overlay.take();
    prepare(&mut l.panels);
    route_current(l, placement);
    if let Some(route) = l.panels.navigation.stack.last_mut()
        && return_modal.is_some()
    {
        route.return_modal = return_modal;
    }
}

pub(crate) fn route_current(l: &mut Live, placement: Placement) {
    let Some(content) = l.panels.overlay.take() else {
        return;
    };
    if l.panels.stale_page(l) {
        l.panels.clear_routes();
    }
    let mut origin = Origin::new(l, l.focus_key.clone());
    // Replace a temporary inspector in place; reopening a page preserves its
    // original return destination instead of pushing another copy.
    let replaced = l.panels.route().is_some_and(|r| {
        (r.placement == placement
            && (placement == Placement::Detail || r.content.screen() == content.screen()))
            || (content.screen() == Screen::Recorded && r.content.screen() == Screen::Recorded)
    });
    let mut return_modal = None;
    if replaced
        && let Some(previous) = l.panels.navigation.stack.pop()
        && previous.origin.matches(l)
    {
        origin = previous.origin;
        return_modal = previous.return_modal;
    }
    let nav = &mut l.panels.navigation;
    nav.generation += 1;
    nav.stack.push(Route {
        content,
        origin,
        placement,
        return_modal,
        id: nav.generation,
    });
    nav.returning = None;
    l.panels.focus_route_close();
    l.schedule();
}

pub(crate) fn back(s: &mut Workspace, _: &mut Tx) {
    let l = live_mut(s);
    if l.panels.modal().is_some() || l.panels.route_id().is_none() {
        return;
    }
    let screen = l.panels.overlay();
    if l.panels.route().is_some_and(|r| !r.origin.matches(l)) {
        l.panels.navigation.stack.last_mut().unwrap().return_modal = None;
    }
    l.panels.set_overlay(None);
    super::overlays::dismiss(l, screen);
}

impl Live {
    pub(crate) fn base_obscured(&self) -> bool {
        self.panels.modal().is_some()
            || self.panels.placement(self.window_width.get()) == Some(Placement::Page)
    }
}

pub(crate) fn sync_routes(l: &mut Live, tx: &mut Tx) -> bool {
    let mut changed = false;
    if l.panels.stale_page(l) {
        l.panels.clear_routes();
        changed = true;
    }
    let page = l.panels.placement(l.window_width.get()) == Some(Placement::Page);
    if page && !l.panels.navigation.was_page && l.panels.route_screen() == Some(Screen::Recorded) {
        l.park_visible_reading();
    }
    if std::mem::replace(&mut l.panels.navigation.was_page, page) && !page {
        if l.panels.screen == Screen::Conversation
            && let Some(i) = l.app.selected
            && i < l.drafts.len()
        {
            l.enter_transcript("live", i, tx);
        }
        if let Some(i) = l.secondary_session()
            && i < l.drafts.len()
        {
            l.enter_transcript("split", i, tx);
        }
        if l.panels.active_review.is_some()
            && let Some(pos) = l.panels.review_view.position.get()
        {
            tx.scroll_to_instant("diff/scroll", pos[0], pos[1]);
        }
    }
    if let Some((key, reveal)) = l.panels.navigation.focus.take() {
        if reveal {
            tx.scroll_into_view(&key);
        }
        tx.focus_when_shown(key, reveal);
        changed = true;
    }
    if let Some(origin) = l
        .panels
        .navigation
        .returning
        .take()
        .filter(|o| o.matches(l))
    {
        if let Some(trigger) = origin.trigger {
            // Restore a usable editor even if the opening chip was removed.
            // Give the remounted trigger focus after that editor's first commit.
            l.focus();
            l.panels.focus_route(trigger);
            tx.wake_after(std::time::Duration::ZERO);
        } else if let Some(key) = origin.focus {
            tx.focus_when_shown(key, false);
        } else {
            l.focus();
        }
        l.panels.restore_inspector_scroll();
        changed = true;
    }
    changed
}

impl Panels {
    fn restore_inspector_scroll(&mut self) {
        let (target, offset) = if self.inspector == Screen::Changes {
            let Some((key, offset)) = self
                .change_file
                .as_ref()
                .and_then(|k| Some((k.clone(), self.change_positions.get(k)?.get()?)))
            else {
                return;
            };
            (super::ScrollTarget::Change(key), offset)
        } else {
            let Some((key, doc)) = self
                .active_document
                .as_ref()
                .and_then(|key| self.documents.get(key).map(|doc| (key.clone(), doc)))
            else {
                return;
            };
            let (target, pos) = if doc.view() == crate::code_view::FileView::Rendered {
                (super::ScrollTarget::Rendered(key), &doc.rendered_position)
            } else {
                (super::ScrollTarget::Document(key), &doc.position)
            };
            let Some(offset) = pos.get() else { return };
            (target, offset)
        };
        self.pending_scroll = Some(super::ScrollRestore { target, offset });
    }
}

/// Details own their header. A page lends the same controls to the window titlebar.
pub(crate) fn route_view(
    s: &Workspace,
    k: &Kit,
    reduced: bool,
    layers: &mut Vec<El>,
) -> (El, Option<El>) {
    let l = live(s);
    let Some(route) = l.panels.route().filter(|_| !l.panels.stale_page(l)) else {
        return (col(), None);
    };
    let title = route.content.title(s);
    let super::Content {
        body,
        heading,
        media_actions,
    } = route.content.view(s, k, reduced, layers);
    let page = l.panels.placement(l.window_width.get()) == Some(Placement::Page);
    let view = col()
        .key("workspace-route")
        .role("region")
        .label(title)
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.);
    let content = |body| col().w_full().grow(1.).min_h(0.).padding(12.).child(body);
    let header = row().w_full().min_w(0.).center_y().gap(8.);
    if page && route.content.screen() == Screen::Stats {
        let controls = crate::overview::statistics::toolbar(s, k, layers);
        return (view.child(content(body)), Some(header.child(controls)));
    }
    let id = route.id;
    let close = move |s: &mut Workspace, tx: &mut Tx| {
        if live(s).panels.route_id() == Some(id) {
            back(s, tx);
        }
    };
    let button = if page {
        ui::Button::new("Back")
            .icon(&ui::BACK)
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(close)
            .build(k)
    } else {
        crate::quiet_button(k.glyph.close, "Close detail")
            .on_press(close)
            .build(k)
    }
    .key("workspace-back")
    .self_center();
    let viewer = media_actions.is_some();
    let heading = heading.unwrap_or_else(|| {
        if viewer {
            let filename = title.rsplit(['/', '\\']).next().unwrap_or(title);
            text(filename).truncate_middle().help(title)
        } else {
            text(title).truncate()
        }
        .key("workspace-route-title")
        .font(k.ty.ui_medium)
        .color(k.c.text_base)
        .min_w(0.)
        .grow(1.)
    });
    let (toolbar, docked) = if page {
        let bar = header
            .child(button)
            .child(heading)
            .children(media_actions.map(|tools| tools.mr(8.)));
        (Some(bar), None)
    } else {
        let bar = header.child(heading).children(media_actions).child(button);
        (None, Some(bar))
    };
    if viewer {
        let view = view
            .focus_ring_for("image-canvas", 1.5, -1.5, k.c.border_focus)
            .children(docked.map(|header| header.h(44.).px(14.).gap(4.)))
            .child(body.grow(1.).min_h(0.));
        return (view, toolbar);
    }
    let view = view
        .children(docked.map(|header| header.h(42.).px(10.)))
        .children((!page).then(|| ui::divider(k).key("workspace-route-rule")))
        .child(content(body));
    (view, toolbar)
}
