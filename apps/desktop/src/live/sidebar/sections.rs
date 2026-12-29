use super::{Feed, FeedSession, Panels, Screen, Workspace, live_mut, select_feed};
use crate::live::Live;
use caelum_core::application::Workspace as Application;
use rune::{El, Tx};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
struct Place {
    last: Option<FeedSession>,
    offset: Rc<Cell<f32>>,
}

#[derive(Default)]
pub(super) struct Sections {
    chats: Place,
    projects: Place,
    // Poll and the view resolve the same destination several times per frame.
    project: Option<Rc<str>>,
    showing_chats: bool,
}

impl Sections {
    fn place(&self, chats: bool) -> &Place {
        if chats { &self.chats } else { &self.projects }
    }

    pub(super) fn feed(&self, app: &Application, screen: Screen, focused: Option<usize>) -> Feed {
        if screen != Screen::Conversation && self.showing_chats {
            return Feed::General;
        }
        Feed::for_screen(app, screen, focused, self.project.as_ref())
    }

    pub(super) fn remember(
        &mut self,
        feed: &Feed,
        selected: Option<&FeedSession>,
        panels: &Panels,
        tx: &mut Tx,
    ) -> bool {
        let chats = *feed == Feed::General;
        self.project = feed.project().cloned();
        let switched = self.showing_chats != chats;
        self.showing_chats = chats;
        if panels.screen != Screen::Conversation || panels.archived {
            return false;
        }
        let place = if chats {
            &mut self.chats
        } else {
            &mut self.projects
        };
        let Some(id) = selected else { return false };
        let resume = switched && place.last.as_ref() == Some(id) && !panels.searching_sessions;
        if resume {
            tx.scroll_to_instant("sidebar-scroll", 0., place.offset.get());
        }
        if place.last.as_ref() != Some(id) {
            place.last = Some(id.clone());
        }
        resume
    }

    pub(super) fn track(&self, list: El, chats: bool) -> El {
        let offset = self.place(chats).offset.clone();
        list.chain_scroll_offset(move |pos| offset.set(pos.offset[1]))
    }
}

impl Live {
    pub(crate) fn showing_chats(&self) -> bool {
        Feed::for_view(self) == Feed::General
    }
}

pub(super) fn new_session_default(s: &mut Workspace) {
    s.compact_sidebar.end_peek();
    let l = live_mut(s);
    if l.showing_chats() {
        crate::live::new_general_session(s);
        return;
    }
    let checkout = crate::checkouts::displayed_checkout(l).or_else(|| l.app.active_project.clone());
    let project = checkout.as_deref();
    if l.managed_thread()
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
    l.start_draft(checkout, provider, None);
}

pub(crate) fn open_section(s: &mut Workspace, chats: bool, tx: &mut Tx) {
    let l = live_mut(s);
    l.commands.sessions = None;
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.reveal_new_session();
    // The last tab can be an unsent draft, which the sidebar feed omits.
    let last = l.feed.sections.place(chats).last.as_ref();
    let target = l
        .app
        .dashboard_sessions("", false)
        .into_iter()
        .filter(|row| row.project_group(&l.app).is_none() == chats && row.can_open(&l.app))
        .max_by_key(|row| (Some(row) == last, row.last_activity(&l.app)));
    match target {
        Some(entry) => select_feed(s, &entry),
        None if chats => crate::live::new_general_session(s),
        None => {
            let project = l
                .app
                .active_project
                .as_ref()
                .or_else(|| l.app.projects.first().map(|p| &p.path));
            if let Some(path) = project.cloned() {
                let provider = l.app.project_default_provider(&path);
                l.start_draft(Some(path), provider, None);
            } else {
                crate::live::open_project(s, tx);
            }
        }
    }
    s.compact_sidebar.end_peek();
}
