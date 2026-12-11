//! Context-aware starters for empty composers.
//!
//! Suggestions mirror evidence already loaded for the exact checkout. They fill
//! and focus the draft so the user can edit before sending.

use caelum_core::application::Workspace as Application;
use rune::{El, row};
use rune_kit::Kit;

use crate::{Workspace, live::live_mut, ui};

const MAX_ACTIONS: usize = 3;

struct Starter {
    label: String,
    prompt: String,
}

#[derive(Clone, Copy)]
enum Target {
    Home,
    Session(usize),
}

pub(crate) fn home(s: &Workspace, k: &Kit) -> Option<El> {
    let l = crate::live::live(s);
    let project = l.app.home.draft.project.as_deref()?;
    if l.app.home.opening()
        || l.app.home.attaching > 0
        || !l.home.editor.text.trim().is_empty()
        || !l.app.home.draft.text.trim().is_empty()
        || !l.app.home.draft.attachments.is_empty()
        || !l.app.home_project_available()
    {
        return None;
    }
    view(&l.app, project, k, Target::Home)
}

pub(crate) fn session(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = crate::live::live(s);
    let session = l.app.sessions.get(index)?;
    let draft = l.drafts.get(index)?;
    if !session.scope.provider_available()
        || session.loading()
        || session.working()
        || session.stopping()
        || !session.conversation.entries.is_empty()
        || !draft.text.trim().is_empty()
        || !session.draft.trim().is_empty()
        || !session.attachments.is_empty()
        || session.attaching > 0
    {
        return None;
    }
    view(&l.app, &session.scope.project, k, Target::Session(index))
}

fn view(app: &Application, project: &str, k: &Kit, target: Target) -> Option<El> {
    let starters = suggestions(app, project);
    if starters.is_empty() {
        return None;
    }
    let prefix = match target {
        Target::Home => "home".to_owned(),
        Target::Session(index) => format!("live-{index}"),
    };
    let mut actions = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(6.0)
        .justify_center();
    for (position, starter) in starters.into_iter().enumerate() {
        let prompt = starter.prompt;
        let action = ui::Button::new(starter.label)
            .on_press(move |s: &mut Workspace| fill(s, target, &prompt))
            .build(k)
            .key(format!("{prefix}-starter-{position}"))
            .h(28.0)
            .px(10.0);
        actions = actions.child(match target {
            Target::Home => action.fill(k.c.layer_01).border(1., k.c.border_base),
            Target::Session(_) => action,
        });
    }
    Some(actions)
}

fn suggestions(app: &Application, project: &str) -> Vec<Starter> {
    if !app.checkout_available(project) {
        return Vec::new();
    }
    let Some(checkout) = app.services.checkouts.get(project) else {
        return Vec::new();
    };
    let Some(git) = checkout
        .git
        .as_ref()
        .filter(|git| git.project_path == project)
    else {
        return Vec::new();
    };
    let mut starters = Vec::new();
    if let Some(pr) = app
        .checkout_requested_changes(project)
        .filter(|pr| !pr.is_draft)
    {
        starters.push(Starter {
            label: format!("Address PR #{} feedback", pr.number),
            prompt: format!(
                "Address the requested changes on PR #{} (“{}”). Start with the open review threads, then make the edits.",
                pr.number, pr.title
            ),
        });
    }
    if !git.changes.is_empty() {
        starters.push(Starter {
            label: "Review uncommitted changes".into(),
            prompt: "Review the uncommitted changes in this checkout. Summarize what changed, then flag risks and missing tests.".into(),
        });
    }
    starters.truncate(MAX_ACTIONS);
    starters
}

fn fill(s: &mut Workspace, target: Target, prompt: &str) {
    let l = live_mut(s);
    match target {
        Target::Home => {
            if l.panels.screen != crate::panels::Screen::Home {
                return;
            }
            l.app.home.draft.text = prompt.to_owned();
            l.app.home.error = None;
            l.home.editor.replace_text(prompt);
            l.home.editor.set_caret(prompt.len());
            l.home.editor.focused = true;
        }
        Target::Session(index) => {
            if l.panels.screen != crate::panels::Screen::Conversation {
                return;
            }
            let Some(draft) = l.drafts.get_mut(index) else {
                return;
            };
            draft.replace_text(prompt);
            draft.set_caret(prompt.len());
            draft.focused = true;
            if let Some(previous) = l.commands.previous_drafts.get_mut(index) {
                previous.replace_text(prompt);
            }
            if let Some(session) = l.app.sessions.get_mut(index) {
                session.sync_draft_text(prompt);
            }
        }
    }
}
