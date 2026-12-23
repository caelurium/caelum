//! Session-first navigation. Feed controls and timers belong to this feature.
mod badge;
mod feed;
mod group;
mod list;
mod reorder;
mod row;
mod sections;
mod session;
mod vm;

pub(super) use session::preview;

use std::rc::Rc;

use super::select_feed;
use caelum_core::application::{FeedSession, Workspace as Application};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, icon, row, text};
use rune_kit::{Kit, ScrollBar, ScrollBarStyle, glyphs};

use super::{live, live_mut};
use crate::{
    PLUS, Workspace,
    panels::{Panels, Screen},
    quiet_button, ui,
};
use feed::Feed;
use group::Item;
pub(crate) use sections::open_section;
pub(crate) const SESSION_ROW_HEIGHT: f32 = row::HEIGHT;

enum Recency {
    Paused {
        displayed_at: u64,
    },
    Showing {
        displayed_at: u64,
        wake_at: Option<u64>,
    },
}

impl Recency {
    fn displayed_at(&self) -> u64 {
        match self {
            Self::Paused { displayed_at } | Self::Showing { displayed_at, .. } => *displayed_at,
        }
    }
}

pub struct State {
    sections: sections::Sections,
    badges: badge::State,
    discovered: std::collections::HashSet<String>,
    recency: Recency,
    collapsed: std::collections::HashSet<group::Group>,
    navigation: feed::Navigation,
    project_drag: Option<reorder::ProjectDrag>,
    visible: list::Visible,
    query: Option<(Feed, String, bool)>,
    search_cursor: Option<FeedSession>,
    refreshed_projects: std::collections::HashSet<String>,
    reveal_selected: bool,
    selected: Option<FeedSession>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            sections: Default::default(),
            badges: Default::default(),
            discovered: Default::default(),
            recency: Recency::Paused {
                displayed_at: caelum_core::application::presentation::now(),
            },
            collapsed: Default::default(),
            navigation: Default::default(),
            project_drag: None,
            visible: Default::default(),
            query: None,
            search_cursor: None,
            refreshed_projects: Default::default(),
            reveal_selected: false,
            selected: None,
        }
    }
}

impl State {
    pub(crate) fn project_ink(&self, app: &Application, path: &str, k: &Kit) -> rune::Color {
        self.badges.ink(app, path, k)
    }

    pub(crate) fn project_badge(&self, app: &Application, path: Option<&str>, k: &Kit) -> El {
        self.badges.view(app, path, k)
    }

    pub fn displayed_at(&self) -> u64 {
        self.recency.displayed_at()
    }

    pub fn set_display_clock(&mut self, displayed_at: u64) {
        self.recency = Recency::Paused { displayed_at };
    }

    fn set_group(&mut self, group: group::Group, collapsed: bool) {
        if collapsed {
            self.visible.fold(&group);
            self.collapsed.insert(group);
        } else {
            self.collapsed.remove(&group);
        }
    }

