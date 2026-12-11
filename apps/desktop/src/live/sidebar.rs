//! Session-first navigation. Feed controls and timers belong to this feature.
mod badge;
mod feed;
mod group;
mod row;
mod session;
mod vm;

use std::rc::Rc;

use caelum_core::application::{FeedSession, Workspace as Application};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, icon, row, text, text_input};
use rune_kit::{Kit, ScrollBar, glyphs};

use super::{live, live_mut};
use crate::{
    PLUS, Workspace,
    context::EditMenu,
    panels::{Panels, Screen},
    quiet_button, ui,
};
use feed::Feed;
use group::Item;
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
    badges: badge::State,
    discovered: std::collections::HashSet<caelum_core::application::Scope>,
    recency: Recency,
    collapsed: [bool; 5],
    visible: Vec<FeedSession>,
    query: Option<(Feed, String, bool)>,
    refreshed_projects: std::collections::HashSet<String>,
    reveal_selected: bool,
    selected: Option<FeedSession>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            badges: Default::default(),
            discovered: Default::default(),
            recency: Recency::Paused {
                displayed_at: caelum_core::application::presentation::now(),
            },
            collapsed: [false; 5],
            visible: Vec::new(),
            query: None,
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

    pub(crate) fn project_badge(&self, app: &Application, path: &str, k: &Kit) -> El {
        self.badges.view(app, path, k)
    }

    pub fn displayed_at(&self) -> u64 {
        self.recency.displayed_at()
    }

    pub fn set_display_clock(&mut self, displayed_at: u64) {
        self.recency = Recency::Paused { displayed_at };
    }

    pub(super) fn is_collapsed(&self, group: group::Temporal) -> bool {
        self.collapsed[group.index()]
    }

    pub(super) fn toggle_group(&mut self, group: group::Temporal) {
        let collapsed = &mut self.collapsed[group.index()];
        *collapsed = !*collapsed;
    }

    pub(super) fn set_group(&mut self, group: group::Temporal, collapsed: bool) {
        self.collapsed[group.index()] = collapsed;
    }

    pub fn discover(&mut self, app: &mut Application) {
        self.discovered
            .retain(|scope| app.project_is_open(&scope.project));
        let scopes: Vec<_> = app
            .projects
            .iter()
            .flat_map(|p| {
                caelum_core::application::Provider::ALL.map(|provider| {
                    caelum_core::application::Scope {
                        project: p.path.clone(),
                        provider,
                    }
                })
            })
            .collect();
        for scope in scopes {
            if self.discovered.insert(scope.clone()) {
                app.discover_sessions(scope);
            }
        }
    }
    pub fn hidden(&mut self) {
        self.visible.clear();
        self.set_display_clock(self.displayed_at());
    }
    pub fn poll(
        &mut self,
        app: &mut Application,
        panels: &Panels,
        tx: &mut Tx,
        clock: bool,
    ) -> bool {
        let mut changed = self.badges.sync(app);
        let feed = Feed::for_screen(app, panels.screen);
        let query = search_query(panels);
        let archived = panels.archived;
        let selected = app.selected_feed_session();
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
        if self.query.as_ref().is_none_or(|(scope, text, archive)| {
            *scope != feed || text != query || *archive != archived
        }) {
            let rows = feed.rows(app, query, archived);
            self.visible.retain(|row| rows.contains(row));
            if self.reveal_selected {
                if let Some(row) = &selected {
                    tx.scroll_into_view(row::key(row));
                }
                self.reveal_selected = false;
            } else {
                tx.scroll_to_y("sidebar-scroll", 0.0);
            }
            self.query = Some((feed, query.to_owned(), archived));
        }
        if self.selected != selected {
            self.selected = selected;
            if let Some(row) = &self.selected {
                tx.scroll_into_view(row::key(row));
            }
            changed = true;
        }
        if clock && !app.window_background {
            let now = caelum_core::application::presentation::now();
            changed |= self
                .visible
                .iter()
                .filter_map(|row| row.last_activity(app))
                .any(|at| age(Some(at), self.displayed_at()).0 != age(Some(at), now).0);
            let deadline = self
                .visible
                .iter()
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
        panels.sessions.text.as_str()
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
    let threads = threads(s, k).px(12.0);
    if translucent {
        col()
            .key("workspace-sidebar-material")
            .w_full()
            .h_full()
            .system_material(rune::SystemMaterial::Sidebar)
            .fill(k.c.bg_deep)
            .child(threads.fill(k.alpha(k.c.bg_deep, if k.dark { 0.82 } else { 0.87 })))
    } else {
        threads
    }
}

fn threads(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let root = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(4.0)
        .label("Threads")
        .children((!ui::rail::visible(l.window_width.get())).then(|| compact_nav(l, k)));
    if let Some(filter) = &l.commands.sessions {
        let rows = Rc::new(filter.rows(l));
        return scoped_sidebar(s, k, root, filter, rows);
    }
    let feed = Feed::for_screen(&l.app, l.panels.screen);
    let query = search_query(&l.panels);
    let rows = feed.rows(&l.app, query, l.panels.archived);
    let items = Rc::new(group::build(
        &l.app,
        rows,
        l.panels.archived,
        l.feed.displayed_at(),
        &l.feed.collapsed,
    ));
    let empty = if !query.is_empty() {
        "No matching sessions"
    } else if l.panels.archived {
        "No archived sessions"
    } else {
        feed.empty_label()
    };
    root.child(action_bar(l, k))
        .children(
            l.panels
                .searching_sessions
                .then(|| search_field(&l.panels.sessions, false, k)),
        )
        .child(scroll(
            "sidebar-scroll",
            if items.is_empty() {
                empty_state(empty, k)
            } else {
                thread_list(k, items, false)
            },
            k,
        ))
}

fn scoped_sidebar(
    s: &Workspace,
    k: &Kit,
    root: El,
    filter: &crate::commands::sessions::Filter,
    rows: Rc<Vec<FeedSession>>,
) -> El {
    let items = Rc::new(rows.iter().cloned().map(Item::Thread).collect::<Vec<_>>());
    let empty = if filter.search.text.trim().is_empty() {
        "No sessions"
    } else {
        "No matching sessions"
    };
    root.child(filter.header(live(s), rows.len(), k))
        .child(search_field(&filter.search, true, k))
        .children(filter.notice(live(s)).map(|msg| ui::caption(msg, k).wrap()))
        .child(scroll(
            "scoped-sidebar-scroll",
            if items.is_empty() {
                empty_state(empty, k)
            } else {
                thread_list(k, items, true)
            },
            k,
        ))
}

fn thread_list(k: &Kit, items: Rc<Vec<Item>>, scoped: bool) -> El {
    let keys = items.clone();
    let builders = items.clone();
    let visible = items.clone();
    let count = items.len();
    let list = col()
        .w_full()
        .key("sidebar-list")
        .role("list")
        .label("Threads")
        .focus_group();
    let list = if scoped { list } else { list.focus_follows() };
    let kit = k.clone();
    list.growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            row::HEIGHT,
            move |_: &Workspace, i| group::key(&keys[i], scoped).into(),
            move |s: &Workspace, i| match &builders[i] {
                Item::Header { group, count } => {
                    group::header(*group, *count, live(s).feed.is_collapsed(*group), &kit)
                }
                Item::Thread(target) => {
                    let item = match target {
                        FeedSession::Local(index) => {
                            session::view(s, &kit, *index, i, builders.len())
                        }
                        FeedSession::Vm(link) => vm::view(s, &kit, link, i, builders.len()),
                    };
                    if !scoped {
                        return item;
                    }
                    let l = live(s);
                    let Some(filter) = &l.commands.sessions else {
                        return item;
                    };
                    if !filter.can_switch(l) {
                        return item.disabled(true).focusable(false);
                    }
                    let chosen = filter.cursor.as_ref() == Some(target);
                    let item = if chosen { item.fill(kit.c.hover) } else { item };
                    let target = target.clone();
                    item.focus_selected(chosen)
                        .on_press_tx(move |s, tx| crate::commands::sessions::choose(s, &target, tx))
                }
            },
        )
        .virtual_rows_version(items.as_ref())
        .on_visible_rows(move |s: &mut Workspace, range| {
            s.live.as_mut().unwrap().feed.visible = range
                .filter_map(|i| visible.get(i).and_then(Item::thread).cloned())
                .collect();
            false
        })
}

