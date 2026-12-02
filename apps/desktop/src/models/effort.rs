use super::{Menu, Owner, Source, blur, close};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    select::choice_label,
    ui::{
        self,
        slider::{Position, Stop, stepped_slider_compact},
    },
};
use caelum_core::remote::ModelCatalogue;
use caelum_protocol::{ProviderChoice, ProviderModelChoice};
use rune::{El, Key, KeyEvent, col, row, text};
use rune_kit::{Kit, Placement, popover};

fn effective_id(l: &Live, owner: &Owner) -> Option<String> {
    owner
        .options(l)
        .model
        .or_else(|| owner.source().default_model(&l.app).map(str::to_owned))
}

pub(super) fn available(l: &Live, owner: &Owner, id: &str) -> bool {
    effective_id(l, owner).as_deref() == Some(id)
        && (owner
            .source()
            .models(&l.app)
            .iter()
            .any(|m| m.id == id && !m.efforts.is_empty())
            || matches!(owner, Owner::Boat { .. })
                && !matches!(l.app.remote.models, ModelCatalogue::Ready(_)))
}

pub(crate) fn open(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(owner) = Owner::composer(l).filter(|o| o.active(l)) else {
        return;
    };
    let Some(id) = effective_id(l, &owner).filter(|id| available(l, &owner, id)) else {
        return;
    };
    blur(l, &owner);
    owner.source().refresh(&mut l.app);
    l.models.menu = Some(Menu::Effort(owner, id));
}

fn levels(model: &ProviderModelChoice) -> Vec<&ProviderChoice> {
    const ORDER: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
    let rank = |e: &ProviderChoice| ORDER.iter().position(|id| id.eq_ignore_ascii_case(&e.id));
    let mut levels: Vec<_> = model.efforts.iter().collect();
    if levels.iter().all(|e| rank(e).is_some()) {
        levels.sort_by_key(|e| rank(e));
    }
    levels
}

fn selected<'a>(model: &'a ProviderModelChoice, current: Option<&'a str>) -> Option<&'a str> {
    current
        .filter(|s| !s.is_empty())
        .or(model.default_effort.as_deref())
}

pub(super) fn display<'a>(
    model: Option<&'a ProviderModelChoice>,
    current: Option<&'a str>,
) -> &'a str {
    model
        .and_then(|m| {
            m.efforts
                .iter()
                .find(|e| Some(e.id.as_str()) == selected(m, current))
                .map(choice_label)
        })
        .or(current.filter(|s| !s.is_empty()))
        .unwrap_or("Default")
}

fn apply(s: &mut Workspace, level: Option<&str>) {
    let l = live_mut(s);
    let Some(Menu::Effort(owner, id)) = &l.models.menu else {
        return;
    };
    if !owner.active(l)
        || !available(l, owner, id)
        || level.is_some_and(|v| {
            !owner
                .source()
                .models(&l.app)
                .iter()
                .any(|m| &m.id == id && m.efforts.iter().any(|e| e.id == v))
        })
    {
        return;
    }
    match owner {
        Owner::Home(scope, _) => {
            let mut options = l.app.home_options();
            options.effort = level.map(str::to_owned);
            l.app.home.draft.options = options;
            l.app.home.draft.provider = Some(scope.provider);
        }
        Owner::Session(i, _) => l.app.set_effort(*i, level.map(str::to_owned)),
        Owner::Boat {
            checkout,
            thread,
            provider,
            ..
        } => {
            l.app.set_vm_effort(checkout, thread, *provider, id, level);
        }
        Owner::Defaults(_) | Owner::Subagent(..) => {}
    }
}

pub(super) fn key(s: &mut Workspace, ev: &KeyEvent) -> bool {
    let l = live(s);
    let Some(Menu::Effort(owner, id)) = &l.models.menu else {
        return false;
    };
    if ev.key == Key::Enter {
        close(s);
        return true;
    }
    let source = owner.source();
    let Some(m) = source
        .models(&l.app)
        .iter()
        .find(|m| &m.id == id && !m.efforts.is_empty())
    else {
        return false;
    };
    let levels = levels(m);
    let options = owner.options(l);
    let at = levels
        .iter()
        .position(|e| Some(e.id.as_str()) == selected(m, options.effort.as_deref()));
    let last = levels.len() - 1;
    let next = match ev.key {
        Key::Right | Key::Up => at.map_or(0, |i| (i + 1).min(last)),
        Key::Left | Key::Down => at.unwrap_or(0).saturating_sub(1),
        Key::Home => 0,
        Key::End => last,
        _ => return false,
    };
    let value = levels[next].id.clone();
    apply(s, Some(&value));
    true
}

pub(super) fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>, owner: &Owner, id: &str) {
    let l = live(s);
    let source = owner.source();
    let model = source.models(&l.app).iter().find(|m| m.id == id);
    let options = owner.options(l);
    let current = options.effort.as_deref();
    let customized = current.is_some_and(|s| !s.is_empty());
    let width = rune::memo::window_layout("shell").map_or(280., |r| (r[2] - 16.).min(280.));
    let reset_label = if matches!(source, Source::Boat(..)) {
        "Reset to Boat default"
    } else {
        "Reset to model default"
    };
    let reset = k
        .interactive(row().h(24.).px(6.).center_y().radius(5.).child(
            text("Reset").font(k.ty.small).color(if customized {
                k.c.text_muted
            } else {
                k.c.text_faint
            }),
        ))
        .key("effort-reset")
        .role("button")
        .label(reset_label)
        .help(reset_label)
        .focusable(true)
        .focus_ring(1.5, 0., k.c.border_focus)
        .on_press(|s| {
            apply(s, None);
            close(s);
        });
    let header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .gap(2.)
                .child(
                    text("Reasoning effort")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .child(
                    text(model.map_or(id, |m| &m.name))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate(),
                ),
        )
        .child(reset);
    let mut body = col()
        .key("effort-content")
        .w(width)
        .padding(12.)
        .gap(10.)
        .label("Reasoning effort")
        .role("dialog")
        .modal(true, close)
        .focus_return(owner.editor_key())
        .child(header);
    if let Some(m) = model.filter(|m| !m.efforts.is_empty()) {
        let ordered = levels(m);
        let at = ordered
            .iter()
            .position(|e| Some(e.id.as_str()) == selected(m, current));
        let stops: Vec<_> = ordered
            .iter()
            .map(|e| Stop {
                key: format!("effort-stop-{}", e.id),
                label: choice_label(e),
                description: None,
            })
            .collect();
        let levels: Vec<_> = ordered.iter().map(|e| e.id.clone()).collect();
        let position = match (at, current.filter(|s| !s.is_empty())) {
            (Some(i), Some(_)) => Position::Explicit(i),
            _ => Position::Default(at),
        };
        let target = (owner.clone(), id.to_owned());
        body = body.child(stepped_slider_compact(
            "Reasoning effort",
            "effort-slider",
            &stops,
            position,
            move |s, i| {
                if matches!(&live(s).models.menu,Some(Menu::Effort(o,m)) if o == &target.0 && m == &target.1) {
                    apply(s, i.and_then(|i| levels.get(i)).map(String::as_str));
                }
            },
            k,
        ));
    } else if let Some(detail) = source.notice(&l.app) {
        body = body.child(ui::caption(detail, k));
    }
    layers.push(ui::popup_scrim("effort-scrim", close));
    layers.push(popover::anchored(
        k,
        popover::raised(k, body, ui::POPUP_RADIUS),
        owner.effort_trigger(),
        Placement::TopStart,
        ui::POPUP_OFFSET,
    ));
}
