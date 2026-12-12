use super::Live;
use crate::panels::Screen;
use crate::split::ActivePane;
use caelum_core::application::{Provider, Scope};

impl Live {
    pub(crate) fn sync_tabs(&mut self) {
        let active = self.app.selected_feed_session();
        let allow = matches!(self.panels.screen, Screen::Conversation | Screen::Remote);
        self.tabs.sync(&self.app, active.as_ref(), allow);
        self.panels
            .history
            .retain(|entry| crate::panels::history_is_open(&self.app, entry));
        // Record every displayed active change so plus-created threads and Boat tabs enter
        // history. Back/forward move the cursor before selecting, so this never re-records them.
        if allow
            && let Some(active) =
                active.filter(|entry| crate::panels::history_is_open(&self.app, entry))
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

    pub(super) fn start_draft(
        &mut self,
        project: Option<String>,
        provider: Provider,
        displayed: Option<usize>,
    ) {
        self.schedule();
        if let Some(project) = project.as_deref()
            && !crate::remote::native::supports(project, provider)
        {
            crate::palette::destinations::open(self);
            return;
        }
        self.reveal_new_session();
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
        self.focus_session(index);
        self.sync_tabs();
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