fn scroll(key: &str, body: El, k: &Kit) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .min_h(80.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
        .scroll_bar(k)
}

fn empty_state(title: &str, k: &Kit) -> El {
    col()
        .w_full()
        .padding(12.0)
        .child(ui::caption(title, k).color(k.c.text_muted))
}

fn compact_nav(l: &super::Live, k: &Kit) -> El {
    let home = l.panels.screen == crate::panels::Screen::Home;
    let overview = l.panels.screen == crate::panels::Screen::Overview;
    let settings = l.panels.overlay() == Some(crate::panels::Screen::Settings);
    row()
        .key("compact-navigation")
        .w_full()
        .h(30.0)
        .px(4.0)
        .gap(2.0)
        .center_y()
        .child(
            ui::highlighted_tab("Home", home, k)
                .grow(1.0)
                .on_press(|s: &mut Workspace| {
                    crate::home::open(s);
                    s.finish_sidebar_navigation();
                })
                .key("nav-home"),
        )
        .child(
            ui::highlighted_tab("Overview", overview, k)
                .grow(1.0)
                .on_press(|s: &mut Workspace| {
                    crate::overview::open_from_nav(s);
                    s.finish_sidebar_navigation();
                })
                .key("nav-overview"),
        )
        .child(
            ui::highlighted_tab("Settings", settings, k)
                .grow(1.0)
                .on_press(|s: &mut Workspace| crate::settings::open(live_mut(s)))
                .key("nav-settings"),
        )
}

