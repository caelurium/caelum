use super::{Model, Owner, Source, close, matches, selected_index, target};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    select::choice_label,
    ui,
};
use caelum_core::remote::ModelCatalogue;
use caelum_protocol::{ProviderChoice, ProviderModelChoice};
use rune::{El, Tx, col, row, text};
use rune_kit::{Kit, ScrollBar, popover};
use std::borrow::Cow;

pub(super) fn display<'a>(
    model: Option<&'a ProviderModelChoice>,
    current: Option<&str>,
) -> Option<Cow<'a, str>> {
    let current = current.filter(|v| !v.is_empty());
    let model = model?;
    if model.efforts.is_empty() {
        return None;
    }
    let active = current.or(model.default_effort.as_deref());
    Some(
        model
            .efforts
            .iter()
            .find(|e| Some(e.id.as_str()) == active)
            .map_or("Default".into(), choice_label),
    )
}

struct Reasoning<'a> {
    name: &'a str,
    levels: Vec<&'a ProviderChoice>,
    active: Option<String>,
}

fn reasoning<'a>(l: &'a Live, owner: &Owner, row: &'a Model) -> Option<Reasoning<'a>> {
    let current = row
        .current
        .then(|| owner.read_options(l).effort.clone())
        .flatten()
        .filter(|id| !id.is_empty());
    let Some(model) = row.source.model(&l.app, &row.id) else {
        // A saved Boat override can still be cleared while the catalogue is offline.
        return (matches!(row.source, Source::Boat(..))
            && !matches!(l.app.remote.models, ModelCatalogue::Ready(_))
            && current.is_some())
        .then_some(Reasoning {
            name: &row.name,
            levels: Vec::new(),
            active: current,
        });
    };
    if !row.available || model.efforts.is_empty() {
        return None;
    }
    const ORDER: [&str; 9] = [
        "none",
        "minimal",
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent",
    ];
    let rank = |e: &ProviderChoice| ORDER.iter().position(|id| id.eq_ignore_ascii_case(&e.id));
    let mut levels: Vec<_> = model.efforts.iter().collect();
    levels.sort_by_key(|e| rank(e).unwrap_or(usize::MAX));
    let active = current.filter(|id| levels.iter().any(|e| &e.id == id));
    Some(Reasoning {
        name: &model.name,
        levels,
        active,
    })
}

fn key(level: Option<&str>) -> String {
    level.map_or_else(|| "effort-reset".into(), |id| format!("effort-stop-{id}"))
}

pub(super) fn focus(s: &Workspace, owner: &Owner, tx: &mut Tx) -> bool {
    let items = matches(s);
    let Some(levels) = selected_index(s, &items).and_then(|i| reasoning(live(s), owner, &items[i]))
    else {
        return false;
    };
    tx.focus(
        key(levels
            .active
            .as_deref()
            .filter(|_| !levels.levels.is_empty())),
        true,
    );
    true
}

fn apply(s: &mut Workspace, source: &Source, id: &str, level: Option<&str>) {
    let l = live_mut(s);
    let Some(owner) = target(l, source, id) else {
        return;
    };
    let current =
        owner.owns(source) && owner.read_options(l).model.as_deref().unwrap_or_default() == id;
    // Validate the level before changing providers. A refresh may have retired it.
    if level.is_some_and(|v| {
        !source
            .model(&l.app, id)
            .is_some_and(|m| m.efforts.iter().any(|e| e.id == v))
    }) || (!current && !owner.choose(l, source, id))
    {
        return;
    }
    match (&owner, source) {
        (Owner::Home(..), Source::Native(scope)) => {
            let mut options = l.app.home_options();
            options.effort = level.map(str::to_owned);
            l.app.home.draft.options = options;
            l.app.home.draft.provider = Some(scope.provider);
        }
        (Owner::Session(i, _), _) => l.app.set_effort(*i, level.map(str::to_owned)),
        (
            Owner::Boat {
                checkout, thread, ..
            },
            Source::Boat(_, provider),
        ) => {
            l.app.set_vm_effort(checkout, thread, *provider, id, level);
        }
        _ => return,
    }
    close(s);
}

pub(super) fn panel(l: &Live, owner: &Owner, model: &Model, k: &Kit) -> Option<El> {
    let reasoning = reasoning(l, owner, model)?;
    let mut list = col()
        .w_full()
        .key("effort-list")
        .focus_group()
        .no_focus_follows()
        .role("radiogroup")
        .label("Reasoning effort");
    for level in std::iter::once(None).chain(reasoning.levels.into_iter().map(Some)) {
        let name = level.map_or("Default".into(), choice_label);
        let value = level.map(|e| e.id.clone());
        let checked = value == reasoning.active;
        let key = key(value.as_deref());
        let (source, id) = model.key();
        list = list.child(
            ui::choice(&name, "", checked, k)
                .min_h(32.)
                .py(4.)
                .key(&key)
                .role("radio")
                .checked(checked)
                .focus_selected(checked)
                .press_on_return()
                .on_focus_change_any(move |focused, tx| {
                    if focused {
                        tx.scroll_into_view(&key);
                    }
                })
                .on_press(move |s: &mut Workspace| apply(s, &source, &id, value.as_deref())),
        );
    }
    Some(
        col()
            .key("effort-content")
            .h_full()
            .min_h(0.)
            .padding(6.)
            .gap(6.)
            .child(
                row()
                    .w_full()
                    .h(32.)
                    .px(8.)
                    .center_y()
                    .gap(8.)
                    .child(
                        text("Reasoning")
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .role("heading"),
                    )
                    .child(
                        ui::caption(reasoning.name, k)
                            .min_w(0.)
                            .shrink()
                            .truncate()
                            .help_when_truncated(reasoning.name),
                    ),
            )
            .child(ui::divider(k))
            .child(popover::fit_scroll(list).scroll_bar(k)),
    )
}
