//! Caret-aware command, skill, file and PR completion.
mod commands;
mod menu;
mod owner;
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::{Completion, CompletionKind};
use menu::Section;
use owner::EditorOwner;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col};
use rune_kit::{Kit, Placement, popover};

#[derive(Default)]
pub struct Menu {
    pub active: usize,
    phase: Phase,
    skill_scope: Option<caelum_core::application::Scope>,
    owner: Option<EditorOwner>,
}

#[derive(Default)]
enum Phase {
    #[default]
    Available,
    Applying {
        request: u64,
        capture: Capture,
    },
    Dismissed(Capture),
}

struct Capture {
    owner: EditorOwner,
    text: String,
    anchor: usize,
    focus: usize,
}

impl Capture {
    fn new(owner: EditorOwner, editor: &TextEdit) -> Self {
        Self {
            owner,
            text: editor.text.clone(),
            anchor: editor.anchor,
            focus: editor.focus,
        }
    }

    fn matches(&self, l: &crate::live::Live) -> bool {
        Some(&self.owner) == EditorOwner::current(l).as_ref()
            && self.owner.editor(l).is_some_and(|editor| {
                editor.focused
                    && editor.preedit().is_none()
                    && self.text == editor.text
                    && self.anchor == editor.anchor
                    && self.focus == editor.focus
            })
    }
}

pub fn sync(l: &mut crate::live::Live) {
    sync_templates(l);
    let owner = EditorOwner::current(l);
    if owner.as_ref() != l.completion.owner.as_ref() {
        if let Some(previous) = l.completion.owner.as_ref().and_then(EditorOwner::index)
            && let Some(session) = l.app.sessions.get_mut(previous)
        {
            session.completion_generation += 1;
        }
        l.completion.owner = owner;
    }
    let skill_scope = EditorOwner::current(l).and_then(|owner| {
        let editor = owner.editor(l)?;
        (editor.focused
            && caelum_core::application::skill_mentions(&editor.text)
                .next()
                .is_some())
        .then(|| owner.skill_scope(l))
        .flatten()
    });
    if skill_scope != l.completion.skill_scope {
        if let Some(scope) = &skill_scope {
            l.app.load_skills(scope.clone());
        }
        l.completion.skill_scope = skill_scope;
    }
    if let Phase::Applying { request, capture } = &l.completion.phase {
        if !l.app.mention_pending(*request) {
            l.completion.phase = Phase::Available;
        } else if !capture.matches(l) || l.base_obscured() || l.models.is_open() {
            cancel(l);
        }
    }
}

pub(crate) fn sync_templates(l: &mut crate::live::Live) {
    let target = EditorOwner::current(l)
        .filter(|owner| {
            owner.editor(l).is_some_and(|e| {
                let text = e.text.trim_start();
                text.starts_with('/') && !text.starts_with("//")
            })
        })
        .and_then(|owner| owner.target(l));
    l.app
        .show_templates(crate::composer::chrome::template_target(l).or(target));
}

pub fn cancel(l: &mut crate::live::Live) {
    if let Phase::Applying { capture, .. } = std::mem::take(&mut l.completion.phase)
        && let Some(i) = capture.owner.index()
    {
        l.app.cancel_mentions(i);
    }
}

#[derive(Clone)]
struct Choice {
    title: String,
    detail: String,
    value: String,
    project: String,
    section: Section,
    hint: String,
}

pub fn editor(s: &Workspace) -> Option<&TextEdit> {
    let l = live(s);
    EditorOwner::current(l)?.editor(l)
}

pub(crate) fn file_query(l: &crate::live::Live) -> Option<(String, String)> {
    let owner = EditorOwner::current(l)?;
    let index = owner.index()?;
    let editor = owner.editor(l)?;
    if !editor.focused || editor.preedit().is_some() || l.base_obscured() || l.models.is_open() {
        return None;
    }
    let token = Completion::at(&editor.text, editor.anchor, editor.focus)?;
    if token.kind != CompletionKind::File {
        return None;
    }
    Some((
        l.app.sessions.get(index)?.scope.project.clone(),
        token.query,
    ))
}

pub fn token(s: &Workspace) -> Option<Completion> {
    let l = live(s);
    let owner = EditorOwner::current(l)?;
    let editor = owner.editor(l)?;
    if !editor.focused || editor.preedit().is_some() || l.base_obscured() || l.models.is_open() {
        return None;
    }
    if matches!(&l.completion.phase, Phase::Dismissed(capture) if capture.matches(l)) {
        return None;
    }
    Completion::at(&editor.text, editor.anchor, editor.focus).filter(|t| match t.kind {
        CompletionKind::Skill => {
            !editor.text.trim_start().starts_with('/') && owner.skill_scope(l).is_some()
        }
        CompletionKind::Command => owner.index().is_some() || owner.target(l).is_some(),
        _ => owner.index().is_some(),
    })
}

