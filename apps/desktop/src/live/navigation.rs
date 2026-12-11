use super::Live;
use crate::panels::Screen;
use crate::split::{ActivePane, SecondaryPane};
use caelum_core::application::{FeedSession, Provider, Scope};

impl Live {
    pub(crate) fn sync_tabs(&mut self) {
        let active = self.app.selected_feed_session();
        let allow = matches!(self.panels.screen, Screen::Conversation | Screen::Remote);
        self.tabs.sync(&self.app, active.as_ref(), allow);
        if self.panels.history.is_empty()
            && let Some(FeedSession::Local(index)) = active
        {
            self.panels.history.record(index);
        }
        self.panels.history.retain(|index| {
            self.app
                .sessions
                .get(index)
                .is_some_and(|session| !session.forgotten() && !session.archived())
        });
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
        let from_secondary =
            self.split.effective_active(self.window_width.get()) == ActivePane::Secondary;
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
        if from_secondary && self.split.visible_secondary() != Some(&SecondaryPane::Session(index))
        {
            self.split.active = ActivePane::Primary;
        }
        self.menu = None;
        self.attach_menu = None;
        self.panels.screen = Screen::Conversation;
        self.focus();
        self.sync_tabs();
    }
}
