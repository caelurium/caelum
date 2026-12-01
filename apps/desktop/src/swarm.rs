//! OpenCode swarm launch, supervision and worker navigation.
mod board;
mod form;
mod handoffs;
mod inspect;
mod pool;
mod review;
pub(crate) use pool::catalogue;
mod scene;

pub(crate) use board::summary;
pub(crate) use scene::scene;

use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{
    application::{
        Provider,
        swarm::{Model, Setup},
    },
    remote::{Lifetime, Size},
};
use rune::{El, Icon, Key, KeyEvent, TextEdit, TextStyle, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, diff::DiffState};
use std::{cell::RefCell, collections::BTreeSet};

pub(super) static MARK: Icon = Icon {
    name: "swarm",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"><path d="m12 3 4 2.4v4.7L12 12.5l-4-2.4V5.4zM6.7 11.6l4 2.4v4.7l-4 2.4-4-2.4V14zM17.3 11.6l4 2.4v4.7l-4 2.4-4-2.4V14z"/></g>"#,
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Workers,
    Activity,
    Handoffs,
    Changes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelTarget {
    Default,
    Explorers,
    Writers,
    Selected,
}
impl ModelTarget {
    pub(crate) fn anchor(self) -> &'static str {
        match self {
            Self::Default => "swarm-model-default",
            Self::Explorers => "swarm-model-explorers",
            Self::Writers => "swarm-model-writers",
            Self::Selected => "swarm-model-selected",
        }
    }
}

pub struct State {
    owner: Option<usize>,
    creating: bool,
    goal: TextEdit,
    count: TextEdit,
    writers: TextEdit,
    setup: Setup,
    advanced: bool,
    error: Option<String>,
    tab: Tab,
    filter: Option<board::Group>,
    search: TextEdit,
    selection: BTreeSet<usize>,
    inspecting: Option<usize>,
    visible_turns: RefCell<BTreeSet<usize>>,
    diff: DiffState,
    diff_loaded: bool,
    review_runner: Option<String>,
    provision_count: Option<usize>,
    provision_size: Size,
    provision_lifetime: Lifetime,
    provisioning_ids: BTreeSet<String>,
}
impl Default for State {
    fn default() -> Self {
        let setup = Setup::default();
        Self {
            owner: None,
            creating: true,
            goal: TextEdit::new(""),
            count: TextEdit::new(setup.workers.to_string()),
            writers: TextEdit::new(setup.writers.to_string()),
            setup,
            advanced: false,
            error: None,
            tab: Tab::Workers,
            filter: None,
            search: TextEdit::new(""),
            selection: BTreeSet::new(),
            inspecting: None,
            visible_turns: RefCell::default(),
            diff: DiffState::default(),
            diff_loaded: false,
            review_runner: None,
            provision_count: None,
            provision_size: Size::default(),
            provision_lifetime: Lifetime::default(),
            provisioning_ids: BTreeSet::new(),
        }
    }
}

impl State {
    pub(super) fn balance_setup(&mut self) {
        if let (Ok(workers), Ok(writers)) = (
            self.count.text.trim().parse(),
            self.writers.text.trim().parse(),
        ) {
            self.setup.workers = workers;
            self.setup.writers = writers;
            self.setup.balance_pool();
        }
    }
    pub(crate) fn accepts_model(&self, owner: usize, target: ModelTarget) -> bool {
        self.owner == Some(owner)
            && match target {
                ModelTarget::Selected => !self.creating && !self.selection.is_empty(),
                _ => self.creating,
            }
    }

    pub(crate) fn shows_turn(&self, child: usize) -> bool {
        self.tab == Tab::Workers && self.visible_turns.borrow().contains(&child)
    }

    pub(crate) fn model(&self, target: ModelTarget) -> Option<&String> {
        match target {
            ModelTarget::Default => &self.setup.default_model,
            ModelTarget::Explorers => &self.setup.explorer_model,
            ModelTarget::Writers => &self.setup.writer_model,
            ModelTarget::Selected => return None,
        }
        .id
        .as_ref()
    }
}