    pub fn discover(&mut self, app: &mut Application) {
        // All providers are discovered together. Avoid rebuilding their scopes
        // and resolving every project's worktree root on every animation tick.
        if self.discovered.len() == app.projects.len()
            && app
                .projects
                .iter()
                .all(|p| self.discovered.contains(&p.path))
        {
            return;
        }
        self.discovered.retain(|path| app.project_is_open(path));
        for i in 0..app.projects.len() {
            let path = &app.projects[i].path;
            if self.discovered.insert(path.clone()) {
                for provider in caelum_core::application::Provider::ALL {
                    app.discover_sessions(caelum_core::application::Scope {
                        project: app.projects[i].path.clone(),
                        provider,
                    });
                }
            }
        }
    }
    pub fn hidden(&mut self) {
        self.visible = Default::default();
        self.navigation = Default::default();
        self.project_drag = None;
        self.set_display_clock(self.displayed_at());
    }
    pub fn poll(
        &mut self,
        app: &mut Application,
        panels: &Panels,
        tx: &mut Tx,
        clock: bool,
        focused: Option<usize>,
    ) -> bool {
        let mut changed = self.badges.sync(app);
        let feed = self.sections.feed(app, panels.screen, focused);
        let query = search_query(panels);
        let archived = panels.archived;
        let selected = focused
            .map(FeedSession::Local)
            .or_else(|| app.selected_feed_session());
        let restored = self.sections.remember(&feed, selected.as_ref(), panels, tx);
        self.refreshed_projects
            .retain(|path| feed.includes_project(app, path));
        if self
            .query
            .as_ref()
            .is_none_or(|(scope, _, _)| *scope != feed)
        {
            feed.refresh_pull_requests(app);
            self.refreshed_projects = app
                .projects
                .iter()
                .filter(|p| feed.includes_project(app, &p.path))
                .map(|p| p.path.clone())
                .collect();
        } else {
            let added: Vec<_> = app
                .projects
                .iter()
                .filter(|p| {
                    feed.includes_project(app, &p.path)
                        && !self.refreshed_projects.contains(&p.path)
                })
                .map(|p| p.path.clone())
                .collect();
            if !added.is_empty() {
                for path in added {
                    app.refresh_feed_pull_requests(Some(&path));
                    self.refreshed_projects.insert(path);
                }
            } else if self.selected != selected
                && let Some(path) = app.active_project.clone()
                && feed.includes_project(app, &path)
            {
                app.refresh_feed_pull_requests(Some(&path));
            }
        }
        let query_changed = self.query.as_ref().is_none_or(|(scope, text, archive)| {
            *scope != feed || text != query || *archive != archived
        });
        if query_changed {
            let rows = feed.rows(app, query, archived);
            self.search_cursor = if query.is_empty() {
                None
            } else {
                rows.iter().find(|row| row.can_open(app)).cloned()
            };
            changed = true;
            self.visible.retain(&rows);
            self.navigation.reset(app, rows, self.displayed_at(), query);
            if self.reveal_selected {
                if let Some(row) = &selected {
                    tx.scroll_into_view(row::key(row));
                }
                self.reveal_selected = false;
            } else if !restored {
                tx.scroll_to_y("sidebar-scroll", 0.0);
            }
        }
        if self.selected != selected {
            if !restored && let Some(row) = &selected {
                let owner =
                    group::group_of(app, row, archived, self, feed.by_project(app, archived));
                self.collapsed.remove(&owner);
                tx.scroll_into_view(row::key(row));
            }
            self.selected = selected;
            changed = true;
        }
        if query_changed {
            self.query = Some((feed, query.to_owned(), archived));
        }
        if clock && !app.window_background {
            let now = caelum_core::application::presentation::now();
            changed |= self
                .visible
                .rows()
                .filter_map(|row| row.last_activity(app))
                .any(|at| age(Some(at), self.displayed_at()).0 != age(Some(at), now).0);
            let deadline = self
                .visible
                .rows()
                .filter_map(|row| age(row.last_activity(app), now).1)
                .min();
            if let Some(at) = deadline
                && !matches!(self.recency, Recency::Showing { wake_at: Some(wake), .. } if wake == at && now < wake)
            {
                tx.wake_after(std::time::Duration::from_millis(
                    at.saturating_sub(now).max(1),
                ));
            }
            self.recency = Recency::Showing {
                displayed_at: now,
                wake_at: deadline,
            };
        } else {
            self.set_display_clock(self.displayed_at());
        }
        changed
    }
}

impl super::Live {
    // A split keeps the primary tab selected while the other pane has focus.
    pub(super) fn sidebar_focus(&self) -> Option<usize> {
        let index = match self.panels.screen {
            Screen::Home => None,
            Screen::Conversation | Screen::Overview => crate::split::composer_target(self),
            _ => self.app.selected,
        }?;
        if self.commands.sessions.is_some() {
            Some(index)
        } else {
            self.app.tab_owner(index)
        }
    }

    pub(crate) fn reveal_new_session(&mut self) {
        self.feed.selected = None;
        self.panels.sessions.clear();
        self.panels.searching_sessions = false;
        self.panels.sessions.focused = false;
        self.panels.archived = false;
    }
}

