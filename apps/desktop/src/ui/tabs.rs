//! The titlebar's open threads: browser-style tabs over an explicit working set.
//!
//! A tab is a conversation the user opened, not a row from the recency feed. Selecting a
//! session opens it, switching never reorders the set, and closing a tab removes only the
//! tab: the session, its draft and any running work stay untouched in the sidebar.

mod groups;
mod layout;
mod pins;
mod preview;
pub(crate) mod recent;
mod switching;

pub(crate) use switching::{menu_row, shortcut};

use std::{rc::Rc, time::Duration};

use crate::{
    PLUS, Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::{
    application::{FeedSession, Workspace as Application},
    remote::VmLink,
};
use rune::{El, Tx, row};
use rune_kit::{
    ControlSize, IconButton, IconButtonVariant, Kit, glyphs,
    shell::{TabDragState, TabItem, TabItemStatus, TabOrientation, TabReorder, TabStrip, TabWords},
};

#[derive(Clone)]
pub(crate) enum Open {
    Local {
        index: usize,
        remote_id: Option<String>,
    },
    Vm(VmLink),
}

impl Open {
    fn from_feed(app: &Application, feed: &FeedSession) -> Option<Self> {
        match feed {
            FeedSession::Local(index) => {
                let session = app.sessions.get(*index)?;
                session.can_open_tab().then(|| Self::Local {
                    index: *index,
                    remote_id: session.remote_id.clone(),
                })
            }
            FeedSession::Vm(link) => app.can_open_vm_thread(link).then(|| Self::Vm(link.clone())),
        }
    }

    fn feed(&self) -> FeedSession {
        match self {
            Self::Local { index, .. } => FeedSession::Local(*index),
            Self::Vm(link) => FeedSession::Vm(link.clone()),
        }
    }

    fn matches(&self, feed: &FeedSession) -> bool {
        match (self, feed) {
            (Self::Local { index, .. }, FeedSession::Local(other)) => index == other,
            (Self::Vm(link), FeedSession::Vm(other)) => link == other,
            _ => false,
        }
    }

    fn id(&self) -> String {
        match self {
            // The local slot stays the same from draft through attach and does not depend on
            // a provider conversation id that can repeat across projects or providers.
            Self::Local { index, .. } => format!("local-{index}"),
            // Length-prefix the checkout so no two VM links can share one string.
            Self::Vm(link) => format!(
                "vm-{}-{}-{}",
                link.checkout.len(),
                link.checkout,
                link.thread
            ),
        }
    }

    fn target(&self, app: &Application) -> Option<FeedSession> {
        match self {
            Self::Local {
                index, remote_id, ..
            } => {
                let session = app.sessions.get(*index).filter(|s| s.can_open_tab())?;
                if remote_id
                    .as_ref()
                    .zip(session.remote_id.as_ref())
                    .is_some_and(|(want, now)| want != now)
                {
                    return None;
                }
                Some(FeedSession::Local(*index))
            }
            Self::Vm(link) => app
                .can_open_vm_thread(link)
                .then(|| FeedSession::Vm(link.clone())),
        }
    }
}

#[derive(Default, PartialEq)]
enum Preview {
    #[default]
    Hidden,
    Open,
    Dismissing,
}

#[derive(Default)]
pub struct State {
    open: Vec<Open>,
    // Both `visible` and `selected` index `open`. A project's tabs remain
    // accessible through the switcher and shortcuts while behind a rail button.
    visible: Vec<usize>,
    selected: Option<usize>,
    chats: bool,
    recent: Vec<FeedSession>,
    pub(crate) cycling: recent::State,
    groups: groups::Groups,
    drag: TabDragState,
    drop_slot: Option<usize>,
    held: Option<layout::PointerLayout>,
    locked_widths: Vec<f32>,
    preview: Preview,
    revealed: Option<(usize, usize, u32)>,
}

impl State {
    pub(crate) fn restore(&mut self, app: &Application) {
        *self = Self::default();
        self.open = app
            .open_tabs
            .iter()
            .filter_map(|id| Open::from_feed(app, id))
            .collect();
        // Seed each pin with the remembered checkout after restart. Sync drops
        // closed conversations before keyboard navigation sees this history.
        self.recent = app
            .preferences
            .pinned_projects
            .iter()
            .filter_map(|path| app.best_project_session(path).map(FeedSession::Local))
            .collect();
    }

    fn regroup(&mut self, app: &mut Application, active: Option<&FeedSession>) {
        self.groups.sync(app, &mut self.open, active);
        // Re-evaluate membership even when the ids haven't changed: attaching
        // or relocating a chat changes its destination in the same local slot.
        self.visible.clear();
        for (index, tab) in self.open.iter().enumerate() {
            let chat = matches!(tab, Open::Local { index, .. } if app.sessions[*index].unbound);
            if chat == self.chats {
                self.visible.push(index);
            }
        }
        self.selected = active.and_then(|id| self.visible_index(id));
        if self.open.len() != app.open_tabs.len()
            || self
                .open
                .iter()
                .zip(&app.open_tabs)
                .any(|(tab, id)| !tab.matches(id))
        {
            self.held = None;
            app.open_tabs.clear();
            app.open_tabs.extend(self.open.iter().map(Open::feed));
        }
        self.recent.retain(|id| app.open_tabs.contains(id));
    }

    fn visible(&self) -> impl DoubleEndedIterator<Item = &Open> + ExactSizeIterator {
        self.visible.iter().map(|&i| &self.open[i])
    }

    fn active(&self) -> Option<&Open> {
        self.selected.map(|i| &self.open[i])
    }

    pub(super) fn action_width(&self) -> Option<f32> {
        (!self.visible.is_empty()).then_some(if self.chats { 108. } else { 84. })
    }

    /// Drop tabs whose conversations vanished or were archived, then open the active
    /// conversation if the titlebar is showing it. Recency never enters here: order is the
    /// order the user opened (or dragged) the tabs in.
    pub(crate) fn sync(
        &mut self,
        app: &mut Application,
        active: Option<&FeedSession>,
        chats: bool,
    ) {
        if self.chats != chats {
            self.chats = chats;
            self.drag = TabDragState::default();
            self.drop_slot = None;
            self.held = None;
            self.preview = Preview::Hidden;
            self.revealed = None;
        }
        let mut open: Vec<Open> = Vec::with_capacity(self.open.len() + 1);
        let linked: Vec<VmLink> = if self.open.iter().any(|tab| matches!(tab, Open::Vm(_))) {
            (0..app.sessions.len())
                .filter(|&index| app.sessions[index].can_open_tab())
                .filter_map(|index| app.linked_vm(index).cloned())
                .collect()
        } else {
            Vec::new()
        };
        for mut tab in self.open.drain(..) {
            match &mut tab {
                Open::Local { index, remote_id } => {
                    let Some(session) = app.sessions.get(*index).filter(|s| s.can_open_tab())
                    else {
                        continue;
                    };
                    // Only retire an untouched draft when moving to a sibling
                    // in its own strip. Changing sections parks the whole strip.
                    if session.unbound == chats
                        && active.is_some_and(|id| *id != FeedSession::Local(*index))
                        && session.disposable_draft()
                    {
                        continue;
                    }
                    // Draft transitions keep the slot. Two different provider IDs
                    // mean the slot now belongs to a different conversation.
                    if remote_id
                        .as_ref()
                        .zip(session.remote_id.as_ref())
                        .is_some_and(|(want, now)| want != now)
                    {
                        continue;
                    }
                    *remote_id = session.remote_id.clone();
                    if !open.iter().any(|existing| existing.matches(&tab.feed())) {
                        open.push(tab);
                    }
                }
                Open::Vm(link) => {
                    if app.can_open_vm_thread(link)
                        && link.resolve(&app.remote.saved).is_some()
                        && !linked.iter().any(|local| local == link)
                        && !open.iter().any(|existing| existing.matches(&tab.feed()))
                    {
                        open.push(tab);
                    }
                }
            }
        }
        self.open = open;
        if let Some(active) = active
            && !self.open.iter().any(|tab| tab.matches(active))
            && let Some(tab) = Open::from_feed(app, active)
        {
            self.open.push(tab);
        }
        self.regroup(app, active);
        if active.is_none() || self.recent.last() != active {
            self.held = None;
        }
        if let Some(active) = active.filter(|_| self.selected.is_some())
            && self.recent.last() != Some(active)
        {
            self.recent.retain(|id| id != active);
            self.recent.push(active.clone());
        }
    }

    fn visible_index(&self, feed: &FeedSession) -> Option<usize> {
        self.visible
            .iter()
            .copied()
            .find(|&i| self.open[i].matches(feed))
    }

    fn key(&self, index: usize) -> String {
        format!("t-{}", self.open[index].id())
    }

    pub(crate) fn poll_preview(&mut self) -> bool {
        if self.preview != Preview::Dismissing {
            return false;
        }
        self.preview = Preview::Hidden;
        true
    }

    // Reveal on selection or resize, but let the user scroll away to browse other tabs.
    pub(crate) fn reveal(&mut self, width: f32, tx: &mut Tx) {
        if self.held.is_some() {
            return;
        }
        let target = self
            .selected
            .map(|index| (index, self.visible.len(), width as u32));
        if self.revealed != target {
            self.revealed = target;
            if let Some((index, ..)) = target {
                tx.scroll_into_view(self.key(index));
            }
        }
    }

    fn get(&self, id: &str) -> Option<Open> {
        self.visible().find(|tab| tab.id() == id).cloned()
    }
}

fn activate(s: &mut Workspace, tab: &Open) {
    if let Some(target) = tab.target(&live(s).app) {
        crate::live::select_feed(s, &target);
    }
}

pub(crate) fn select(s: &mut Workspace, id: &str) {
    live_mut(s).tabs.held = None;
    let tab = if let Some(path) = id.strip_prefix("project-") {
        let tabs = &mut live_mut(s).tabs;
        if tabs.chats {
            return;
        }
        tabs.revealed = None;
        tabs.groups.select(path, &tabs.open, &tabs.recent)
    } else {
        live(s).tabs.get(id)
    };
    if let Some(tab) = tab {
        // The switcher can reselect the active tab after the user scrolled it away.
        live_mut(s).tabs.revealed = None;
        activate(s, &tab);
    }
}

pub(crate) fn close(s: &mut Workspace, id: &str) {
    let next = {
        let l = live_mut(s);
        let tabs = &mut l.tabs;
        let Some(slot) = tabs.visible().position(|tab| tab.id() == id) else {
            return;
        };
        let index = tabs.visible[slot];
        let was_active = tabs.selected == Some(index);
        let active = tabs.active().map(Open::feed);
        tabs.open.remove(index);
        tabs.regroup(&mut l.app, active.as_ref());
        l.schedule();
        if !was_active {
            return;
        }
        l.tabs
            .visible
            .get(slot)
            .or_else(|| l.tabs.visible.last())
            .map(|&i| l.tabs.open[i].clone())
    };
    match next {
        Some(tab) => activate(s, &tab),
        // Closing the last tab leaves the conversation in the sidebar and its draft intact;
        // it does not archive the session or stop its work.
        None => crate::home::open(s),
    }
}

pub(crate) fn new_thread(s: &mut Workspace) {
    s.new_session();
    if let Some(l) = &mut s.live {
        l.sync_tabs();
    }
}

pub(crate) fn dismiss_preview(s: &mut Workspace, tx: &mut Tx) -> bool {
    let Some(l) = &mut s.live else { return false };
    if l.tabs.preview != Preview::Open {
        return false;
    }
    // An unhandled key does not commit a view. Let it reach the editor and
    // request the dismissal in this frame even if nobody takes the key.
    l.tabs.preview = Preview::Dismissing;
    tx.request_poll();
    true
}

/// A first prompt can span several paragraphs. Keep navigation rows one line.
pub(crate) fn title_line(value: &str) -> &str {
    value
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
}

fn status(
    l: &caelum_core::application::Workspace,
    tab: &Open,
    active: bool,
) -> Option<TabItemStatus> {
    let status = match tab {
        Open::Local { index, .. } => {
            let session = l.sessions.get(*index)?;
            if l.needs_input(session) {
                Some(TabItemStatus::Attention)
            } else if session.working() {
                Some(TabItemStatus::Busy)
            } else if session.error.is_some() || session.conversation.failure.notice().is_some() {
                Some(TabItemStatus::Failed)
            } else if session.unread {
                Some(TabItemStatus::Unread)
            } else {
                None
            }
        }
        Open::Vm(link) => {
            let feed = FeedSession::Vm(link.clone());
            matches!(
                l.session_bucket(&feed),
                caelum_core::application::SessionBucket::Running
            )
            .then_some(TabItemStatus::Busy)
        }
    };
    // The dots stay off the active tab; the working indicator stays on.
    status.filter(|status| !active || *status == TabItemStatus::Busy)
}

fn identity<'a>(app: &'a Application, tab: &Open) -> (&'a str, &'static str) {
    match tab {
        Open::Local { index, .. } => {
            let session = &app.sessions[*index];
            (
                title_line(session.display_title()),
                ui::provider_name(session.scope.provider),
            )
        }
        Open::Vm(link) => link
            .resolve(&app.remote.saved)
            .map_or(("Untitled session", "VM"), |(_, thread)| {
                (title_line(thread.title()), thread.provider.name())
            }),
    }
}

