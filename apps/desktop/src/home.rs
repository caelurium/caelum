//! Home owns its native editor and UI state independently of every session.
pub(crate) mod art;
mod attachments;
pub(crate) mod backgrounds;
mod scenes;
mod view;

pub(crate) use attachments::choose_file;
pub(crate) use scenes::scene;
pub use view::view;
pub(crate) use view::wordmark;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
};
use rune::{FileDialogOptions, Image, ScrollPos, TextEdit, Tx};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(crate) struct Background {
    pub id: &'static str,
    pub dark: bool,
    pub image: Image,
}

pub struct State {
    pub editor: TextEdit,
    pub(crate) background: RefCell<Option<Background>>,
    pub(crate) parked_inspector: Option<Screen>,
    position: Rc<Cell<ScrollPos>>,
    mounted: bool,
    destination_hovered: bool,
    destination_entry: u64,
    catalogue: Option<caelum_core::application::Scope>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            editor: TextEdit::new(""),
            background: RefCell::default(),
            parked_inspector: None,
            position: Default::default(),
            mounted: false,
            destination_hovered: false,
            destination_entry: 0,
            catalogue: None,
        }
    }
}

pub fn is_home(s: &Workspace) -> bool {
    s.live
        .as_ref()
        .is_some_and(|l| l.panels.screen == Screen::Home)
}

pub fn workspace(project: Option<String>) -> Workspace {
    let home = project.is_none();
    // The snapshot restores the selected remote session and its machine.
    // Only a local directory needs an explicit project-open request.
    let mut s =
        Workspace::live(project.filter(|p| caelum_core::remote::native::checkout_id(p).is_none()));
    if home {
        open(&mut s);
    }
    s
}

pub fn open(s: &mut Workspace) {
    crate::context::close(s);
    let inspector = s.inspector.is_open() || s.parked_docks().is_some_and(|(i, _)| i.is_open());
    let l = live_mut(s);
    if inspector {
        l.home.parked_inspector = Some(l.panels.inspector);
    }
    l.panels.remember(&mut l.app);
    l.panels.history.leave_conversation();
    l.app.leave_conversation();
    l.panels.screen = Screen::Home;
    l.panels.set_overlay(None);
    l.models = Default::default();
    l.completion = Default::default();
    for draft in &mut l.drafts {
        draft.focused = false;
    }
    l.home.editor.focused = true;
    s.inspector.set_open(false);
}

pub(crate) fn back(s: &mut Workspace, _: &mut Tx) {
    if let Some(session) = live(s).app.selected_feed_session() {
        crate::live::select_history(s, &session);
    } else {
        crate::panels::history_back(s);
    }
    let l = live_mut(s);
    if l.panels.screen == Screen::Conversation
        && let Some(tab) = l.home.parked_inspector.take()
    {
        l.panels.inspector = tab;
        s.inspector.set_open(true);
    }
}

fn destination_picker(s: &mut Workspace) {
    crate::palette::destinations::toggle_projects(s, "home-destination-trigger");
}

pub(crate) fn select_destination(l: &mut Live, path: Option<&str>) {
    if path.is_some_and(|p| !l.app.checkout_available(p)) {
        return;
    }
    if l.app.home.draft.project.as_deref() != path || l.app.home.opening() {
        match path {
            Some(path) => l.app.home_select_project(path.into()),
            None => l.app.home_select_general(),
        }
    }
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.focus();
}

pub fn changed(s: &mut Workspace, _: &mut Tx) {
    crate::latency::edit(live(s));
    let l = live_mut(s);
    l.completion.active = 0;
    l.app.home.draft.text.clone_from(&l.home.editor.text);
    l.app.home.error = None;
}

pub(crate) fn project_draft(l: &mut Live) -> bool {
    if crate::composer::voice::busy(l) {
        return false;
    }
    l.app.home.draft.text.clone_from(&l.home.editor.text);
    let Some(index) = l.app.home_project_draft() else {
        return false;
    };
    show_session(l, index);
    true
}

fn show_session(l: &mut Live, index: usize) {
    l.home.editor.clear();
    l.home.editor.focused = false;
    l.home.position.set(ScrollPos::default());
    l.sync_editors();
    l.panels.screen = Screen::Conversation;
    l.app.conversation_hidden = false;
    l.focus_session(index);
}

pub fn send(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    crate::completion::sync_templates(l);
    if !crate::remote::native::ready(l) || crate::composer::voice::busy(l) {
        return;
    }
    let trace = l.latency.begin("send_home");
    l.app.home.draft.text.clone_from(&l.home.editor.text);
    if !l.app.home_project_available() {
        destination_picker(s);
        return;
    }
    let owner = crate::composer::chrome::Draft::Home(l.app.home.generation());
    if let Some(index) = l.app.send_home() {
        crate::composer::voice::sent(l, owner);
        l.latency.track(trace, Some(index), false);
        show_session(l, index);
        tx.scroll_to_bottom_instant(format!("live-transcript-{index}"));
    }
}

pub fn sync(l: &mut Live, tx: &mut Tx) -> bool {
    // A nested inbox can uncover Home again. A new conversation ends the visit.
    if l.panels.screen == Screen::Conversation {
        l.home.parked_inspector = None;
    }
    let shown = l.panels.screen == Screen::Home;
    let mut changed = false;
    let scope = shown.then(|| l.app.home_scope()).flatten();
    if scope != l.home.catalogue {
        if let Some(scope) = &scope
            && !l.app.choices.contains_key(scope)
        {
            l.app.refresh_choices_for(scope.clone());
        }
        l.home.catalogue = scope;
    }
    let mounted =
        shown && l.panels.placement(l.window_width.get()) != Some(crate::panels::Placement::Page);
    if mounted != l.home.mounted {
        l.home.mounted = mounted;
        if mounted {
            tx.scroll_to_y("home-editor", l.home.position.get().offset[1]);
        } else {
            l.home.editor.focused = false;
        }
        changed = true;
    }
    if !mounted {
        l.home.destination_hovered = false;
        l.home.background.get_mut().take();
    }
    changed
}

pub(crate) fn open_project(s: &mut Workspace, tx: &mut Tx) {
    let l = live(s);
    let generation = l.app.home.generation();
    let overlay = l.panels.overlay();
    let palette = l.panels.palette_id();
    tx.open_folder(
        FileDialogOptions {
            title: "Choose a project for Home".into(),
            ..Default::default()
        },
        move |s: &mut Workspace, result, _| {
            let l = live_mut(s);
            if l.app.home.generation() != generation
                || l.panels.screen != Screen::Home
                || l.panels.overlay() != overlay
                || l.panels.palette_id() != palette
            {
                return;
            }
            match result {
                Ok(Some(path)) => {
                    l.app.home_open_project(path.to_string_lossy().into_owned());
                    l.panels.set_overlay(None);
                    l.focus();
                }
                Ok(None) if overlay.is_none() => l.focus(),
                Ok(None) => {}
                Err(error) => l.app.home.error = Some(error.to_string()),
            }
        },
    );
}
