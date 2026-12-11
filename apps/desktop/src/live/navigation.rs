use super::Live;
use crate::panels::Screen;
use crate::split::{ActivePane, SecondaryPane};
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

    fn reusable_general(&self, provider: Provider) -> Option<usize> {
        self.app.sessions.iter().rposition(|session| {
            session.unbound
                && session.scope.provider == provider
                && !session.archived()
                && !session.forgotten()
                && !session.working()
                && session.remote_id.is_none()
                && session.conversation.entries.is_empty()
                && session.draft.trim().is_empty()
                && session.attachments.is_empty()
                && session.queue.is_empty()
                && session.inbox.items.is_empty()
                && session.title == "New session"
        })
    }

    pub fn new_session(&mut self) {
        let (project, provider) = if self.panels.screen == Screen::Home {
            (
                self.app.home.draft.project.clone(),
                self.app.home_provider(),
            )
        } else if let Some(session) =
            crate::split::composer_target(self).and_then(|i| self.app.sessions.get(i))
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
        self.start_draft(project, provider);
    }

    pub(super) fn start_draft(&mut self, project: Option<String>, provider: Provider) {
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
                if !crate::remote::native::open_for(
                    self,
                    id,
                    caelum_core::remote::native::SessionIntent::New,
                    Some(provider),
                ) {
                    return;
                }
                let Some(index) = self.app.selected else {
                    return;
                };
                index
            }
            Some(project) => self
                .app
                .new_thread(Scope { project, provider }, self.app.selected),
            None => {
                let index = self
                    .reusable_general(provider)
                    .unwrap_or_else(|| self.app.new_general_session(provider));
                self.app.select(index);
                index
            }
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
