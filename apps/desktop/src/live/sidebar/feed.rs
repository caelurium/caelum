use crate::panels::Screen;
use caelum_core::application::{FeedSession, Provider, Scope, SessionScope, Workspace};

#[derive(PartialEq, Eq)]
pub(super) enum Feed {
    General,
    Project(String),
    Workspace {
        scope: SessionScope,
        project: Option<String>,
    },
}

impl Feed {
    pub(super) fn for_screen(app: &Workspace, screen: Screen) -> Self {
        if screen == Screen::Home {
            return match &app.home.draft.project {
                Some(path) => Self::Project(path.clone()),
                None => Self::General,
            };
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
        Self::Workspace {
            scope: app.preferences.session_scope,
            project: app.feed_project(None).map(str::to_owned),
        }
    }

    fn project_override(&self) -> Option<&str> {
        match self {
            Self::Project(path) => Some(path),
            _ => None,
        }
    }

    pub(super) fn rows(&self, app: &Workspace, query: &str, archived: bool) -> Vec<FeedSession> {
        match self {
            Self::General => app.general_sidebar_sessions(query, archived),
            _ => app.sidebar_sessions(self.project_override(), query, archived),
        }
    }

    pub(super) fn empty_label(&self) -> &'static str {
        match self {
            Self::General => "No general chats yet",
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
        let projects: Vec<_> = app
            .projects
            .iter()
            .filter(|p| self.includes_project(app, &p.path))
            .map(|p| p.path.clone())
            .collect();
        for project in projects {
            for &provider in Provider::for_project(Some(&project)) {
                app.discover_sessions(Scope {
                    project: project.clone(),
                    provider,
                });
            }
        }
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