fn search_query(panels: &Panels) -> &str {
    if panels.searching_sessions {
        panels.sessions.text.trim()
    } else {
        ""
    }
}

fn age(at: Option<u64>, now: u64) -> (String, Option<u64>) {
    let Some(at) = at else {
        return (String::new(), None);
    };
    let elapsed = now.saturating_sub(at);
    let (unit, suffix) = if elapsed < 3_600_000 {
        (60_000, "m")
    } else if elapsed < 86_400_000 {
        (3_600_000, "h")
    } else {
        (86_400_000, "d")
    };
    let count = elapsed / unit;
    (
        if elapsed < 60_000 {
            "now".into()
        } else {
            format!("{count}{suffix}")
        },
        Some(at.saturating_add((count + 1).saturating_mul(unit))),
    )
}

pub fn sidebar(s: &Workspace, k: &Kit, translucent: bool) -> El {
    let threads = threads(s, k)
        .px(12.0)
        .children(super::approval_rules::background(s, k, true))
        .child(ui::divider(k))
        .child(ui::navigation::footer(live(s), k));
    if translucent {
        let tint = k.alpha(k.c.bg_deep, if k.dark { 0.82 } else { 0.87 });
        col()
            .key("workspace-sidebar-material")
            .w_full()
            .h_full()
            .system_material(rune::SystemMaterial::Sidebar)
            .fill(k.c.bg_deep)
            .child(threads.linear_gradient(
                std::f32::consts::PI,
                [(0., k.c.bg_deep), (0.06, tint), (1., tint)],
            ))
    } else {
        threads
    }
}

fn grouped(l: &super::Live, rows: Vec<FeedSession>, projects: bool) -> Vec<Item> {
    // Streaming activity can change recency under the pointer. Keep the
    // headings in their starting order until the drag ends.
    let order = l
        .feed
        .project_drag
        .as_ref()
        .map_or(&l.app.preferences.project_order, |drag| &drag.order);
    group::build(
        &l.app,
        rows,
        l.panels.archived,
        projects.then_some(order),
        &l.feed,
    )
}

fn threads(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    // Keep both the feed and docked approvals usable in short windows.
    let compact = rune::memo::window_layout("sidebar-threads").is_some_and(|r| r[3] < 640.);
    let root = col()
        .key("sidebar-threads")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(if compact { 2. } else { 4. })
        .label("Threads")
        .child(ui::navigation::sidebar(l, k).gap(if compact { 0. } else { 2. }))
        .child(ui::divider(k));
    if let Some(filter) = &l.commands.sessions {
        let rows = Rc::new(filter.rows(l));
        return scoped_sidebar(s, k, root, filter, rows);
    }
    let feed = Feed::for_view(l);
    let query = search_query(&l.panels);
    let rows = feed.ordered_rows(l);
    let projects = query.is_empty() && feed.by_project(&l.app, l.panels.archived);
    let items = Rc::new(if query.is_empty() {
        grouped(l, rows, projects)
    } else {
        // Always show matches, even in a project the user explicitly folded.
        rows.into_iter().map(Item::Thread).collect()
    });
    let empty = if !query.is_empty() && l.panels.archived {
        "No matching archived sessions"
    } else if !query.is_empty() {
        "No matching sessions"
    } else if l.panels.archived {
        "No archived sessions"
    } else {
        feed.empty_label()
    };
    let checkout = crate::checkouts::displayed_checkout(l);
    let project = checkout
        .as_deref()
        .or(l.app.active_project.as_deref())
        .map(|path| l.app.session_group(path));
    let order = projects.then(|| reorder::Projects::new(&items));
    let body = if items.is_empty() {
        empty_state(empty, k)
    } else if let Some(order) = &order {
        list::threads(l, k, items, order, project)
    } else {
        list::flat(k, items, false, project)
    };
    root.child(action_bar(s, k, project, &feed))
        .children(
            l.panels
                .searching_sessions
                .then(|| search_field(&l.panels.sessions, false, l.panels.archived, k)),
        )
        .child(feed::retain_order(scroll(l, body, k, order)))
}

