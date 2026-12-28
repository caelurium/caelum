use super::{Menu, Owner, blur, close};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    select::{Select, agent_option_label},
    ui,
};
use caelum_protocol::ProviderChoice;
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Kit, Placement, ScrollBar, popover};
use std::rc::Rc;

fn choice_label(choice: &ProviderChoice) -> &str {
    if choice.name != choice.id {
        &choice.name
    } else {
        agent_option_label(&choice.id)
    }
}

impl Owner {
    fn modes(&self) -> bool {
        matches!(self, Self::Home(scope, _) | Self::Session(_, scope)
            if scope.provider == caelum_core::application::Provider::Antigravity)
    }

    fn agents<'a>(&self, l: &'a Live) -> &'a [ProviderChoice] {
        match self {
            Self::Home(scope, _) | Self::Session(_, scope) => l.app.choices.get(scope),
            _ => None,
        }
        .map(|choices| choices.agents.as_slice())
        .unwrap_or_default()
    }

    pub(super) fn has_agents(&self, l: &Live) -> bool {
        self.agents(l).len() > 1
    }

    fn set_agent(&self, l: &mut Live, id: Option<&str>) {
        if !self.active(l) || id.is_some_and(|id| !self.agents(l).iter().any(|a| a.id == id)) {
            return;
        }
        let value = id.map(str::to_owned);
        match self {
            Self::Home(scope, _) => {
                let mut options = l.app.home_options();
                options.agent = value;
                l.app.home.draft.provider = Some(scope.provider);
                l.app.home.draft.options = options;
            }
            Self::Session(i, _) => {
                l.app.sessions[*i].options.agent = value;
                l.app.options_changed(*i);
            }
            _ => {}
        }
    }
}

pub(crate) fn cycle(s: &mut Workspace) -> bool {
    let l = live_mut(s);
    let Some(owner) = Owner::composer(l).filter(|o| !l.models.is_open() && o.active(l)) else {
        return false;
    };
    let agents = owner.agents(l);
    if agents.len() < 2 {
        return false;
    }
    let current = owner.options(l).agent;
    let next = agents
        .iter()
        .position(|a| Some(&a.id) == current.as_ref())
        .map_or(0, |i| (i + 1) % agents.len());
    let id = agents[next].id.clone();
    owner.set_agent(l, Some(&id));
    l.focus();
    true
}

fn open(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(owner) = Owner::composer(l).filter(|o| o.active(l) && o.has_agents(l)) else {
        return;
    };
    blur(l, &owner);
    l.models.menu = Some(Menu::Agent(owner));
}

pub(crate) fn trigger(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live(s);
    let owner = Owner::composer(l).filter(|o| o.has_agents(l))?;
    let agents = owner.agents(l);
    let current = owner.options(l).agent;
    let value = current.as_deref().map_or("Default", |id| {
        agents
            .iter()
            .find(|a| a.id == id)
            .map_or(agent_option_label(id), choice_label)
    });
    let expanded = matches!(l.models.menu, Some(Menu::Agent(_)));
    Some(
        Select::new::<&str>("agent", &[])
            .label(if owner.modes() { "Mode" } else { "Agent" })
            .current(Some(value))
            .disabled(!owner.editable(l))
            .open(expanded)
            .on_toggle(open)
            .trigger_with(|k, value, open| {
                let face = row()
                    .center_y()
                    .gap(4.)
                    .child(
                        text(value)
                            .font(k.ty.ui)
                            .color(k.c.text_muted)
                            .group_color(k.c.text_base)
                            .min_w(0.)
                            .shrink()
                            .truncate(),
                    )
                    .child(ui::disclosure(true, k).size(10., 10.));
                ui::composer_control(face, open, k)
            })
            .trigger(k)
            .max_w(132.)
            .min_w(48.)
            .shrink()
            .help(if owner.modes() {
                format!("Mode: {value}\nShift+Tab to cycle modes")
            } else {
                format!("Agent: {value}\nShift+Tab to cycle agents")
            }),
    )
}

fn is_default_agent(choice: &ProviderChoice) -> bool {
    choice.id.eq_ignore_ascii_case("default")
        || choice_label(choice).eq_ignore_ascii_case("default")
}

pub(super) fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>, owner: &Owner) {
    let l = live(s);
    let window = rune::memo::window_layout("shell").unwrap_or([0., 0., 800., 620.]);
    let body = col()
        .key("agent-popover")
        .w((window[2] - 16.).clamp(1., 208.))
        .padding(6.)
        .role("dialog")
        .label(if owner.modes() {
            "Choose mode"
        } else {
            "Choose agent"
        })
        .modal(true, close)
        .focus_group()
        .focus_return(owner.editor_key());
    let agents = owner.agents(l);
    let has_default = agents.iter().any(is_default_agent);
    let choices: Rc<[(Option<String>, String, bool)]> = if has_default {
        agents
            .iter()
            .map(|a| {
                (
                    Some(a.id.clone()),
                    choice_label(a).to_owned(),
                    is_default_agent(a),
                )
            })
            .collect()
    } else {
        std::iter::once((None, "Default".to_owned(), true))
            .chain(
                agents
                    .iter()
                    .map(|a| (Some(a.id.clone()), choice_label(a).to_owned(), false)),
            )
            .collect()
    };
    let count = choices.len();
    let keys = choices.clone();
    let kit = k.clone();
    let target = owner.clone();
    let current = owner.options(l).agent;
    let rows = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .focus_group()
        .role("listbox")
        .label(if owner.modes() { "Modes" } else { "Agents" })
        .virtual_rows(
            count,
            32.,
            move |_: &Workspace, i| {
                keys[i]
                    .0
                    .as_ref()
                    .map_or_else(|| "agent-default".into(), |id| format!("agent-choice-{id}"))
                    .into()
            },
            move |_: &Workspace, i| {
                let (id, name, default_entry) = &choices[i];
                let selected = id == &current || (current.is_none() && *default_entry);
                let id = id.clone();
                let target = target.clone();
                let option = ui::choice(name, "", selected, &kit)
                    .min_h(32.)
                    .py(4.)
                    .role("option")
                    .focus_selected(selected)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        if matches!(&l.models.menu, Some(Menu::Agent(o)) if o == &target) {
                            target.set_agent(l, id.as_deref());
                            close(s);
                        }
                    });
                if selected { option.autofocus() } else { option }
            },
        );
    let room = rune::memo::window_layout("agent-trigger").map_or(320., |r| {
        (r[1] - window[1]).max(window[1] + window[3] - r[1] - r[3])
    });
    let body = body.child(
        col()
            .w_full()
            .h((count as f32 * 32.).min((room - 32.).clamp(32., 224.)))
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(rows)
            .scroll_bar(k),
    );
    layers.push(ui::popup_scrim("agent-scrim", close));
    layers.push(popover::anchored(
        k,
        popover::raised(k, body, ui::POPUP_RADIUS),
        "agent-trigger",
        Placement::TopStart,
        ui::POPUP_OFFSET,
    ));
}