fn choices(s: &Workspace, token: &Completion) -> Vec<Choice> {
    let l = live(s);
    let Some(owner) = EditorOwner::current(l) else {
        return Vec::new();
    };
    let query = token.query.to_lowercase();
    if token.kind == CompletionKind::Command {
        return commands::choices(l, &owner, &query);
    }
    if token.kind == CompletionKind::Skill {
        let Some(scope) = owner.skill_scope(l) else {
            return Vec::new();
        };
        let mut items: Vec<_> = l
            .app
            .skills
            .get(&scope)
            .and_then(|r| r.as_ref().ok())
            .into_iter()
            .flatten()
            .filter(|s| {
                s.id.to_lowercase().contains(&query) || s.name.to_lowercase().contains(&query)
            })
            .map(|s| Choice {
                title: format!("${}", s.id),
                detail: s.description.clone(),
                value: s.id.clone(),
                project: scope.project.clone(),
                section: Section::Skills,
                hint: "Insert".into(),
            })
            .collect();
        items.sort_by(|a, b| {
            (a.value != token.query, &a.value).cmp(&(b.value != token.query, &b.value))
        });
        return items;
    }
    let Some(index) = owner.index() else {
        return Vec::new();
    };
    let session = &l.app.sessions[index];
    let project = session.scope.project.clone();
    match token.kind {
        CompletionKind::Command | CompletionKind::Skill => unreachable!(),
        CompletionKind::File => l
            .app
            .services
            .checkouts
            .get(&project)
            .filter(|c| c.completion_query == token.query)
            .and_then(|c| c.completions.as_ref())
            .map(|r| {
                r.matches
                    .iter()
                    .map(|hit| Choice {
                        title: hit.path.clone(),
                        detail: "Attach file snapshot".into(),
                        value: hit.path.clone(),
                        project: project.clone(),
                        section: Section::Files,
                        hint: "Attach".into(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        CompletionKind::PullRequest => {
            let mut seen = std::collections::HashSet::new();
            let mut matches: Vec<_> = l
                .app
                .services
                .checkouts
                .iter()
                .filter(|(p, _)| l.app.group_path(p) == l.app.group_path(&project))
                .flat_map(|(p, c)| c.pull_requests.iter().map(move |pr| (p, pr)))
                .filter(|(_, pr)| {
                    format!("{} {}", pr.number, pr.title)
                        .to_lowercase()
                        .contains(&query)
                        && seen.insert(pr.url.clone())
                })
                .collect();
            matches.sort_by_key(|(_, pr)| std::cmp::Reverse(pr.number));
            matches
                .into_iter()
                .map(|(p, pr)| Choice {
                    title: format!("#{}", pr.number),
                    detail: pr.title.clone(),
                    value: pr.url.clone(),
                    project: p.clone(),
                    section: Section::PullRequests,
                    hint: "Attach".into(),
                })
                .collect()
        }
    }
}

pub fn changed(s: &mut Workspace, _: &mut Tx) {
    crate::latency::edit(live(s));
    let l = live_mut(s);
    l.completion.active = 0;
    if matches!(l.completion.phase, Phase::Dismissed(_)) {
        l.completion.phase = Phase::Available;
    }
    if let Some(index) = crate::split::composer_target(l) {
        l.app.sessions[index].completion_generation += 1;
        if l.commands.side_owner == Some(index) {
            l.app.sessions[index]
                .side_draft
                .clone_from(&l.commands.side_editor.text);
        } else {
            if !l.drafts[index].text.starts_with('/') {
                l.commands.previous_drafts[index].clone_from(&l.drafts[index]);
            }
            l.app.sessions[index].sync_draft_text(&l.drafts[index].text);
        }
    }
}

fn dismiss(s: &mut Workspace) {
    let l = live_mut(s);
    if let Some(owner) = EditorOwner::current(l) {
        let Some(editor) = owner.editor(l) else {
            return;
        };
        let index = owner.index();
        let capture = Capture::new(owner, editor);
        if let Some(i) = index {
            l.app.cancel_mentions(i);
        }
        l.completion.phase = Phase::Dismissed(capture);
    }
}

fn choose(s: &mut Workspace, choice: Choice, token: Completion, execute: bool, tx: &mut Tx) {
    if live(s).base_obscured()
        || editor(s).is_none_or(|editor| {
            editor.preedit().is_some()
                || Completion::at(&editor.text, editor.anchor, editor.focus).as_ref()
                    != Some(&token)
        })
    {
        return;
    }
    let Some(owner) = EditorOwner::current(live(s)) else {
        return;
    };
    if owner
        .index()
        .is_some_and(|i| live(s).app.sessions[i].attaching > 0)
    {
        return;
    }
    if matches!(token.kind, CompletionKind::Command | CompletionKind::Skill) {
        let l = live_mut(s);
        if token.kind == CompletionKind::Skill
            && owner
                .skill_scope(l)
                .is_none_or(|s| s.project != choice.project)
        {
            return;
        }
        let (text, caret) = token.replace(&owner.editor(l).unwrap().text, &choice.title);
        owner.replace(l, text, caret);
        dismiss(s);
        if execute && token.kind == CompletionKind::Command {
            if let EditorOwner::Boat { thread, .. } = owner {
                crate::remote::send_draft(s, tx, &thread);
            } else {
                s.send(tx);
            }
        }
    } else {
        let Some(index) = owner.index() else { return };
        let replacement = if token.kind == CompletionKind::File {
            format!("@{}", choice.value)
        } else {
            choice.title
        };
        let l = live_mut(s);
        let (capture, request) = if l.commands.side_owner == Some(index) {
            l.commands.side_editor.focused = true;
            let editor = &l.commands.side_editor;
            let capture = Capture::new(EditorOwner::SideQuestion(index), editor);
            l.app.sessions[index]
                .side_draft
                .clone_from(&l.commands.side_editor.text);
            let request = l.app.complete_side_mention(
                index,
                token,
                choice.value,
                choice.project,
                replacement,
            );
            (capture, request)
        } else {
            l.drafts[index].focused = true;
            let editor = &l.drafts[index];
            let capture = Capture::new(EditorOwner::Composer(index), editor);
            l.app.sessions[index]
                .draft
                .clone_from(&l.drafts[index].text);
            let request =
                l.app
                    .complete_mention(index, token, choice.value, choice.project, replacement);
            (capture, request)
        };
        if let Some(request) = request {
            l.completion.phase = Phase::Applying { request, capture };
        }
    }
}

pub fn on_key(s: &mut Workspace, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.live.is_none() {
        return false;
    }
    if event.key == Key::Tab
        && event.mods.shift
        && !event.mods.cmd
        && !event.mods.ctrl
        && !event.mods.alt
        && editor(s).is_none_or(|e| e.preedit().is_none())
        && crate::models::cycle_agent(s)
    {
        return true;
    }
    if event.mods.shift
        || event.mods.cmd
        || event.mods.ctrl
        || event.mods.alt
        || !matches!(
            event.key,
            Key::Escape | Key::Up | Key::Down | Key::Enter | Key::Tab
        )
    {
        return false;
    }
    let Some(editor) = editor(s) else {
        return false;
    };
    if !editor.focused || editor.preedit().is_some() || live(s).base_obscured() {
        return false;
    }
    if let Some(token) = token(s) {
        if event.key == Key::Escape {
            dismiss(s);
            return true;
        }
        let items = choices(s, &token);
        let selected = live(s).completion.active.min(items.len().saturating_sub(1));
        match event.key {
            Key::Down => {
                live_mut(s).completion.active = (selected + 1).min(items.len().saturating_sub(1));
                tx.scroll_into_view(format!("completion-{}", live(s).completion.active));
                return true;
            }
            Key::Up => {
                live_mut(s).completion.active = selected.saturating_sub(1);
                tx.scroll_into_view(format!("completion-{}", live(s).completion.active));
                return true;
            }
            Key::Enter | Key::Tab => {
                if let Some(choice) = items.get(selected) {
                    choose(s, choice.clone(), token, event.key == Key::Enter, tx);
                    return true;
                }
                return !matches!(token.kind, CompletionKind::Command | CompletionKind::Skill);
            }
            _ => {}
        }
    }
    let Some(EditorOwner::Composer(index)) = EditorOwner::current(live(s)) else {
        return false;
    };
    if event.key == Key::Up && live(s).drafts[index].text.is_empty() {
        let last = live(s).app.sessions[index]
            .conversation
            .entries
            .iter()
            .rev()
            .find(|e| e.kind() == caelum_core::application::EntryKind::User)
            .map(|e| {
                caelum_core::application::split_context(&e.text)
                    .0
                    .to_owned()
            });
        if let Some(text) = last {
            let draft = &mut live_mut(s).drafts[index];
            draft.replace_text(caelum_core::application::presentation::visible_text(&text));
            draft.set_caret(draft.text.len());
            return true;
        }
    }
    false
}

pub fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let Some(token) = token(s) else {
        return;
    };
    let anchor = if crate::home::is_home(s) {
        "home-editor"
    } else {
        "composer-editor"
    };
    let Some([_, _, width, _]) = rune::memo::window_layout(anchor) else {
        return;
    };

    layers.push(popover::anchored(
        k,
        popover::raised(k, menu::panel(s, k, token).w(width), ui::POPUP_RADIUS),
        anchor,
        Placement::TopStart,
        ui::POPUP_OFFSET,
    ));
}

pub fn view(s: &Workspace, k: &Kit) -> El {
    let Some(token) = token(s) else {
        return col();
    };
    menu::panel(s, k, token)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .radius(ui::POPUP_RADIUS)
}