pub(crate) fn set_model(
    l: &mut crate::live::Live,
    owner: usize,
    target: ModelTarget,
    model: Model,
) {
    match target {
        ModelTarget::Default => l.swarm.setup.default_model = model,
        ModelTarget::Explorers => l.swarm.setup.explorer_model = model,
        ModelTarget::Writers => l.swarm.setup.writer_model = model,
        ModelTarget::Selected => {
            for &slot in &l.swarm.selection {
                if let Some(i) = l.app.swarm_child(owner, slot) {
                    let selected = if model.id.is_some() {
                        model.clone()
                    } else {
                        l.app.sessions[owner].swarm.run.as_ref().unwrap().workers[slot]
                            .model
                            .clone()
                    };
                    l.app.sessions[i].options.model = selected.id;
                    l.app.sessions[i].options.effort = selected.effort;
                    l.app.options_changed(i);
                }
            }
        }
    }
}

pub fn visible(s: &Workspace) -> bool {
    s.live
        .as_ref()
        .is_some_and(|l| l.panels.screen == Screen::Swarm)
}

pub(crate) fn can_launch_any(s: &Workspace) -> bool {
    let l = live(s);
    let project = l
        .app
        .selected
        .and_then(|i| l.app.sessions.get(i))
        .filter(|sess| !sess.unbound)
        .map(|sess| sess.scope.project.clone())
        .or_else(|| l.app.active_project.clone())
        .or_else(|| l.app.projects.first().map(|p| p.path.clone()));
    project.is_some_and(|project| {
        caelum_core::application::Scope {
            project,
            provider: Provider::OpenCode,
        }
        .provider_available()
    })
}

pub(crate) fn launch_for(s: &mut Workspace, project: Option<String>, prefill_goal: Option<String>) {
    let lead = {
        let l = live_mut(s);
        let project = project
            .or_else(|| {
                l.app
                    .selected
                    .and_then(|i| l.app.sessions.get(i))
                    .filter(|sess| !sess.unbound)
                    .map(|sess| sess.scope.project.clone())
            })
            .or_else(|| l.app.active_project.clone())
            .or_else(|| l.app.projects.first().map(|p| p.path.clone()));
        let Some(project) = project else {
            return;
        };
        let scope = caelum_core::application::Scope {
            project: project.clone(),
            provider: Provider::OpenCode,
        };
        if !scope.provider_available() {
            return;
        }
        if let Some(i) = l.app.selected.filter(|&i| {
            let sess = &l.app.sessions[i];
            !sess.unbound
                && sess.scope.provider == Provider::OpenCode
                && sess.scope.project == project
                && sess.swarm.run.is_none()
                && l.app.can_start_swarm(i)
        }) {
            i
        } else {
            let next = l.app.new_session(scope);
            l.sync_editors();
            next
        }
    };
    open(s, lead);
    if let Some(goal) = prefill_goal.filter(|g| !g.trim().is_empty()) {
        live_mut(s).swarm.goal.replace_text(&goal);
    }
}

pub fn trigger(s: &Workspace, i: usize, k: &Kit) -> Option<El> {
    let l = live(s);
    let session = l.app.sessions.get(i)?;
    if session.unbound {
        return None;
    }
    let parent = l.app.swarm_lead(i).map(|(p, _)| p);
    let opencode_available = caelum_core::application::Scope {
        project: session.scope.project.clone(),
        provider: Provider::OpenCode,
    }
    .provider_available();
    if parent.is_none() && session.swarm.run.is_none() && !opencode_available {
        return None;
    }
    let label = if parent.is_some() {
        "Back to swarm"
    } else if session.swarm.run.is_some() {
        "Swarm"
    } else {
        "Start swarm"
    };
    let project = session.scope.project.clone();
    let open_existing = parent.is_some() || session.swarm.run.is_some();
    let reuse_current = session.scope.provider == Provider::OpenCode && l.app.can_start_swarm(i);
    Some(
        ui::Button::new(label)
            .icon(&MARK)
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| {
                if open_existing {
                    open(s, parent.unwrap_or(i));
                } else if reuse_current {
                    open(s, i);
                } else {
                    launch_for(s, Some(project.clone()), None);
                }
            })
            .build(k)
            .h(26.0)
            .px(7.0)
            .self_center()
            .key("open-swarm"),
    )
}

