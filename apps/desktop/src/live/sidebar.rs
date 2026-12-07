//! Session-first navigation. Feed controls and timers belong to this feature.
mod badge;
mod feed;
mod projects;
mod row;
mod session;
mod vm;

use std::rc::Rc;

use caelum_core::application::{FeedSession, Workspace as Application};
use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, icon, row, text, text_input};
use rune_kit::{Kit, ScrollBar, glyphs, shell::SidebarHeader};

use super::{live, live_mut};
use crate::{PLUS, Workspace, context::EditMenu, panels::Panels, quiet_button, ui};
use feed::Feed;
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
    visible: Vec<FeedSession>,
    query: Option<(Feed, String, bool)>,
    refreshed_projects: std::collections::HashSet<String>,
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
            visible: Vec::new(),
            query: None,
            refreshed_projects: Default::default(),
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
    pub fn close(&mut self) {}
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
        let query = panels.sessions.text.as_str();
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
            self.visible.retain(|i| rows.contains(i));
            tx.scroll_to_y("sidebar-scroll", 0.0);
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
        self.panels.archived = false;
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

pub fn sidebar(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let feed = Feed::for_screen(&l.app, l.panels.screen);
    let filter = l.commands.sessions.as_ref();
    let scoped = filter.is_some();
    let search = filter.map_or(&l.panels.sessions, |f| &f.search);
    let rows = Rc::new(filter.map_or_else(
        || feed.rows(&l.app, &search.text, l.panels.archived),
        |f| f.rows(l),
    ));
    let (keys, builders, visible) = (rows.clone(), rows.clone(), rows.clone());
    let kit = k.clone();
    let sessions = if rows.is_empty() {
        let title = if scoped || !l.panels.sessions.text.is_empty() {
            "No matching sessions"
        } else if l.panels.archived {
            "No archived sessions"
        } else {
            feed.empty_label()
        };
        col()
            .w_full()
            .padding(12.0)
            .child(ui::caption(title, k).color(k.c.text_muted))
    } else {
        let list = col()
            .w_full()
            .key("sidebar-list")
            .role("list")
            .label("Sessions")
            .focus_group();
        let list = if scoped { list } else { list.focus_follows() };
        list.growth(rune::GrowthSpec::default())
            .virtual_rows(
                rows.len(),
                row::HEIGHT,
                move |_: &Workspace, i| {
                    if scoped {
                        match &keys[i] {
                            FeedSession::Vm(link) => format!("vm-thread-{}", link.thread),
                            FeedSession::Local(index) => format!("provider-session-{index}"),
                        }
                    } else {
                        row::key(&keys[i])
                    }
                    .into()
                },
                move |s: &Workspace, i| {
                    let target = &builders[i];
                    let item = match target {
                        FeedSession::Local(index) => {
                            session::view(s, &kit, *index, i, builders.len())
                        }
                        FeedSession::Vm(link) => vm::view(s, &kit, link, i, builders.len()),
                    };
                    if let Some(filter) = &live(s).commands.sessions {
                        if !filter.can_switch(live(s)) {
                            return item.disabled(true).focusable(false);
                        }
                        let chosen = filter.cursor.as_ref() == Some(target);
                        let item = if chosen { item.fill(kit.c.hover) } else { item };
                        let target = target.clone();
                        item.focus_selected(chosen).on_press_tx(move |s, tx| {
                            crate::commands::sessions::choose(s, &target, tx)
                        })
                    } else {
                        item
                    }
                },
            )
            .virtual_rows_version(rows.as_ref())
            .on_visible_rows(move |s: &mut Workspace, range| {
                s.live.as_mut().unwrap().feed.visible =
                    range.filter_map(|i| visible.get(i).cloned()).collect();
                false
            })
    };
    let waiting = l.app.waiting_session_count();
    let overview_selected = l.panels.screen == crate::panels::Screen::Overview;
    let overview_nav = k
        .interactive(
            row()
                .w_full()
                .h(30.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(6.0)
                .fill(if overview_selected {
                    k.c.hover
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(
                    text("Overview")
                        .font(if overview_selected {
                            k.ty.ui_medium
                        } else {
                            k.ty.ui
                        })
                        .color(if overview_selected {
                            k.c.text_accent
                        } else {
                            k.c.text_muted
                        })
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children((waiting > 0).then(|| {
                    text(waiting.to_string())
                        .font(rune::TextStyle::new(10.5, 600.0))
                        .color(k.c.warning.fg)
                        .px(6.0)
                        .py(1.0)
                        .radius(9.0)
                        .fill(k.alpha(k.c.warning.fg, 0.14))
                })),
        )
        .role("tab")
        .label("Overview")
        .help(ui::shortcut("Overview · ⌘J"))
        .focusable(true)
        .focus_selected(overview_selected)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(crate::overview::open_from_nav)
        .key("nav-overview");
    let automations = crate::automations::active_root(l)
        .map(|project| {
            (
                project,
                crate::automations::attention_count(l),
                crate::automations::has_runs(l),
            )
        })
        .filter(|(_, attention, has_runs)| *attention > 0 || *has_runs);
    let automations_nav = automations.map(|(project, count, _)| {
        let selected = l.panels.overlay() == Some(crate::panels::Screen::Automations)
            && l.automations.project.as_deref() == Some(project.as_str());
        let attention = count > 0;
        k.interactive(
            row()
                .w_full()
                .h(30.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(6.0)
                .fill(if selected {
                    k.c.hover
                } else {
                    rune::Color::TRANSPARENT
                })
                .children(attention.then(|| {
                    rune::el()
                        .size(6.0, 6.0)
                        .radius(3.0)
                        .fill(k.c.warning.fg)
                        .a11y_hidden()
                }))
                .child(
                    text(if attention {
                        "Attention"
                    } else {
                        "Automations"
                    })
                    .font(if selected { k.ty.ui_medium } else { k.ty.ui })
                    .color(if attention {
                        k.c.warning.fg
                    } else if selected {
                        k.c.text_accent
                    } else {
                        k.c.text_muted
                    })
                    .grow(1.0)
                    .min_w(0.0),
                )
                .children(attention.then(|| {
                    text(count.to_string())
                        .font(rune::TextStyle::new(10.5, 600.0))
                        .color(k.c.warning.fg)
                        .px(6.0)
                        .py(1.0)
                        .radius(9.0)
                        .fill(k.alpha(k.c.warning.fg, 0.14))
                })),
        )
        .role("button")
        .label(if attention {
            "Attention"
        } else {
            "Automations"
        })
        .description(format!(
            "{} automation run{} ready to review in this project",
            count,
            if count == 1 { "" } else { "s" }
        ))
        .help(if attention {
            format!(
                "{count} completed or failed automation run{} in this project",
                if count == 1 { "" } else { "s" }
            )
        } else {
            "Open this project's automation runs".into()
        })
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            let project = project.clone();
            if count > 0 {
                crate::automations::open_attention_for(s, project);
            } else {
                crate::automations::open(s, project);
            }
        })
        .key("nav-automations")
    });
    let sidebar = col()
        .w_full()
        .h_full()
        .min_h(0.)
        .gap(4.0)
        .label("Projects and sessions");
    let sidebar = if scoped {
        sidebar
    } else {
        sidebar
            .child(
                ui::highlighted_tab("Home", l.panels.screen == crate::panels::Screen::Home, k)
                    .w_full()
                    .on_press(crate::home::open)
                    .key("nav-home")
                    .label("Home"),
            )
            .child(overview_nav)
            .children(automations_nav)
            .child(projects::view(s, k))
            .child(ui::divider(k))
    };
    let header = filter.map_or_else(
        || {
            SidebarHeader::new(if l.panels.archived {
                "Archived sessions"
            } else {
                "Sessions"
            })
            .count(rows.len())
            .action(
                row()
                    .gap(1.0)
                    .child(
                        quiet_button(&PLUS, "New session · ⌘N")
                            .on_press(|s: &mut Workspace| s.new_session())
                            .build(k)
                            .key("new-session"),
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
                    ),
            )
            .build(k)
            .key("sessions-heading")
        },
        |f| f.header(l, rows.len(), k),
    );
    sidebar
        .child(header)
        .child(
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
                        .placeholder("Search sessions", k.c.text_muted)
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
                ),
        )
        .children(
            filter
                .and_then(|f| f.notice(l))
                .map(|msg| ui::caption(msg, k).wrap()),
        )
        .child(
            col()
                .key(if scoped {
                    "scoped-sidebar-scroll"
                } else {
                    "sidebar-scroll"
                })
                .w_full()
                .grow(1.0)
                .min_h(80.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(sessions)
                .scroll_bar(k),
        )
}

pub(super) fn overlays(_s: &Workspace, _k: &Kit, _layers: &mut Vec<El>) {}

pub(crate) fn select(s: &mut Workspace, index: usize) {
    let l = live_mut(s);
    let trace = l.latency.begin("navigate");
    l.latency.track(trace, Some(index), true);
    let group = l
        .app
        .group_path(&l.app.sessions[index].scope.project)
        .to_owned();
    l.app.select(index);
    l.app
        .preferences
        .worktree_expanded
        .entry(group)
        .or_insert(false);
    l.panels.screen = crate::panels::Screen::Conversation;
    l.menu = None;
}

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live(s);
    if l.commands.sessions.is_some() {
        return crate::commands::sessions::key(s, ev, tx);
    }
    if !l.panels.sessions.text.is_empty() && ev.key == Key::Escape {
        live_mut(s).panels.sessions.clear();
        return true;
    }
    false
}

#[cfg(test)]
mod tests;
