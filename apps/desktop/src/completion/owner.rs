use crate::{composer::chrome::Draft, live::Live};
use caelum_core::templates::Target;
use rune::TextEdit;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum EditorOwner {
    Composer(usize),
    SideQuestion(usize),
    Home(Option<String>),
    Boat { id: String, thread: String },
}

impl EditorOwner {
    pub(super) fn index(&self) -> Option<usize> {
        match self {
            Self::Composer(i) | Self::SideQuestion(i) => Some(*i),
            _ => None,
        }
    }

    pub(super) fn current(l: &Live) -> Option<Self> {
        match Draft::current(l)? {
            Draft::Home(_) => Some(Self::Home(l.app.home.draft.project.clone())),
            Draft::Boat(id, thread) => {
                let c = l.app.remote.saved.checkouts.get(&id)?;
                if !l.app.can_open_vm_session(&id) || !c.thread.can_prompt_provider() {
                    return None;
                }
                Some(Self::Boat { id, thread })
            }
            Draft::Session(i) => {
                if !l.app.sessions[i].scope.provider_available() {
                    return None;
                }
                Some(if l.commands.side_editors.contains_key(&i) {
                    Self::SideQuestion(i)
                } else {
                    Self::Composer(i)
                })
            }
        }
    }
    pub(super) fn target(&self, l: &Live) -> Option<Target> {
        match self {
            Self::Composer(i) => Some(Target::Checkout(l.app.sessions[*i].scope.project.clone())),
            Self::Home(Some(p)) => Some(Target::Checkout(p.clone())),
            Self::Boat { id, .. } => Some(Target::Boat(id.clone())),
            _ => None,
        }
    }
    pub(super) fn skill_scope(&self, l: &Live) -> Option<caelum_core::application::Scope> {
        let scope = match self {
            Self::Composer(i) => l.app.sessions[*i].scope.clone(),
            Self::Home(_) => l.app.home_scope()?,
            _ => return None,
        };
        scope.provider.supports_skills().then_some(scope)
    }
    pub(super) fn editor<'a>(&self, l: &'a Live) -> Option<&'a TextEdit> {
        match self {
            Self::Composer(i) => l.drafts.get(*i),
            Self::SideQuestion(i) => l.commands.side_editors.get(i),
            Self::Home(_) => Some(&l.home.editor),
            Self::Boat { thread, .. } => Some(&l.composer.threads.get(thread)?.text),
        }
    }
    pub(super) fn replace(&self, l: &mut Live, text: String, caret: usize) {
        if Self::current(l).as_ref() != Some(self) {
            return;
        }
        let editor = match self {
            Self::Composer(i) => &mut l.drafts[*i],
            Self::Home(_) => {
                l.app.home.draft.text.clone_from(&text);
                &mut l.home.editor
            }
            Self::Boat { thread, .. } => {
                let Some(e) = l.composer.threads.get_mut(thread) else {
                    return;
                };
                &mut e.text
            }
            Self::SideQuestion(_) => return,
        };
        editor.replace_text(text);
        editor.set_caret(caret);
        editor.focused = true;
        if let Self::Boat { thread, .. } = self {
            crate::remote::draft_changed(l, thread);
        }
    }
}
