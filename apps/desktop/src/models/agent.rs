use super::{Menu, Owner, Source, blur, close};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    select::{Select, choice_label},
    ui,
};
use caelum_protocol::ProviderChoice;
use rune::{Color, El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Kit, Placement, ScrollBar, popover};
use std::rc::Rc;

impl Owner {
    fn agents<'a>(&self, l: &'a Live) -> &'a [ProviderChoice] {
        match self {
            Self::Home(scope, _) | Self::Session(_, scope) => l.app.choices.get(scope),
            _ => None,
        }
        .map(|choices| choices.agents.as_slice())
        .unwrap_or_default()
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
    if agents.is_empty() {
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
    let Some(owner) = Owner::composer(l).filter(|o| o.active(l)) else {
        return;
    };
    blur(l, &owner);
    let source = owner.source();
    source.refresh_providers(l);
    if let Source::Native(scope) = source
        && scope.provider_available()
        && !l.app.choices.contains_key(&scope)
    {
        l.app.refresh_choices_for(scope);
    }
    l.models.menu = Some(Menu::Agent(owner));
}

pub(crate) fn trigger(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(owner) = Owner::composer(l) else {
        return el();
    };
    let source = owner.source();
    let provider = source.name();
    let agents = owner.agents(l);
    let current = owner.options(l).agent;
    let value = match current.as_deref() {
        Some(id) => format!(
            "{provider} · {}",
            agents.iter().find(|a| a.id == id).map_or(id, choice_label)
        ),
        None if !agents.is_empty() => format!("{provider} · Default"),
        None => provider.into(),
    };
    Select::new::<&str>("agent", &[])
        .label("Agent")
        .current(Some(&value))
        .disabled(!owner.editable(l))
        .open(matches!(l.models.menu, Some(Menu::Agent(_))))
        .on_toggle(open)
        .trigger(k)
        .max_w(180.)
        .min_w(48.)
        .shrink()
        .help(if agents.is_empty() {
            format!("Choose provider · {value}")
        } else {
            format!("Choose provider or agent · {value}\nShift+Tab to cycle agents")
        })
}

fn is_default_agent(choice: &ProviderChoice) -> bool {
    choice.id.eq_ignore_ascii_case("default")
        || choice_label(choice).eq_ignore_ascii_case("default")
}

fn provider_segment(title: &str, selected: bool, k: &Kit) -> El {
    k.interactive(
        row()
            .grow(1.)
            .min_w(0.)
            .h(26.)
            .px(8.)
            .center()
            .radius(5.)
            .fill(if selected {
                k.c.layer_01
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.,
                if selected {
                    k.alpha(k.c.text_base, 0.08)
                } else {
                    Color::TRANSPARENT
                },
            )
            .child(
                text(title)
                    .font(if selected {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(if selected {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    })
                    .truncate(),
            ),
    )
    .role("tab")
    .label(title)
    .focusable(true)
    .focus_selected(selected)
    .focus_ring(1.5, 0., k.c.border_focus)
}

fn providers(l: &Live, owner: &Owner, k: &Kit) -> El {
    let source = owner.source();
    let choices = owner.providers(l);
    if choices.is_empty() {
        return ui::caption("No providers available for this checkout.", k).padding(6.);
    }
    let mut track = row()
        .w_full()
        .gap(2.)
        .padding(2.)
        .radius(7.)
        .fill(k.alpha(k.c.text_base, 0.05))
        .center_y()
        .focus_group()
        .role("tablist")
        .label("Provider");
    for tab in choices {
        let enabled = owner.can_browse(l, &tab);
        let target = owner.clone();
        track = track.child(
            provider_segment(tab.name(), tab == source, k)
                .key(format!("agent-provider-{}", tab.id()))
                .disabled(!enabled)
                .focusable(enabled)
                .opacity(if enabled { 1. } else { 0.45 })
                .help(format!("Use {} for the next message", tab.name()))
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if matches!(&l.models.menu, Some(Menu::Agent(o)) if o == &target)
                        && target.select_source(l, &tab)
                    {
                        l.schedule();
                        close(s);
                    }
                }),
        );
    }
    track
}

fn agent_row(name: &str, selected: bool, k: &Kit) -> El {
    k.interactive(
        row()
            .w_full()
            .h(32.)
            .px(8.)
            .gap(8.)
            .center_y()
            .radius(6.)
            .fill(if selected {
                k.alpha(k.c.text_base, 0.05)
            } else {
                Color::TRANSPARENT
            })
            .child(
                text(name)
                    .font(if selected { k.ty.ui_medium } else { k.ty.ui })
                    .color(k.c.text_base)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(
                icon(k.glyph.check_small, 13.)
                    .color(k.c.text_accent)
                    .opacity(if selected { 1. } else { 0. }),
            ),
    )
    .role("option")
    .label(name)
    .focusable(true)
    .focus_selected(selected)
    .focus_ring(1.5, 0., k.c.border_focus)
}

pub(super) fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>, owner: &Owner) {
    let l = live(s);
    let window = rune::memo::window_layout("shell").unwrap_or([0., 0., 800., 620.]);
    let mut body = col()
        .key("agent-popover")
        .w((window[2] - 16.).clamp(1., 248.))
        .padding(6.)
        .gap(6.)
        .role("dialog")
        .label("Choose agent")
        .modal(true, close)
        .focus_group()
        .focus_return(owner.editor_key())
        .child(providers(l, owner, k));
    let agents = owner.agents(l);
    if !agents.is_empty() {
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
            .label("Agents")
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
                    let option =
                        agent_row(name, selected, &kit).on_press(move |s: &mut Workspace| {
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
        body = body.child(ui::divider(k)).child(
            col()
                .w_full()
                .h((count as f32 * 32.).min((room - 84.).clamp(32., 224.)))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows)
                .scroll_bar(k),
        );
    }
    layers.push(ui::popup_scrim("agent-scrim", close));
    layers.push(popover::anchored(
        k,
        popover::raised(k, body, ui::POPUP_RADIUS),
        "agent-trigger",
        Placement::TopStart,
        ui::POPUP_OFFSET,
    ));
}