fn context(l: &crate::live::Live, tab: &Open) -> String {
    match tab {
        Open::Local { index, .. } => {
            let session = &l.app.sessions[*index];
            let location = crate::checkouts::session_context(l, session);
            let path = &session.scope.project;
            if session.unbound {
                location
            } else if let Some(source) = l.app.ssh_source(path) {
                let project = crate::checkouts::project_name(&l.app, l.app.group_path(source));
                format!("{project} · SSH {location}")
            } else if l
                .app
                .native_checkout(path)
                .is_some_and(|c| c.ssh_machine_id().is_some())
            {
                format!("SSH {location}")
            } else {
                location
            }
        }
        Open::Vm(link) => link.resolve(&l.app.remote.saved).map_or_else(
            || "VM".into(),
            |(c, _)| crate::checkouts::vm_context(&l.app, c),
        ),
    }
}

struct Label<'a> {
    slot: groups::Slot,
    tab: &'a Open,
    group: Option<&'a str>,
    breadcrumb: Option<&'a str>,
    title: &'a str,
    active: bool,
    text: &'a str,
    status: Option<TabItemStatus>,
    text_width: f32,
}

fn labels<'a>(
    l: &'a crate::live::Live,
    selected: Option<usize>,
    titled: Option<usize>,
    k: &Kit,
) -> Vec<Label<'a>> {
    let font = layout::font(k);
    let tabs = &l.tabs;
    tabs.groups
        .slots(&l.app, &tabs.open, &tabs.visible)
        .into_iter()
        .map(|slot| {
            let tab = &tabs.open[slot.index];
            let group = tab.feed().project_group(&l.app);
            let active = selected == Some(slot.index);
            let (title, _) = identity(&l.app, tab);
            let breadcrumb = (active && tabs.visible.len() == 1).then(|| {
                group.map_or("Chats", |path| crate::checkouts::project_name(&l.app, path))
            });
            let text = group
                .filter(|_| breadcrumb.is_none() && titled != Some(slot.index) && !slot.scoped)
                .map(|path| crate::checkouts::project_name(&l.app, path))
                .filter(|name| !name.is_empty())
                .unwrap_or(title);
            let status = status(&l.app, tab, active);
            Label {
                slot,
                tab,
                group,
                breadcrumb,
                title,
                active,
                text,
                status,
                text_width: rune::text::measure(text, &[], font, None).0.ceil()
                    + breadcrumb.map_or(0., |project| layout::breadcrumb_width(project, k)),
            }
        })
        .collect()
}

