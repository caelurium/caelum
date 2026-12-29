use super::{group, live_mut, search_query};
use crate::{live::Live, panels::Screen};
use caelum_core::application::{FeedSession, Scope, SessionScope, Workspace};
use std::{cell::Cell, collections::HashMap, rc::Rc};

/// Hold positions, not session data. Activity, renames, additions and removals
/// still paint while the pointer or arrow keys are traversing the list.
#[derive(Default)]
pub(super) struct Navigation {
    pointer: bool,
    pub(super) preview: Option<usize>,
    keyboard: bool,
    order: HashMap<FeedSession, (usize, group::Temporal)>,
    deferred: Cell<bool>,
}

impl Navigation {
    pub(super) fn reset(&mut self, app: &Workspace, rows: Vec<FeedSession>, now: u64, query: &str) {
        self.deferred.set(false);
        self.order.clear();
        if !self.pointer && !self.keyboard && query.is_empty() {
            return;
        }
        self.order
            .extend(rows.into_iter().enumerate().map(|(i, id)| {
                let time = group::temporal(id.last_activity(app), now);
                (id, (i, time))
            }));
    }

    pub(super) fn time(&self, id: &FeedSession) -> Option<group::Temporal> {
        self.order.get(id).map(|(_, time)| *time)
    }
}

fn update(l: &mut Live) {
    let nav = &mut l.feed.navigation;
    if !search_query(&l.panels).is_empty() {
        // The search field owns navigation until the query changes or closes.
        return;
    }
    if !nav.pointer && !nav.keyboard {
        nav.order.clear();
    } else if nav.order.is_empty() {
        let rows = Feed::for_view(l).rows(&l.app, "", l.panels.archived);
        let now = l.feed.displayed_at();
        l.feed.navigation.reset(&l.app, rows, now, "");
    }
}

pub(super) fn retain_order(list: rune::El) -> rune::El {
    list.on_hover_change(|s: &mut crate::Workspace, inside, tx| {
        let l = live_mut(s);
        l.feed.navigation.pointer = inside;
        update(l);
        // A crossing needs no workspace commit unless the feed actually
        // held back an order or time-group change while the pointer was in it.
        if inside || !l.feed.navigation.deferred.take() {
            tx.live_only();
        }
    })
    .on_focus_within_change(|s: &mut crate::Workspace, inside, _| {
        let l = live_mut(s);
        // A mouse click can also focus a row; don't keep it locked on exit.
        if !inside || !l.feed.navigation.pointer {
            l.feed.navigation.keyboard = inside;
            update(l);
        }
    })
    .on_key_preview(|s: &mut crate::Workspace, ev, _| {
        if matches!(
            ev.key,
            rune::Key::Up | rune::Key::Down | rune::Key::Left | rune::Key::Right
        ) {
            let l = live_mut(s);
            l.feed.navigation.keyboard = true;
            update(l);
        }
        false
    })
}

#[derive(PartialEq, Eq)]
pub(super) enum Feed {
    General,
    Project(Rc<str>),
    Workspace {
        scope: SessionScope,
        project: Option<Rc<str>>,
    },
}

impl Feed {
    pub(super) fn ordered_rows(&self, l: &Live) -> Vec<FeedSession> {
        let mut rows = self.rows(&l.app, search_query(&l.panels), l.panels.archived);
        let nav = &l.feed.navigation;
        let order = &nav.order;
        if order.is_empty() {
            return rows;
        }
        let mut time_changed = false;
        let in_order = rows.iter().enumerate().all(|(i, id)| {
            let Some(&(rank, time)) = order.get(id) else {
                return false;
            };
            if !time_changed && !nav.deferred.get() {
                time_changed =
                    time != group::temporal(id.last_activity(&l.app), l.feed.displayed_at());
            }
            rank == i
        });
        if time_changed || !in_order {
            nav.deferred.set(true);
        }
        if !in_order {
            rows.sort_by_cached_key(|id| order.get(id).map_or(usize::MAX, |(i, _)| *i));
        }
        rows
    }

