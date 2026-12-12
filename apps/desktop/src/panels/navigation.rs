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
    l.panels.focus_route("workspace-back");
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
        if l.split.is_visible(l.window_width.get())
            && let Some(SecondaryPane::Session(i)) = l.split.visible_secondary()
            && *i < l.drafts.len()
        {
            l.enter_transcript("split", *i, tx);
        }
        if let Some(key) = &l.panels.active_review
            && let Some(pos) = l.panels.review_positions.get(key).and_then(|p| p.get())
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

pub(crate) fn route_toolbar(s: &Workspace, k: &Kit) -> Option<El> {
    let l = s.live.as_ref()?;
    if l.panels.placement(l.window_width.get()) != Some(Placement::Page) {
        return None;
    }
    let route = l.panels.route().filter(|_| !l.panels.stale_page(l))?;
    if route.content.screen() == Screen::Settings {
        return None;
    }
    let title = route.content.title(s);
    let id = route.id;
    let close = move |s: &mut Workspace, tx: &mut Tx| {
        if live(s).panels.route_id() == Some(id) {
            back(s, tx);
        }
    };
    let button = ui::Button::new("Back")
        .icon(&ui::BACK)
        .variant(ButtonVariant::GhostMuted)
        .on_press_tx(close)
        .build(k)
        .key("workspace-back")
        .self_center();
    let heading = text(title)
        .key("workspace-route-title")
        .font(k.ty.ui_medium)
        .color(k.c.text_base)
        .truncate()
        .grow(1.0);
    Some(
        row()
            .w_full()
            .min_w(0.)
            .center_y()
            .gap(8.)
            .child(button)
            .child(heading),
    )
}

pub(crate) fn route_view(s: &Workspace, k: &Kit, layers: &mut Vec<El>, rule: rune::Color) -> El {
    let l = live(s);
    let Some(route) = l.panels.route().filter(|_| !l.panels.stale_page(l)) else {
        return col();
    };
    let title = route.content.title(s);
    let body = route.content.body(s, k, layers);
    let id = route.id;
    let close = move |s: &mut Workspace, tx: &mut Tx| {
        if live(s).panels.route_id() == Some(id) {
            back(s, tx);
        }
    };
    let page = l.panels.placement(l.window_width.get()) == Some(Placement::Page);
    // Vercel docks routes flush on the shell like Files/Changes. Caelum and the
    // other families keep the raised layer that separates a temporary reader.
    let vercel = l.app.preferences.theme_family_for(k.dark) == "vercel";
    let mut view = col()
        .key("workspace-route")
        .role("region")
        .label(title)
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .fill(if page {
            k.c.page
        } else if vercel {
            super::inspector_surface(k)
        } else {
            k.c.layer_01
        });
    if !page {
        let button = crate::quiet_button(k.glyph.close, "Close detail")
            .on_press_tx(close)
            .build(k)
            .key("workspace-back")
            .self_center();
        let heading = text(title)
            .key("workspace-route-title")
            .font(k.ty.ui_medium)
            .color(k.c.text_base)
            .truncate()
            .grow(1.0);
        view = view.child(
            row()
                .w_full()
                .h(42.)
                .center_y()
                .px(10.)
                .gap(8.)
                .child(heading)
                .child(button),
        );
    }
    view = view
        .child(ui::divider(k).key("workspace-route-rule").fill(rule))
        .child(col().w_full().grow(1.).min_h(0.).padding(12.).child(body));
    if !page && vercel {
        view = view.border(1.0, rule);
    }
    view
}
