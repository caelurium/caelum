use super::Live;
use crate::panels::Screen;
use crate::split::ActivePane;
use caelum_core::application::{FeedSession, Provider, Scope};

pub(crate) fn select_feed(s: &mut crate::Workspace, entry: &FeedSession) {
    match entry {
        FeedSession::Local(index) => super::select_session(s, *index),
        FeedSession::Vm(link) => {
            crate::remote::open_session_row(s, link);
            s.finish_sidebar_navigation();
        }
    }
}

impl Live {
    pub(crate) fn focused_session(&self) -> Option<FeedSession> {
        crate::split::composer_target(self)
            .map(FeedSession::Local)
            .or_else(|| {
                (self.panels.screen == Screen::Conversation)
                    .then(|| self.app.selected_feed_session())
                    .flatten()
            })
    }

    pub(crate) fn managed_thread(&self) -> bool {
        self.managed_primary() && crate::split::composer_target(self).is_none()
    }

    pub(crate) fn managed_primary(&self) -> bool {
        self.panels.screen == Screen::Conversation
            && self.app.selected.is_none()
            && self.app.remote.saved.selected.is_some()
    }

    pub(crate) fn sync_tabs(&mut self) {
        // Home can have a restored conversation behind it. Its own destination
        // determines both the tab strip and the target of New thread.
        let conversation = self.panels.screen == Screen::Conversation;
        let active = conversation.then(|| self.app.selected_tab()).flatten();
        let chats = match &active {
            Some(FeedSession::Local(i)) => self.app.sessions[*i].unbound,
            Some(FeedSession::Vm(_)) => false,
            None if self.panels.screen == Screen::Home => self.app.home.draft.project.is_none(),
            None => self.showing_chats(),
        };
        self.tabs.sync(&mut self.app, active.as_ref(), chats);
        self.panels
            .history
            .retain(|entry| crate::panels::history_is_open(&self.app, entry));
        // Back/forward visits the actual transcript, even within a parent tab.
        if conversation
            && let Some(active) = self.app.selected_feed_session()
            && crate::panels::history_is_open(&self.app, &active)
        {
            self.panels.history.record(active);
        }
    }

    pub fn new_session(&mut self) {
        let target = crate::split::composer_target(self);
        let displayed = (self.panels.screen == Screen::Conversation)
            .then_some(target)
            .flatten();
        let (project, provider) = if self.panels.screen == Screen::Home {
            (
                self.app.home.draft.project.clone(),
                self.app.home_provider(),
            )
        } else if let Some(session) = target.and_then(|i| self.app.sessions.get(i))
            && !session.archived()
            && !session.forgotten()
        {
            (
                (!session.unbound).then(|| session.scope.project.clone()),
                session.scope.provider,
            )
        } else {
            let project = crate::checkouts::navigation_path(self);
            let provider = project.map_or(self.app.preferences.default_provider, |p| {
                self.app.project_default_provider(p)
            });
            (project.map(str::to_owned), provider)
        };
        self.start_draft(project, provider, displayed);
    }

    pub(super) fn prepare_draft(&mut self, project: Option<&str>, provider: Provider) -> bool {
        // Restore needs an empty session list to install the saved session indices.
        if !self.app.restored() {
            return false;
        }
        self.schedule();
        if let Some(project) = project
            && !crate::remote::native::supports(project, provider)
        {
            crate::palette::destinations::open(self);
            return false;
        }
        self.reveal_new_session();
        true
    }

    pub(super) fn start_draft(
        &mut self,
        project: Option<String>,
        provider: Provider,
        displayed: Option<usize>,
    ) {
        if !self.prepare_draft(project.as_deref(), provider) {
            return;
        }
        let index = match project {
            Some(ref project) if let Some(id) = caelum_core::remote::native::lane(project) => {
                let Some(index) = crate::remote::native::open_for_thread(
                    self,
                    id,
                    caelum_core::remote::native::SessionIntent::New,
                    Some(provider),
                    displayed,
                ) else {
                    return;
                };
                index
            }
            Some(project) => self.app.new_thread(Scope { project, provider }, displayed),
            None => self.app.new_general_thread(provider, displayed),
        };
        self.sync_editors();
        self.attach_menu = None;
        self.panels.screen = Screen::Conversation;
        if self.app.selected != Some(index) {
            crate::split::choose_session(self, index);
        } else {
            self.focus_session(index);
        }
        self.sync_tabs();
    }

    pub(crate) fn retarget_draft(&mut self, index: usize, path: &str) -> bool {
        if !self.app.sessions[index].composer_draft() {
            return false;
        }
        match self.app.retarget_session(index, path) {
            Ok(true) => {
                self.app.refresh_project();
                self.app.refresh_files();
            }
            Ok(false) => return false,
            Err(error) => self.app.sessions[index].error = Some(error.into()),
        }
        self.focus_session(index);
        true
    }

    pub(crate) fn focus_session(&mut self, index: usize) {
        if crate::split::composer_target(self) != Some(index) {
            self.split.active = ActivePane::Primary;
        }
        self.focus();
    }

    pub(crate) fn composer_key(&self, index: usize) -> String {
        if !self.commands.side_editors.contains_key(&index) {
            format!("live-draft-{index}")
        } else if self.app.sessions[index].side_exchange().is_some() {
            "side-question".into()
        } else {
            "side-question-input".into()
        }
    }
}