fn item<'a>(
    s: &'a Workspace,
    k: &'a Kit,
    label: Label<'a>,
    width: f32,
    shift: f32,
    divider: bool,
) -> TabItem<'a, Workspace> {
    let l = live(s);
    let custom_title = label.slot.scoped || label.breadcrumb.is_some();
    let text = if custom_title {
        std::borrow::Cow::Borrowed("")
    } else {
        layout::shorten(&label, width, k)
    };
    let shortened = text != label.text;
    let mut item = TabItem::new(label.tab.id(), text)
        .status(label.status)
        .closable(true);
    if label.active && label.text != label.title {
        item = item.help(label.title);
    }
    if custom_title {
        item = item.avatar(rune::el());
    } else {
        item = item.avatar(l.feed.project_badge(&l.app, label.group, k).size(16., 16.));
    }
    let mut editing = false;
    if let Open::Local { index, .. } = label.tab
        && let Some(editor) =
            crate::commands::rename::view(s, *index, crate::commands::rename::Place::Heading, k)
    {
        item = item.editor(editor);
        editing = true;
    }
    item.decorate(move |mut slot, _| {
        if label.breadcrumb.is_some() {
            slot = slot.radius(k.radius.md).hover(k.c.hover);
        }
        if let Some(path) = label.group {
            slot = crate::context::project_tab(slot, path, format!("t-{}", label.tab.id()));
        }
        if custom_title {
            slot = slot.hover_group().label(label.title);
            // Rune reserves a leading avatar even when empty. Let the label use
            // that space and keep the native close/status target at the end.
            if !editing {
                slot = slot.child(layout::title(&label, k, width));
            }
            if divider {
                slot = slot.child(
                    rune::el()
                        .pin(None, Some(7.), Some(-(layout::GAP * 0.5)), Some(7.))
                        .w(1.)
                        .fill(k.c.border_weak)
                        .a11y_hidden(),
                );
            }
        } else if label.text != label.title {
            slot = slot.label(format!("{} · {}", label.text, label.title));
        } else if shortened {
            slot = slot.label(label.title);
        }
        slot.w(width)
            .offset(shift, 0.)
            .hover_delays(Duration::from_millis(500), Duration::ZERO)
    })
}