pub(crate) fn open(s: &mut Workspace, lead: usize) {
    let l = live_mut(s);
    if l.app.selected != Some(lead) {
        l.app.select(lead);
    }
    if l.swarm.owner != Some(lead) {
        l.swarm = State {
            owner: Some(lead),
            ..Default::default()
        };
    }
    l.swarm.creating = l.app.sessions[lead].swarm.run.is_none();
    l.panels.set_overlay(None);
    l.panels.screen = Screen::Swarm;
    l.session_menu = None;
    l.completion = Default::default();
    for d in &mut l.drafts {
        d.focused = false;
    }
    if l.swarm.creating {
        if let Some(r) = l
            .app
            .swarm_runners(lead)
            .into_iter()
            .find(|r| r.project == l.app.sessions[lead].scope.project)
            && l.swarm.setup.pool.is_empty()
        {
            l.swarm.setup.pool.push(r);
            l.swarm.balance_setup();
        }
        l.swarm.goal.focused = true;
        let scope = l.app.sessions[lead].scope.clone();
        if !l.app.choices.contains_key(&scope) {
            l.app.refresh_choices_for(scope);
        }
        pool::warm_provisioning(l, lead);
        l.schedule();
    } else {
        l.app.reconnect_swarm(lead);
        sync(l);
    }
    s.inspector.set_open(false);
}

pub(crate) fn open_from_feed(s: &mut Workspace, i: usize) {
    open(s, i);
    let l = live_mut(s);
    l.swarm.tab = Tab::Workers;
    l.swarm.filter = (l.app.swarm_input_count(i) > 0).then_some(board::Group::Input);
    l.swarm.search.clear();
}

fn chat(s: &mut Workspace) {
    let l = live_mut(s);
    l.swarm.goal.focused = false;
    l.swarm.search.focused = false;
    l.panels.screen = Screen::Conversation;
    l.focus();
}

pub fn on_key(s: &mut Workspace, ev: &KeyEvent) -> bool {
    if !visible(s) {
        return false;
    }
    if ev.key == Key::Escape {
        if live_mut(s).swarm.inspecting.take().is_some() {
            return true;
        }
        chat(s);
        return true;
    }
    if ev.key == Key::Enter && (ev.mods.cmd || ev.mods.ctrl) && live(s).swarm.creating {
        form::start(s);
        return true;
    }
    false
}

fn eyebrow(label: &str, k: &Kit) -> El {
    text(label)
        .font(TextStyle::new(10.5, 620.0))
        .color(k.c.text_muted)
}

pub(crate) fn sync(l: &mut crate::live::Live) {
    review::sync_diff(l);
    pool::sync_provisioning(l);
}

pub fn view(s: &Workspace, k: &Kit, width: f32) -> El {
    let l = live(s);
    let Some(i) = l.swarm.owner.filter(|i| {
        l.app.selected == Some(*i) && l.app.sessions[*i].scope.provider == Provider::OpenCode
    }) else {
        return ui::empty(
            "Swarm unavailable",
            "Open the lead conversation to return to its swarm.",
            k,
        );
    };
    let pad = if width < 660.0 { 16.0 } else { 28.0 };
    let top = row()
        .w_full()
        .h(42.0)
        .center_y()
        .gap(8.0)
        .child(icon(&MARK, 17.0).color(k.c.text_accent))
        .child(eyebrow("OPENCODE  /  SWARM", k).grow(1.0))
        .child(
            ui::Button::new("Orchestrator chat")
                .variant(ButtonVariant::GhostMuted)
                .on_press(chat)
                .build(k)
                .key("swarm-chat")
                .h(27.0)
                .self_center(),
        );
    col()
        .key("swarm-screen")
        .w_full()
        .h_full()
        .min_h(0.0)
        .px(pad)
        .pb(14.0)
        .gap(10.0)
        .child(top)
        .child(if l.swarm.creating {
            form::view(s, i, width, k)
        } else if let Some(slot) = l.swarm.inspecting {
            inspect::view(s, i, slot, k)
        } else {
            board::view(s, i, width, k)
        })
        .children((!l.swarm.creating).then(|| inspect::composer(s, i, k)))
}
