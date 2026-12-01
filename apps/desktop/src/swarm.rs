//! OpenCode swarm launch, supervision and worker navigation.
mod board;
mod form;
mod handoffs;
mod inspect;
mod pool;
mod reports;
mod review;
mod roster;
mod scene;

pub(crate) use board::summary;
pub(crate) use pool::catalogue;
pub(crate) use reports::report;
pub(crate) use scene::Scene;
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
        swarm::{Model, Role, Setup},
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

pub(super) static PAUSE: Icon = Icon {
    name: "swarm-pause",
    view: 16.0,
    body: r#"<rect x="4" y="3" width="2.8" height="10" rx="1" fill="currentColor"/><rect x="9.2" y="3" width="2.8" height="10" rx="1" fill="currentColor"/>"#,
};

pub(super) static PLAY: Icon = Icon {
    name: "swarm-play",
    view: 16.0,
    body: r#"<path d="M5 3.4a.8.8 0 0 1 1.22-.68l6.8 4.6a.8.8 0 0 1 0 1.36l-6.8 4.6A.8.8 0 0 1 5 12.6V3.4z" fill="currentColor"/>"#,
};

pub(super) static STOP: Icon = Icon {
    name: "swarm-stop",
    view: 16.0,
    body: r#"<rect x="3.5" y="3.5" width="9" height="9" rx="2" fill="currentColor"/>"#,
};