pub(super) fn plus(k: &Kit) -> El {
    IconButton::new(&PLUS)
        .control_size(ControlSize::Small)
        .variant(IconButtonVariant::GhostMuted)
        .label("New thread")
        .help("New thread in this worktree and provider")
        .on_press(new_thread)
        .build(k)
        .key("thread-tabs-new")
}

pub(crate) fn strip(s: &Workspace, k: &Kit, viewport: Option<f32>) -> El {
    if let Some((rail, width)) = pins::rail(s, k, viewport) {
        let room = viewport.map(|v| (v - width - layout::GAP).max(0.));
        return row()
            .center_y()
            .w_full()
            .min_w(0.)
            .gap(layout::GAP)
            .child(rail)
            .child(row().min_w(0.).grow(1.).child(threads(s, k, room)));
    }
    threads(s, k, viewport)
}

fn threads(s: &Workspace, k: &Kit, viewport: Option<f32>) -> El {
    let l = live(s);
    let selected = l.tabs.selected;
    let active = l.tabs.active().map(Open::id);
    let sizing = l.tabs.held.unwrap_or(layout::PointerLayout {
        title: selected,
        viewport,
    });
    let labels = labels(l, selected, sizing.title, k);
    let slots: Vec<_> = labels.iter().map(|label| label.slot).collect();
    let scoped = slots.iter().any(|slot| slot.scoped);
    let single = l.tabs.visible.len() == 1;
    let translucent = k.c.bg_deep.a < 1.
        || cfg!(target_os = "macos")
            && l.app.preferences.translucent_sidebar
            && s.sidebar_visible();
    let strip_kit = (translucent || single).then(|| groups::strip_kit(k, single, translucent));
    let selected = selected.and_then(|i| slots.iter().position(|slot| slot.represents(i)));
    let titled = sizing
        .title
        .and_then(|i| slots.iter().position(|slot| slot.represents(i)));
    let layout = layout::measure(&l.tabs, &labels, titled, sizing.viewport);
    let count = labels.len();
    let items: Vec<_> = labels
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let shift = layout.drag.map_or(0., |drag| drag.shift(i));
            let divider =
                label.slot.scoped && !label.active && i + 1 < count && selected != Some(i + 1);
            item(s, k, label, layout.widths[i], shift, divider)
        })
        .collect();
    let trailing = if layout.crowded {
        row()
            .center_y()
            .gap(layout::GAP)
            .child(plus(k))
            .child(crate::context::tab_switcher(
                s,
                k,
                "thread-switcher",
                "Open threads",
                |l| {
                    let active = l.tabs.active().map(Open::feed);
                    l.tabs
                        .visible()
                        .map(|tab| {
                            let (title, provider) = identity(&l.app, tab);
                            let project = context(l, tab);
                            crate::context::Tab {
                                id: tab.id(),
                                title: title.to_owned(),
                                detail: Some(format!("{project} · {provider}")),
                                selected: active.as_ref().is_some_and(|feed| tab.matches(feed)),
                            }
                        })
                        .collect()
                },
                switching::choose,
            ))
    } else {
        plus(k)
    };
    let left = rune::memo::window_layout_with(layout::SCROLL, |r| r[0]);
    let widths = Rc::new(layout.widths);
    let close_widths = widths.clone();
    let strip = TabStrip::new("thread-tabs-bar", TabOrientation::Horizontal)
        .label("Open threads")
        .tabs(items)
        .active(active.as_deref())
        .viewport_width(viewport)
        .gap(layout::GAP)
        .overflow(layout.overflow)
        // Changing the selection also changes the labels and their widths.
        .select_on_drag_start(false)
        .drag_state(&l.tabs.drag, move |s: &mut Workspace| {
            live_mut(s).tabs.track_drag(&widths)
        })
        .close_icon(&glyphs::CLOSE)
        .busy_indicator(switching::ring)
        .close_tab_stop(true)
        .words(TabWords {
            close: "Close tab",
            busy: "Working",
            attention: "Needs attention",
            unread: "Unread",
            failed: "Failed",
            saved: "Saved",
        })
        .trailing_action(trailing)
        .trailing_width(layout.trailing)
        .on_hover(|s: &mut Workspace, _, inside, _| {
            live_mut(s).tabs.preview = if inside {
                Preview::Open
            } else {
                Preview::Hidden
            };
        })
        .on_select(move |s: &mut Workspace, id: &str, tx: &mut Tx| {
            select(s, id);
            if !scoped && !id.starts_with("project-") && tx.press_point().is_some() {
                let tabs = &mut live_mut(s).tabs;
                tabs.preview = Preview::Hidden;
                tabs.held = Some(sizing);
                layout::keep_scroll(left, tx);
            }
        })
        .on_close(move |s: &mut Workspace, id: &str, _: &mut Tx| {
            live_mut(s).tabs.locked_widths.clone_from(&close_widths);
            close(s, id);
        })
        .on_reorder(
            move |s: &mut Workspace, mut reorder: TabReorder, _: &mut Tx| {
                if let Some(slot) = live_mut(s).tabs.drop_slot.take() {
                    reorder.to = slot;
                }
                if selected != Some(reorder.from) && !reorder.id.starts_with("project-") {
                    select(s, &reorder.id);
                }
                let l = live_mut(s);
                let active = l.tabs.active().map(Open::feed);
                groups::reorder(&mut l.tabs.open, &slots, reorder);
                l.tabs.regroup(&mut l.app, active.as_ref());
                l.schedule();
            },
        )
        .build(strip_kit.as_ref().unwrap_or(k))
        .children(preview::view(s, k));
    row()
        .w_full()
        .min_w(0.)
        .child(strip)
        .on_hover_change(|s: &mut Workspace, inside, tx| {
            let tabs = &mut live_mut(s).tabs;
            if !inside && tabs.held.take().is_some() {
                tabs.revealed = None;
            } else {
                tx.live_only();
            }
        })
}
