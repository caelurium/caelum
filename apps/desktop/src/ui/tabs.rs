//! The titlebar's open threads: browser-style tabs over an explicit working set.
//!
//! A tab is a conversation the user opened, not a row from the recency feed. Selecting a
//! session opens it, switching never reorders the set, and closing a tab removes only the
//! tab: the session, its draft and any running work stay untouched in the sidebar.

use crate::{
    PLUS, Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::{
    application::{FeedSession, Workspace as Application},
    remote::VmLink,
};
use rune::{El, Tx, icon, row};
use rune_kit::{
    ControlSize, IconButton, IconButtonVariant, Kit, glyphs,
    shell::{
        TabDragState, TabItem, TabItemStatus, TabOrientation, TabOverflow, TabReorder, TabStrip,
        TabWords,
    },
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
                (!session.forgotten() && !session.archived()).then(|| Self::Local {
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
                let session = app
                    .sessions
                    .get(*index)
                    .filter(|session| !session.forgotten() && !session.archived())?;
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

pub(crate) struct Close {
    pub(crate) was_active: bool,
    pub(crate) next: Option<Open>,
}

#[derive(Default)]
pub struct State {
    open: Vec<Open>,
    drag: TabDragState,
    revealed: Option<(usize, usize, u32)>,
}

impl State {
    /// Drop tabs whose conversations vanished or were archived, then open the active
    /// conversation if the titlebar is showing it. Recency never enters here: order is the
    /// order the user opened (or dragged) the tabs in.
    pub(crate) fn sync(&mut self, app: &Application, active: Option<&FeedSession>, allow: bool) {
        let mut open: Vec<Open> = Vec::with_capacity(self.open.len() + 1);
        let linked: Vec<VmLink> = if self.open.iter().any(|tab| matches!(tab, Open::Vm(_))) {
            (0..app.sessions.len())
                .filter(|&index| {
                    app.sessions
                        .get(index)
                        .is_some_and(|session| !session.forgotten() && !session.archived())
                })
                .filter_map(|index| app.linked_vm(index).cloned())
                .collect()
        } else {
            Vec::new()
        };
        for mut tab in self.open.drain(..) {
            match &mut tab {
                Open::Local { index, remote_id } => {
                    let Some(session) = app
                        .sessions
                        .get(*index)
                        .filter(|session| !session.forgotten() && !session.archived())
                    else {
                        continue;
                    };
                    // The local slot is the tab's identity. A keyed owner that turned into a
                    // different keyed session means the slot no longer holds this tab; drop it
                    // instead of acting on the replacement. Draft -> keyed, keyed -> draft and
                    // draft -> project attaches keep the same slot and stay open.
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
        if allow
            && let Some(active) = active
            && !self.open.iter().any(|tab| tab.matches(active))
            && let Some(tab) = Open::from_feed(app, active)
        {
            self.open.push(tab);
        }
    }

    pub(crate) fn id_for(&self, feed: &FeedSession) -> Option<String> {
        self.open.iter().find(|tab| tab.matches(feed)).map(Open::id)
    }

    // Reveal on selection or resize, but let the user scroll away to browse other tabs.
    pub(crate) fn reveal(&mut self, active: Option<&FeedSession>, width: f32, tx: &mut Tx) {
        let target = active
            .and_then(|feed| self.open.iter().position(|tab| tab.matches(feed)))
            .map(|index| (index, self.open.len(), width as u32));
        if self.revealed != target {
            self.revealed = target;
            if let Some((index, ..)) = target {
                tx.scroll_into_view(format!("t-{}", self.open[index].id()));
            }
        }
    }

    fn get(&self, id: &str) -> Option<Open> {
        self.open.iter().find(|tab| tab.id() == id).cloned()
    }

    pub(crate) fn close(&mut self, id: &str, active: Option<&FeedSession>) -> Close {
        let Some(position) = self.open.iter().position(|tab| tab.id() == id) else {
            return Close {
                was_active: false,
                next: None,
            };
        };
        let removed = self.open.remove(position);
        let was_active = active.is_some_and(|active| removed.matches(active));
        let next = was_active
            .then(|| {
                self.open
                    .get(position.min(self.open.len().saturating_sub(1)))
                    .cloned()
            })
            .flatten();
        Close { was_active, next }
    }

    fn reorder(&mut self, reorder: &TabReorder) {
        if reorder.from >= self.open.len() || reorder.to >= self.open.len() {
            return;
        }
        let tab = self.open.remove(reorder.from);
        self.open.insert(reorder.to, tab);
    }
}

fn activate(s: &mut Workspace, tab: &Open) {
    let target = tab.target(&live(s).app);
    match target {
        Some(FeedSession::Local(index)) => crate::live::select_session(s, index),
        Some(FeedSession::Vm(link)) => crate::remote::open_session_row(s, &link),
        None => {}
    }
}

pub(crate) fn select(s: &mut Workspace, id: &str) {
    let tab = live(s).tabs.get(id);
    if let Some(tab) = tab {
        // The switcher can reselect the active tab after the user scrolled it away.
        live_mut(s).tabs.revealed = None;
        activate(s, &tab);
    }
}

pub(crate) fn close(s: &mut Workspace, id: &str) {
    let active = {
        let l = live_mut(s);
        let active = l.app.selected_feed_session();
        let outcome = l.tabs.close(id, active.as_ref());
        if !outcome.was_active {
            return;
        }
        outcome.next
    };
    match active {
        Some(tab) => activate(s, &tab),
        // Closing the last tab leaves the conversation in the sidebar and its draft intact;
        // it does not archive the session or stop its work.
        None => crate::home::open(s),
    }
}

pub(crate) fn reorder(s: &mut Workspace, reorder: TabReorder) {
    live_mut(s).tabs.reorder(&reorder);
}

pub(crate) fn new_thread(s: &mut Workspace) {
    s.new_session();
    if let Some(l) = &mut s.live {
        l.sync_tabs();
    }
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
            if session.working() {
                Some(TabItemStatus::Busy)
            } else if l.needs_input(session) {
                Some(TabItemStatus::Attention)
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
    // The dots stay off the active tab; the busy ring stays on.
    status.filter(|status| !active || *status == TabItemStatus::Busy)
}

fn identity(app: &Application, tab: &Open) -> (String, String) {
    match tab {
        Open::Local { index, .. } => {
            let session = &app.sessions[*index];
            (
                title_line(session.display_title()).to_owned(),
                ui::provider_name(session.scope.provider).to_owned(),
            )
        }
        Open::Vm(link) => link.resolve(&app.remote.saved).map_or_else(
            || ("Untitled session".to_owned(), "VM".to_owned()),
            |(_, thread)| {
                (
                    title_line(thread.title()).to_owned(),
                    thread.provider.name().to_owned(),
                )
            },
        ),
    }
}

fn item<'a>(s: &'a Workspace, k: &Kit, tab: &Open, active: bool) -> TabItem<'a, Workspace> {
    let l = live(s);
    let (title, provider) = identity(&l.app, tab);
    let glyph = icon(ui::provider_glyph_named(&provider), 14.0)
        .color(if active {
            k.c.icon_base
        } else {
            k.c.icon_muted
        })
        .a11y_hidden();
    let mut item = TabItem::new(tab.id(), title)
        .status(status(&l.app, tab, active))
        .avatar(glyph)
        .closable(true);
    if let Open::Local { index, .. } = tab
        && let Some(editor) =
            crate::commands::rename::view(s, *index, crate::commands::rename::Place::Heading, k)
    {
        item = item.editor(editor);
    }
    item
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
    let l = live(s);
    let active_feed = l.app.selected_feed_session();
    let active = active_feed.as_ref().and_then(|feed| l.tabs.id_for(feed));
    let items: Vec<_> = l
        .tabs
        .open
        .iter()
        .map(|tab| {
            let is_active = active_feed.as_ref().is_some_and(|feed| tab.matches(feed));
            item(s, k, tab, is_active)
        })
        .collect();
    const MIN_WIDTH: f32 = 132.0;
    const GAP: f32 = 3.0;
    // Leave the native close target intact, but use empty drag space for long titles.
    let max_width = if let [tab] = l.tabs.open.as_slice() {
        let (title, _) = identity(&l.app, tab);
        (rune::text::measure(&title, &[], k.ty.ui_medium, None).0 + 64.).clamp(168., 520.)
    } else {
        224.
    };
    let crowded = items.len() > 1
        && viewport.is_some_and(|w| items.len() as f32 * (MIN_WIDTH + GAP) + 28.0 > w);
    let trailing = if crowded {
        row()
            .center_y()
            .gap(GAP)
            .child(plus(k))
            .child(crate::context::tab_switcher(
                s,
                k,
                "thread-switcher",
                "Open threads",
                |l| {
                    let active = l.app.selected_feed_session();
                    l.tabs
                        .open
                        .iter()
                        .map(|tab| {
                            let (title, provider) = identity(&l.app, tab);
                            let project = match tab {
                                Open::Local { index, .. } => {
                                    crate::checkouts::session_location(l, &l.app.sessions[*index])
                                }
                                Open::Vm(link) => link.resolve(&l.app.remote.saved).map_or_else(
                                    || "VM".into(),
                                    |(c, _)| crate::checkouts::vm_location(&l.app, c),
                                ),
                            };
                            crate::context::Tab {
                                id: tab.id(),
                                title,
                                detail: Some(format!("{project} · {provider}")),
                                selected: active.as_ref().is_some_and(|feed| tab.matches(feed)),
                            }
                        })
                        .collect()
                },
                |s, id, _| select(s, id),
            ))
    } else {
        plus(k)
    };
    TabStrip::new("thread-tabs-bar", TabOrientation::Horizontal)
        .label("Open threads")
        .tabs(items)
        .active(active.as_deref())
        .viewport_width(viewport)
        .gap(GAP)
        .overflow(TabOverflow::ShrinkThenScroll {
            min_width: MIN_WIDTH,
            max_width,
            pinned_width: 36.0,
            fade_width: 12.0,
        })
        .drag_state(&l.tabs.drag, |s: &mut Workspace| &mut live_mut(s).tabs.drag)
        .close_icon(&glyphs::CLOSE)
        .close_tab_stop(true)
        .words(TabWords {
            close: "Close tab",
            busy: "Working",
            attention: "Needs attention",
            unread: "Unread",
            failed: "Failed",
        })
        .trailing_action(trailing)
        .trailing_width(if crowded { 56.0 + GAP } else { 28.0 })
        .on_select(|s: &mut Workspace, id: &str, _: &mut Tx| select(s, id))
        .on_close(|s: &mut Workspace, id: &str, _: &mut Tx| close(s, id))
        .on_reorder(|s: &mut Workspace, reorder: TabReorder, _: &mut Tx| self::reorder(s, reorder))
        .build(k)
}