pub(super) static PLUS: Icon = Icon {
    name: "swarm-plus",
    view: 16.0,
    body: r#"<path d="M8 3.25v9.5M3.25 8h9.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Workers,
    Orchestrator(Option<Role>),
    Activity,
    Handoffs,
    Changes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelTarget {
    Orchestrator,
    Default,
    Explorers,
    Writers,
    Selected,
}
impl ModelTarget {
    pub(crate) fn anchor(self) -> &'static str {
        match self {
            Self::Orchestrator => "swarm-model-orchestrator",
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
    pub(crate) chat_reading: reports::ChatReading,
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
            chat_reading: Default::default(),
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
    pub(crate) fn is_creating(&self) -> bool {
        self.creating
    }

    pub(crate) fn show_orchestrator(&mut self) {
        self.inspecting = None;
        self.tab = Tab::Orchestrator(None);
    }

    pub(crate) fn inspected_child(
        &self,
        app: &caelum_core::application::Workspace,
    ) -> Option<usize> {
        (!self.creating)
            .then(|| self.owner.zip(self.inspecting))
            .flatten()
            .and_then(|(lead, slot)| app.swarm_child(lead, slot))
    }

    pub(crate) fn accepts_model(&self, owner: usize, target: ModelTarget) -> bool {
        self.owner == Some(owner)
            && match target {
                ModelTarget::Orchestrator => true,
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
            ModelTarget::Orchestrator | ModelTarget::Selected => return None,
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
        ModelTarget::Orchestrator => {
            l.app.sessions[owner].options.model = model.id;
            l.app.sessions[owner].options.effort = model.effort;
            l.app.options_changed(owner);
        }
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
    if parent.is_none() && session.swarm.run.is_none() {
        return None;
    }
    let label = if parent.is_some() {
        "Back to swarm"
    } else {
        "Swarm"
    };
    Some(
        ui::Button::new(label)
            .icon(&MARK)
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| open(s, parent.unwrap_or(i)))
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

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut rune::Tx) -> bool {
    if !visible(s) {
        return false;
    }
    if ev.key == Key::Escape {
        if live_mut(s).swarm.inspecting.take().is_some() {
            return true;
        }
        if let Tab::Orchestrator(Some(_)) = live(s).swarm.tab
            && let Some(lead) = live(s).swarm.owner
        {
            reports::select(s, lead, None, tx);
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

pub(super) const CONCURRENCY_STOPS: [(usize, &str); 6] = [
    (1, "1"),
    (2, "2"),
    (4, "4"),
    (8, "8"),
    (12, "12"),
    (16, "16"),
];

pub(super) fn concurrency_slider(
    current: usize,
    compact: bool,
    track_key: &'static str,
    on_change: impl Fn(&mut Workspace, usize) + Clone + 'static,
    k: &Kit,
) -> El {
    if compact {
        let mut strip = row()
            .h(24.0)
            .px(2.0)
            .gap(1.0)
            .center_y()
            .radius(6.0)
            .fill(k.c.layer_01);
        for (n, label) in CONCURRENCY_STOPS {
            let active = n == current;
            let on_pick = on_change.clone();
            let chip = row()
                .h(20.0)
                .px(6.0)
                .center()
                .radius(4.0)
                .fill(if active {
                    k.c.layer_02
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(
                    text(label)
                        .font(if active {
                            k.ty.small_medium
                        } else {
                            k.ty.small
                        })
                        .color(if active {
                            k.c.text_base
                        } else {
                            k.c.text_muted
                        }),
                );
            strip = strip.child(
                k.interactive(chip)
                    .role("button")
                    .label(format!("Set concurrency to {n}"))
                    .focusable(true)
                    .focus_selected(active)
                    .focus_ring(1.5, 0.0, k.c.border_focus)
                    .on_press(move |s: &mut Workspace| on_pick(s, n))
                    .key(format!("{track_key}-{n}")),
            );
        }
        row()
            .center_y()
            .gap(6.0)
            .child(ui::caption("Concurrency", k))
            .child(strip)
    } else {
        let stops: Vec<ui::slider::Stop<'_>> = CONCURRENCY_STOPS
            .iter()
            .map(|(n, label)| ui::slider::Stop {
                key: format!("{track_key}-{n}"),
                label,
                description: None,
            })
            .collect();
        let idx = CONCURRENCY_STOPS
            .iter()
            .enumerate()
            .min_by_key(|(_, (n, _))| n.abs_diff(current))
            .map_or(2, |(i, _)| i);
        let readout = format!("{current} concurrent");
        let select = move |s: &mut Workspace, pos: Option<usize>| {
            if let Some((n, _)) = pos.and_then(|i| CONCURRENCY_STOPS.get(i)) {
                on_change(s, *n);
            }
        };
        ui::slider::stepped_slider(
            "Max concurrent",
            &readout,
            track_key,
            &stops,
            ui::slider::Position::Explicit(idx),
            select,
            k,
        )
    }
}

pub(super) enum ActionTone {
    Neutral,
    Accent,
    Danger,
}

pub(super) fn action_button(
    label: impl Into<String>,
    glyph: Option<&'static Icon>,
    tone: ActionTone,
    disabled: bool,
    k: &Kit,
) -> El {
    let label = label.into();
    let (fg, bg) = match tone {
        ActionTone::Neutral => (k.c.text_muted, rune::Color::TRANSPARENT),
        ActionTone::Accent => (k.c.text_accent, k.alpha(k.c.text_accent, 0.14)),
        ActionTone::Danger => (k.c.danger.fg, rune::Color::TRANSPARENT),
    };
    let glyph_color = if matches!(tone, ActionTone::Neutral) {
        k.c.icon_muted
    } else {
        fg
    };
    let body = row()
        .h(26.0)
        .px(if matches!(tone, ActionTone::Accent) {
            10.0
        } else {
            8.0
        })
        .gap(5.0)
        .center_y()
        .radius(6.0)
        .fill(bg)
        .opacity(if disabled { 0.35 } else { 1.0 })
        .children(glyph.map(|g| icon(g, 11.5).color(glyph_color).a11y_hidden()))
        .child(text(&label).font(k.ty.small_medium).color(fg));
    k.interactive(body)
        .role("button")
        .label(label)
        .disabled(disabled)
        .focusable(!disabled)
        .focus_ring(1.5, 0.0, k.c.border_focus)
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

pub(crate) fn on_send(l: &mut crate::live::Live, index: usize) -> bool {
    if l.panels.screen == Screen::Swarm && !l.swarm.creating && l.app.selected == Some(index) {
        l.swarm.show_orchestrator();
        return true;
    }
    false
}

pub fn view(s: &Workspace, k: &Kit, width: f32, layers: &mut Vec<El>) -> El {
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
    let top_pad = if width < 660.0 { 12.0 } else { 18.0 };
    let worker_question = l
        .swarm
        .inspected_child(&l.app)
        .and_then(|c| crate::questions::active(l, c).map(|p| (c, p)));
    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(pad)
        .pt(top_pad)
        .pb(if l.swarm.creating { 14.0 } else { 0.0 })
        .child(if l.swarm.creating {
            form::view(s, i, width, k)
        } else if let Some(slot) = l.swarm.inspecting {
            inspect::view(s, i, slot, k)
        } else {
            board::view(s, i, width, k)
        });
    let floating_dock = if let Some((c, prompt)) = worker_question {
        Some(crate::composer::overlay(crate::questions::view(
            s, k, c, prompt, pad,
        )))
    } else if !l.swarm.creating {
        Some(crate::composer::overlay(crate::live::composer(
            s,
            k,
            pad,
            width > 760.0,
            layers,
        )))
    } else {
        None
    };
    col()
        .key("swarm-screen")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(body)
        .children(floating_dock)
}
