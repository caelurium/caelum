use super::Live;
use crate::panels::Screen;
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
        self.schedule();
        self.reveal_new_session();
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
        let index = match project {
            Some(project) => {
                if let Some(id) = caelum_core::remote::native::lane(&project) {
                    crate::remote::native::open(
                        self,
                        id,
                        caelum_core::remote::native::SessionIntent::New,
                    );
                    self.sync_tabs();
                    return;
                }
                self.app.project_draft(Scope { project, provider })
            }
            None => {
                let index = self
                    .reusable_general(provider)
                    .unwrap_or_else(|| self.app.new_general_session(provider));
                self.app.select(index);
                index
            }
        };
        self.sync_editors();
        self.drafts[index].focused = true;
        self.menu = None;
        self.attach_menu = None;
        self.panels.screen = Screen::Conversation;
        self.sync_tabs();
    }
}