fn action_bar(l: &super::Live, k: &Kit) -> El {
    let feed = Feed::for_screen(&l.app, l.panels.screen);
    let search_open = l.panels.searching_sessions;
    let picker_open = crate::palette::destinations::picker_shown(l);
    row()
        .key("thread-actions")
        .w_full()
        .h(32.0)
        .px(4.0)
        .gap(1.0)
        .center_y()
        .child(
            k.interactive(
                row()
                    .h(28.0)
                    .px(8.0)
                    .gap(3.0)
                    .center_y()
                    .radius(6.0)
                    .fill(if picker_open {
                        k.c.hover
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(text("Projects").font(k.ty.ui_medium).color(if picker_open {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    }))
                    .child(icon(&glyphs::CHEVRON_DOWN, 10.0).color(k.c.icon_muted)),
            )
            .key("open-launcher")
            .role("button")
            .label("Projects")
            .help("Projects, worktrees and remote machines")
            .expanded(picker_open)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(|s: &mut Workspace| {
                crate::palette::destinations::toggle_projects(s, "open-launcher")
            }),
        )
        .child(
            quiet_button(&glyphs::SEARCH, "Search sessions · ⌘F")
                .expanded(search_open)
                .on_press_tx(toggle_search)
                .build(k)
                .key("search-sessions"),
        )
        .child(rune::el().grow(1.0))
        .children((l.panels.screen != Screen::Home).then(|| {
            quiet_button(&PLUS, "New session in this project")
                .on_press(new_session_default)
                .build(k)
                .key("new-session")
        }))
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
            .key("toggle-archived"),
        )
        .child(
            quiet_button(&ui::REFRESH, "Refresh sessions")
                .disabled(!feed.can_refresh(&l.app, l.panels.archived))
                .on_press(|s: &mut Workspace| {
                    let l = live_mut(s);
                    Feed::for_screen(&l.app, l.panels.screen)
                        .refresh(&mut l.app, l.panels.archived);
                })
                .build(k)
                .key("refresh-sessions"),
        )
}

fn search_field(search: &TextEdit, scoped: bool, k: &Kit) -> El {
    row()
        .key("session-search-field")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(7.0)
        .center_y()
        .radius(6.0)
        .fill(if search.focused {
            k.c.bg_base
        } else {
            ui::tonal_fill(k)
        })
        .border(
            1.0,
            if search.focused {
                k.c.border_focus
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .child(
            icon(&glyphs::SEARCH, 13.0)
                .color(k.c.icon_muted)
                .a11y_hidden(),
        )
        .child(
            text_input(search, k.ty.ui)
                .single_line()
                .label("Search sessions")
                .placeholder("Search sessions", k.c.text_faint)
                .color(k.c.text_base)
                .selection_color(k.selection())
                .grow(1.0)
                .min_w(0.0)
                .h(30.0)
                .py(5.0)
                .edit_menu_changed(
                    if scoped {
                        "scoped-session-search"
                    } else {
                        "session-search"
                    },
                    |s| {
                        let l = live_mut(s);
                        Some(match &mut l.commands.sessions {
                            Some(f) => &mut f.search,
                            None => &mut l.panels.sessions,
                        })
                    },
                    |s, tx| {
                        if let Some(f) = &mut live_mut(s).commands.sessions {
                            f.cursor = None;
                            tx.scroll_to_instant("scoped-sidebar-scroll", 0., 0.);
                        }
                    },
                )
                .on_input_key(on_key),
        )
}

/// The sidebar's primary New session action targets the active project's
/// default provider instead of borrowing the selected thread's provider.
fn new_session_default(s: &mut Workspace) {
    s.terminal_sidebar.end_peek();
    let l = live_mut(s);
    let project = crate::checkouts::navigation_path(l);
    if l.panels.screen == Screen::Remote
        || project
            .and_then(caelum_core::remote::native::lane)
            .is_some()
    {
        s.new_session();
        return;
    }
    let provider = project.map_or_else(
        || l.app.default_provider_for(None),
        |project| l.app.project_default_provider(project),
    );
    l.start_draft(project.map(str::to_owned), provider, None);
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
    l.feed.reveal_selected = true;
    let focus = l
        .app
        .selected_feed_session()
        .map(|row| {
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
    if s.live
        .as_ref()
        .is_none_or(|l| index >= l.app.sessions.len())
    {
        return;
    }
    let l = live_mut(s);
    let trace = l.latency.begin("navigate");
    l.latency.track(trace, Some(index), true);
    let group = l
        .app
        .group_path(&l.app.sessions[index].scope.project)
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
    let l = live(s);
    if l.commands.sessions.is_some() {
        return crate::commands::sessions::key(s, ev, tx);
    }
    if matches!(ev.key, Key::Left | Key::Right)
        && !ev.mods.cmd
        && !ev.mods.alt
        && (tx.focus_within("sidebar-list")
            || tx.focus_within("sidebar-scroll")
            || tx.focus_within("scoped-sidebar-scroll"))
        && let Some(selected) = l.app.selected_feed_session()
    {
        let group = group::group_of(&l.app, &selected, l.panels.archived, l.feed.displayed_at());
        let collapse = ev.key == Key::Left;
        if l.feed.is_collapsed(group) != collapse {
            live_mut(s).feed.set_group(group, collapse);
            if collapse {
                tx.focus(format!("thread-group-{}", group.slug()), false);
            } else {
                tx.focus(row::key(&selected), false);
            }
        }
        return true;
    }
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