fn scoped_sidebar(
    s: &Workspace,
    k: &Kit,
    root: El,
    filter: &crate::commands::sessions::Filter,
    rows: Rc<Vec<FeedSession>>,
) -> El {
    let items = Rc::new(rows.iter().cloned().map(Item::Thread).collect::<Vec<_>>());
    root.child(filter.header(live(s), rows.len(), k))
        .child(search_field(&filter.search, true, false, k))
        .children(filter.notice(live(s)).map(|msg| ui::caption(msg, k).wrap()))
        .child(scroll(
            live(s),
            if let Some(action) = filter.attach_action(live(s), k) {
                action
            } else if items.is_empty() {
                empty_state("No matching sessions", k)
            } else {
                list::flat(k, items, true, None)
            },
            k,
            None,
        ))
}

fn scroll(l: &super::Live, body: El, k: &Kit, order: Option<Rc<reorder::Projects>>) -> El {
    const EDGE: f32 = 12.;
    // Keep the track in the inner half of the 12pt gutter, between the
    // session actions and the sidebar's resize grip.
    let bar = ScrollBarStyle::from_kit(k).webkit_parts(6., 1., 2.);
    let mut viewport = col()
        .key(if l.commands.sessions.is_some() {
            "scoped-sidebar-scroll"
        } else {
            "sidebar-scroll"
        })
        .self_stretch()
        .mr(-bar.strip())
        .pr(bar.strip())
        .grow(1.0)
        .min_h(80.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_fade(rune::ScrollFade::strength(EDGE).below_sticky())
        .scroll_margin(EDGE)
        .child(body);
    if let Some(order) = order {
        viewport = order.viewport(viewport.scroll_margin(group::PROJECT_HEIGHT + EDGE));
    }
    if l.commands.sessions.is_none() && !l.panels.archived && !l.panels.searching_sessions {
        viewport = l.feed.sections.track(viewport, l.showing_chats());
    }
    viewport.scroll_bar_styled(bar)
}

fn empty_state(title: &str, k: &Kit) -> El {
    col()
        .w_full()
        .padding(12.0)
        .child(ui::caption(title, k).color(k.c.text_muted))
}

fn action_bar(s: &Workspace, k: &Kit, project: Option<&str>, feed: &Feed) -> El {
    let l = live(s);
    let search_open = l.panels.searching_sessions;
    let picker_open = crate::palette::destinations::picker_shown(l);
    let compact = s.sidebar.width() < 232.;
    let all = feed.by_project(&l.app, l.panels.archived);
    let name = project.map_or("Projects", |path| {
        crate::checkouts::project_name(&l.app, path)
    });
    let help = project.map_or_else(
        || "Switch project".into(),
        |path| {
            format!(
                "Switch project · {name}\n{}",
                l.app.checkout_directory(path)
            )
        },
    );
    row()
        .key("thread-actions")
        .w_full()
        .h(32.0)
        .gap(if compact { 0. } else { 1. })
        .center_y()
        .hover_group()
        .child(if *feed == Feed::General {
            ui::Button::new("New chat")
                .icon(&PLUS)
                .variant(rune_kit::ButtonVariant::Ghost)
                .on_press(sections::new_session_default)
                .build(k)
                .h(28.)
                .self_center()
                .px(6.)
                .key("new-session")
        } else {
            let switcher = k.interactive(
                row()
                    .h(28.0)
                    .min_w(0.)
                    .shrink()
                    .px(if compact && all { 0. } else { 6. })
                    .gap(if compact { 0. } else { 6. })
                    .center_y()
                    .radius(6.0)
                    .fill(if picker_open {
                        k.c.pressed
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .children((!compact && !all).then(|| l.feed.project_badge(&l.app, project, k)))
                    .child(
                        text(if all { "All projects" } else { name })
                            .key("sidebar-project-name")
                            .font(rune::TextStyle {
                                weight: 600.,
                                ..if compact && all {
                                    k.ty.small_medium
                                } else {
                                    k.ty.ui_medium
                                }
                            })
                            .color(k.c.text_base)
                            .min_w(0.)
                            .shrink()
                            .truncate_middle(),
                    )
                    .child(
                        icon(&glyphs::CHEVRON_DOWN, 12.)
                            .color(k.c.icon_muted)
                            .a11y_hidden(),
                    ),
            );
            match project.filter(|p| !all && l.app.can_close_project(p)) {
                Some(p) => crate::context::project(switcher, p.into(), "open-launcher".into()),
                None => switcher,
            }
            .key("open-launcher")
            .role("button")
            .label(if all {
                format!("All projects, switch project, current: {name}")
            } else {
                format!("Switch project, current: {name}")
            })
            .help(help)
            .expanded(picker_open)
            .focusable(true)
            .focus_ring(1.5, -1.5, k.c.border_focus)
            .on_press(|s: &mut Workspace| {
                crate::palette::destinations::toggle_projects(s, "open-launcher")
            })
        })
        .child(rune::el().grow(1.0))
        // Reveal secondary actions without displacing Search and New session.
        .child(
            quiet_button(&ui::REFRESH, "Refresh sessions")
                .disabled(!feed.can_refresh(&l.app, l.panels.archived))
                .on_press(|s: &mut Workspace| {
                    let l = live_mut(s);
                    Feed::for_view(l).refresh(&mut l.app, l.panels.archived);
                })
                .build(k)
                .group_opacity(0., 1.)
                .key("refresh-sessions"),
        )
        .child(
            quiet_button(
                &ui::ARCHIVE,
                if l.panels.archived {
                    "Show active sessions"
                } else {
                    "Show archived sessions"
                },
            )
            .expanded(l.panels.archived)
            .on_press(|s: &mut Workspace| {
                let p = &mut live_mut(s).panels;
                p.archived = !p.archived;
            })
            .build(k)
            .group_opacity(if l.panels.archived { 1. } else { 0. }, 1.)
            .key("toggle-archived"),
        )
        .child(
            quiet_button(&glyphs::SEARCH, "Search sessions · ⌘F")
                .expanded(search_open)
                .on_press(toggle_search)
                .build(k)
                .key("search-sessions"),
        )
        .children(
            (l.panels.screen != Screen::Home && *feed != Feed::General).then(|| {
                quiet_button(&PLUS, "New session in this project")
                    .on_press(sections::new_session_default)
                    .build(k)
                    .key("new-session")
            }),
        )
}

fn search_field(search: &TextEdit, scoped: bool, archived: bool, k: &Kit) -> El {
    let label = if archived {
        "Search archived sessions"
    } else {
        "Search sessions"
    };
    let input = ui::picker::input(search, label, label, k).on_input_key(on_key);
    let field = if scoped {
        ui::picker::sidebar(
            input,
            "scoped-session-search",
            search,
            |s| Some(&mut live_mut(s).commands.sessions.as_mut()?.search),
            crate::commands::sessions::search_changed,
            k,
        )
    } else {
        ui::picker::sidebar(
            input,
            "session-search",
            search,
            |s| Some(&mut live_mut(s).panels.sessions),
            // Feed polling resets the cursor on query changes. Invalidating
            // the scope here would also refresh every project's PRs per edit.
            |_, _| {},
            k,
        )
    };
    field.key("session-search-field")
}

fn search_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live(s);
    let query = search_query(&l.panels);
    if query.is_empty()
        || ev.mods != Default::default()
        || !matches!(ev.key, Key::Up | Key::Down | Key::Enter)
    {
        return false;
    }
    let rows = Feed::for_view(l).ordered_rows(l);
    let cursor = l.feed.search_cursor.as_ref();
    let Some(i) = crate::commands::sessions::search_result(l, &rows, cursor, ev, tx) else {
        return true;
    };
    if ev.key == Key::Enter {
        select_feed(s, &rows[i]);
        close_search(s, tx);
    } else {
        tx.scroll_center_in_instant("sidebar-scroll", row::key(&rows[i]));
        live_mut(s).feed.search_cursor = Some(rows[i].clone());
    }
    true
}

fn toggle_search(s: &mut Workspace, tx: &mut Tx) {
    if live(s).panels.searching_sessions {
        close_search(s, tx);
    } else {
        open_search(s, tx);
    }
}

fn open_search(s: &mut Workspace, tx: &mut Tx) {
    s.set_sidebar_visible(true);
    let l = live_mut(s);
    l.panels.searching_sessions = true;
    l.panels.sessions.focused = true;
    tx.focus_when_shown("session-search", true);
}

fn close_search(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    l.panels.searching_sessions = false;
    l.panels.sessions.focused = false;
    l.panels.sessions.clear();
    l.feed.navigation = Default::default();
    l.feed.reveal_selected = l
        .feed
        .query
        .as_ref()
        .is_some_and(|(_, text, _)| !text.is_empty());
    let focus = l
        .sidebar_focus()
        .map(FeedSession::Local)
        .or_else(|| l.app.selected_feed_session())
        .map(|row| {
            let feed = Feed::for_view(l);
            let group = group::group_of(
                &l.app,
                &row,
                l.panels.archived,
                &l.feed,
                feed.by_project(&l.app, l.panels.archived),
            );
            l.feed.set_group(group, false);
            let key = row::key(&row);
            tx.scroll_into_view(key.clone());
            key
        })
        .unwrap_or_else(|| "search-sessions".into());
    tx.focus(focus, false);
}

pub(crate) fn select(s: &mut Workspace, index: usize) {
    select_at(s, index, true);
}

/// Opening a back/forward entry restores that selection without discarding the
/// forward branch it came from.
pub(crate) fn select_history(s: &mut Workspace, entry: &FeedSession) {
    match entry {
        FeedSession::Local(index) => select_at(s, *index, false),
        FeedSession::Vm(link) => crate::remote::open_session_row(s, link),
    }
}

fn select_at(s: &mut Workspace, index: usize, record: bool) {
    let Some(l) = s.live.as_mut() else { return };
    if !FeedSession::Local(index).can_open(&l.app) {
        return;
    }
    l.schedule();
    let session = &l.app.sessions[index];
    // Searches, sidebar clicks and the palette all target the focused pane.
    // Back/forward follows the primary tab's own history instead.
    if record
        && matches!(l.panels.screen, Screen::Conversation | Screen::Overview)
        && l.shows_split(l.window_width.get())
        && !session.archived()
        && !l.app.project_is_closed(&session.scope.project)
    {
        crate::split::choose_session(l, index);
        s.finish_sidebar_navigation();
        return;
    }
    l.split.active = crate::split::ActivePane::Primary;
    let trace = l.latency.begin("navigate");
    l.latency.track(trace, Some(index), true);
    let group = l
        .app
        .session_group(&l.app.sessions[index].scope.project)
        .to_owned();
    l.app.select(index);
    if record {
        l.panels.history.record(FeedSession::Local(index));
    }
    l.app
        .preferences
        .worktree_expanded
        .entry(group)
        .or_insert(false);
    l.panels.screen = Screen::Conversation;
    l.sync_tabs();
    s.finish_sidebar_navigation();
}

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if live(s).commands.sessions.is_some() {
        return crate::commands::sessions::key(s, ev, tx);
    }
    if tx.focused() == Some("session-search") && search_key(s, ev, tx) {
        return true;
    }
    let l = live(s);
    if ev.is_command('f')
        && !ev.mods.shift
        && (l.panels.searching_sessions
            || (l.panels.route_id().is_none()
                && !(s.inspector.is_open() && l.panels.inspector == Screen::Files)))
    {
        open_search(s, tx);
        return true;
    }
    if l.panels.searching_sessions && ev.key == Key::Escape {
        close_search(s, tx);
        return true;
    }
    false
}

#[cfg(test)]
mod tests;