    pub(super) fn for_view(l: &Live) -> Self {
        l.feed
            .sections
            .feed(&l.app, l.panels.screen, l.sidebar_focus())
    }

    pub(super) fn for_screen(
        app: &Workspace,
        screen: Screen,
        focused: Option<usize>,
        previous: Option<&Rc<str>>,
    ) -> Self {
        let shared = |path: &str| {
            previous
                .filter(|p| p.as_ref() == path)
                .cloned()
                .unwrap_or_else(|| path.into())
        };
        let scope = app.preferences.session_scope;
        if screen == Screen::Home
            && scope == SessionScope::CurrentProject
            && let Some(path) = &app.home.draft.project
        {
            return Self::Project(shared(path));
        }
        if app.projects.is_empty()
            && !app
                .remote
                .saved
                .checkouts
                .values()
                .any(|c| c.ssh_machine_id().is_some())
        {
            return Self::General;
        }
        // A narrow window can hide the last focused split. Scope the list to
        // the conversation actually shown, preserving the split for later.
        let project = if let Some(session) = focused.and_then(|i| app.sessions.get(i)) {
            if session.unbound {
                return Self::General;
            }
            (scope == SessionScope::CurrentProject).then_some(session.scope.project.as_str())
        } else {
            None
        };
        Self::Workspace {
            scope,
            project: app.feed_project(project).map(shared),
        }
    }

    pub(super) fn project(&self) -> Option<&Rc<str>> {
        match self {
            Self::Project(path) => Some(path),
            Self::Workspace { project, .. } => project.as_ref(),
            Self::General => None,
        }
    }

    fn project_override(&self) -> Option<&str> {
        self.project().map(AsRef::as_ref)
    }

    pub(super) fn rows(&self, app: &Workspace, query: &str, archived: bool) -> Vec<FeedSession> {
        match self {
            Self::General => app.general_sidebar_sessions(query, archived),
            _ => app.sidebar_sessions(self.project_override(), query, archived),
        }
    }

    pub(super) fn empty_label(&self) -> &'static str {
        match self {
            Self::General => "No chats yet",
            Self::Project(_)
            | Self::Workspace {
                project: Some(_), ..
            } => "No sessions in this project",
            Self::Workspace { .. } => "No sessions yet",
        }
    }

    pub(super) fn includes_project(&self, app: &Workspace, path: &str) -> bool {
        *self != Self::General && app.feed_includes_project(path, self.project_override())
    }

    pub(super) fn projects<'a>(
        &'a self,
        app: &'a Workspace,
    ) -> impl Iterator<Item = &'a str> + Clone {
        (*self != Self::General)
            .then(|| app.feed_projects(self.project_override()))
            .into_iter()
            .flatten()
    }

    pub(super) fn refresh_pull_requests(&self, app: &mut Workspace) {
        if *self != Self::General {
            app.refresh_feed_pull_requests(self.project_override());
        }
    }

    pub(super) fn can_refresh(&self, app: &Workspace, archived: bool) -> bool {
        match self {
            Self::Workspace { .. } => true,
            Self::Project(path) => app.project_is_open(path),
            Self::General => app
                .sessions
                .iter()
                .any(|s| s.unbound && s.archived() == archived && !s.forgotten()),
        }
    }

    pub(super) fn refresh(&self, app: &mut Workspace, archived: bool) {
        self.refresh_pull_requests(app);
        if matches!(self, Self::Workspace { .. }) {
            app.refresh_project();
            app.discover_open_sessions();
            app.refresh_open_sessions();
            return;
        }
        if let Self::Project(path) = self
            && app.checkout_available(path)
        {
            app.refresh_checkout(path);
        }
        let scopes: Vec<_> = self.projects(app).flat_map(Scope::for_project).collect();
        app.discover_session_lists(scopes);
        let archived_general = archived && *self == Self::General;
        for row in self.rows(app, "", archived_general) {
            if let FeedSession::Local(index) = row {
                let scope = app.sessions[index].scope.clone();
                if archived_general {
                    app.discover_sessions(scope);
                } else {
                    app.refresh_choices_for(scope);
                    app.refresh_session(index);
                }
            }
        }
    }
}
