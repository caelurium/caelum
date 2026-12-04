use super::{
    Filter, Owner, Source, brand, browse,
    catalog::{self, Group, Model},
    choose, close, favorite, filter, key, selected_index,
};
use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    ui,
};
use rune::{Color, El, Icon, ScrollSpec, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::{collections::BTreeMap, rc::Rc};

const ROW_HEIGHT: f32 = 36.0;
const GROUP_HEIGHT: f32 = 22.0;
const MAX_WIDTH: f32 = 400.0;
const MAX_HEIGHT: f32 = 360.0;

const STAR: Icon = Icon {
    name: "model-favorite",
    view: 24.0,
    body: r#"<path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-3-5.6 3 1.1-6.2L3 9.6l6.2-.9Z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/>"#,
};
const STAR_FILLED: Icon = Icon {
    name: "model-favorite-filled",
    view: 24.0,
    body: r#"<path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-3-5.6 3 1.1-6.2L3 9.6l6.2-.9Z" fill="currentColor"/>"#,
};

fn chip(label: &str, selected: bool, glyph: Option<&'static Icon>, k: &Kit) -> El {
    k.interactive(
        row()
            .h(26.0)
            .px(7.0)
            .gap(5.0)
            .center_y()
            .radius(6.0)
            .fill(if selected {
                k.c.hover
            } else {
                Color::TRANSPARENT
            })
            .children(glyph.map(|glyph| icon(glyph, 14.0).color(k.c.text_muted).a11y_hidden()))
            .child(text(label).font(k.ty.small).color(if selected {
                k.c.text_base
            } else {
                k.c.text_muted
            })),
    )
    .role("button")
    .label(label)
    .a11y_value(if selected { "Selected" } else { "" })
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
}

fn filters(s: &Workspace, items: &[Model], k: &Kit) -> El {
    let active = &live(s).models.filter;
    let mut connections = BTreeMap::<&str, &str>::new();
    for m in items.iter().filter(|m| !m.id.is_empty() && m.available) {
        connections.insert(&m.connection_id, &m.connection);
    }
    let mut rail = row()
        .gap(2.0)
        .center_y()
        .child(
            chip("All", *active == Filter::All, None, k)
                .key("model-filter-all")
                .on_press_tx(|s: &mut Workspace, tx| filter(s, Filter::All, tx)),
        )
        .child(
            chip("Favourites", *active == Filter::Favorites, Some(&STAR), k)
                .key("model-filter-favorites")
                .on_press_tx(|s: &mut Workspace, tx| filter(s, Filter::Favorites, tx)),
        );
    for (id, name) in connections.iter().filter(|_| connections.len() > 1) {
        let selected = *active == Filter::Connection((*id).into());
        let glyph = brand::Brand::provider(id).map(brand::Brand::glyph);
        let target = (*id).to_owned();
        rail = rail.child(
            chip(name, selected, glyph, k)
                .key(format!("model-filter-connection-{id}"))
                .help(format!("Models available through {name}"))
                .on_press_tx(move |s: &mut Workspace, tx| {
                    filter(s, Filter::Connection(target.clone()), tx)
                }),
        );
    }
    col()
        .key("model-filters")
        .w_full()
        .h(26.0)
        .scroll_x()
        .child(rail.self_start())
}

fn tabs(s: &Workspace, owner: &Owner, source: &Source, k: &Kit) -> El {
    let l = live(s);
    let mut rail = row()
        .w_full()
        .center_y()
        .gap(4.0)
        .role("tablist")
        .label("Provider");
    for tab in owner.tabs(l) {
        let selected = &tab == source;
        let enabled = owner.can_browse(l, &tab);
        rail = rail.child(
            chip(tab.name(), selected, Some(super::pill::glyph(&tab)), k)
                .role("tab")
                .key(format!("model-tab-{}", tab.id()))
                .disabled(!enabled)
                .focusable(enabled)
                .opacity(if enabled { 1.0 } else { 0.5 })
                .help(format!(
                    "Browse {} models · ⌥← / ⌥→ to switch tabs",
                    tab.name()
                ))
                .on_press_tx(move |s: &mut Workspace, tx| browse(s, tab.clone(), tx)),
        );
    }
    if matches!(source, Source::Boat(..)) {
        rail = rail.child(rune::el().grow(1.)).child(
            crate::quiet_button(&ui::REFRESH, "Refresh Boat models")
                .disabled(matches!(
                    l.app.remote.models,
                    caelum_core::remote::ModelCatalogue::Loading(_)
                ))
                .on_press(|s: &mut Workspace| live_mut(s).app.refresh_vm_models())
                .build(k)
                .key("vm-model-refresh"),
        );
    }
    rail
}

fn model_row(
    s: &Workspace,
    m: &Model,
    i: usize,
    current: Option<&str>,
    selected: usize,
    source: &Source,
    k: &Kit,
) -> El {
    let id = m.id.clone();
    let mark = if m.id.is_empty() {
        icon(&ui::CHOICE, 20.0).color(k.c.text_muted).a11y_hidden()
    } else if m.brand.is_none() && m.connection_id == source.id() {
        icon(super::pill::glyph(source), 20.)
            .color(k.c.text_base)
            .a11y_hidden()
    } else {
        brand::logo(m.brand, &m.connection, 20.0, k)
    };
    let tab = source.clone();
    let hint = if m.reasoning {
        "Thinking"
    } else if !m.context.is_empty() {
        &m.context
    } else if m.available && !m.id.is_empty() {
        "Standard"
    } else {
        ""
    };
    let choice = k
        .interactive(
            row()
                .grow(1.0)
                .min_w(0.0)
                .h(ROW_HEIGHT - 2.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(6.0)
                .fill(if i == selected {
                    k.c.hover
                } else {
                    Color::TRANSPARENT
                })
                .child(mark)
                .child(
                    text(&m.name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .children((!hint.is_empty()).then(|| {
                    text(hint)
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .px(4.)
                        .radius(4.)
                        .fill(k.c.layer_02)
                        .truncate()
                }))
                .children(
                    (!m.id.is_empty() && !matches!(live(s).models.filter, Filter::Connection(_)))
                        .then(|| {
                            text(&m.connection)
                                .font(k.ty.small)
                                .color(k.c.text_muted)
                                .truncate()
                                .max_w(100.0)
                                .min_w(0.0)
                        }),
                )
                .child(
                    icon(k.glyph.check_small, 13.0)
                        .color(k.c.text_accent)
                        .opacity(if Some(m.id.as_str()) == current {
                            1.0
                        } else {
                            0.0
                        }),
                ),
        )
        .role("button")
        .label(&m.name)
        .description(format!("{} · {} · {}", m.company, m.connection, m.context))
        .help(if m.id.is_empty() {
            m.connection.clone()
        } else {
            format!(
                "{}\n{}{}",
                m.connection,
                m.id,
                if m.context.is_empty() {
                    String::new()
                } else {
                    format!("\n{}", m.context)
                }
            )
        })
        .disabled(!m.available)
        .focusable(m.available)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .opacity(if m.available { 1.0 } else { 0.55 })
        .on_press(move |s: &mut Workspace| choose(s, &tab, &id));
    let choice = if matches!(source, Source::Boat(..)) {
        choice.key(if m.id.is_empty() {
            "vm-model-default".into()
        } else {
            format!("vm-model-item-{}", m.id)
        })
    } else {
        choice
    };
    let mut entry = row()
        .w_full()
        .h(ROW_HEIGHT)
        .gap(2.0)
        .center_y()
        .hover_group()
        .child(choice);
    if !m.id.is_empty() {
        let id = m.id.clone();
        let tab = source.clone();
        let favorite_key = format!("model-favorite-{i}");
        let visible =
            m.favorite || i == selected || live(s).focus_key.as_deref() == Some(&favorite_key);
        entry = entry.child(
            crate::quiet_button(
                if m.favorite { &STAR_FILLED } else { &STAR },
                if m.favorite {
                    "Remove favourite"
                } else {
                    "Favourite model"
                },
            )
            .on_press(move |s: &mut Workspace| favorite(s, &tab, &id))
            .build(k)
            .key(favorite_key)
            .group_opacity(if visible { 1.0 } else { 0.45 }, 1.0)
            .help(if m.favorite {
                "Remove favourite"
            } else {
                "Pin to favourites"
            }),
        );
    }
    entry
}

fn view(s: &Workspace, k: &Kit, owner: &Owner, source: &Source) -> (El, f32) {
    let l = live(s);
    let current = (owner.source() == *source).then(|| owner.options(l).model.unwrap_or_default());
    let all = catalog::all(s);
    let filters = filters(s, &all, k);
    let items = Rc::new(catalog::filtered(s, all));
    let selected = selected_index(s, &items);
    let count = items.len();
    let model_count = items.iter().filter(|m| !m.id.is_empty()).count();
    let groups = items
        .iter()
        .enumerate()
        .filter(|(i, m)| m.group != Group::Default && (*i == 0 || items[*i - 1].group != m.group))
        .count();

    let height = if source.notice(&l.app).is_some() {
        MAX_HEIGHT
    } else {
        (160.0 + (count as f32 * ROW_HEIGHT + groups as f32 * GROUP_HEIGHT).max(80.0))
            .min(MAX_HEIGHT)
    };
    let kit = k.clone();
    let tab = source.clone();
    let rows = col()
        .key("model-list")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            ROW_HEIGHT,
            |_: &Workspace, i| format!("option{i}").into(),
            move |s: &Workspace, i| {
                let m = &items[i];
                let entry = model_row(s, m, i, current.as_deref(), selected, &tab, &kit);
                if m.group != Group::Default && (i == 0 || items[i - 1].group != m.group) {
                    col()
                        .w_full()
                        .child(
                            row()
                                .h(GROUP_HEIGHT)
                                .px(6.0)
                                .center_y()
                                .key(format!("model-group-{}", m.group.label()))
                                .child(
                                    text(m.group.label())
                                        .font(kit.ty.small)
                                        .color(kit.c.text_muted),
                                ),
                        )
                        .child(entry)
                } else {
                    entry
                }
            },
        );
    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .children(
            (!matches!(owner, Owner::Defaults(_) | Owner::Subagent(..)))
                .then(|| tabs(s, owner, source, k)),
        )
        .child(
            ui::field(&l.models.query, "Search models", "Search models…", k)
                .edit_menu_changed(
                    if matches!(owner, Owner::Boat { .. }) {
                        "vm-model-search"
                    } else {
                        "model-search"
                    },
                    |s| Some(&mut live_mut(s).models.query),
                    |s, tx| {
                        live_mut(s).models.selected = None;
                        live_mut(s).models.reveal = None;
                        tx.scroll_to_y("model-scroll", 0.0);
                    },
                )
                .on_input_key(key)
                .help(
                    "Search models, companies or connections · ↑↓ Navigate · ↵ Choose · Esc Close",
                ),
        )
        .child(filters);
    if let Some(error) = source.notice(&l.app) {
        body = body.child(ui::notice(
            &format!("{} catalogue", source.name()),
            error,
            k,
        ));
    }
    let body = body
        .child(if count == 0 {
            let favorites =
                l.models.filter == Filter::Favorites && l.models.query.text.trim().is_empty();
            col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(5.0)
                .child(
                    text(if favorites {
                        "No favourite models"
                    } else {
                        "No matching models"
                    })
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base),
                )
                .child(ui::caption(
                    if favorites {
                        "Star models to keep them here."
                    } else {
                        "Try another search or connection."
                    },
                    k,
                ))
        } else {
            col()
                .key("model-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows)
                .scroll_bar(k)
        })
        .child(ui::divider(k));
    let mut footer = row()
        .w_full()
        .h(24.0)
        .pl(6.0)
        .justify_between()
        .center_y()
        .child(
            ui::caption(
                format!(
                    "{model_count} {}",
                    if model_count == 1 { "model" } else { "models" }
                ),
                k,
            )
            .key("model-result-count"),
        );
    if let Owner::Session(index, scope) = owner
        && owner.source() == *source
    {
        let index = *index;
        let scope = scope.clone();
        footer = footer.child(
            ui::Button::new("Save as default")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if l.app.sessions[index].scope == scope && !l.app.sessions[index].forgotten() {
                        let options = l.app.sessions[index].options.clone();
                        l.app.edit_provider_options(&scope, |o| *o = options);
                        l.app
                            .set_default_provider_for(Some(&scope.project), scope.provider);
                    }
                })
                .build(k)
                .h(24.0)
                .px(6.0)
                .radius(5.0)
                .help("Use the current model, effort and agent for new sessions")
                .key("save-provider-defaults"),
        );
    }
    (body.child(footer), height)
}

pub(super) fn overlay(
    s: &Workspace,
    k: &Kit,
    layers: &mut Vec<El>,
    owner: &Owner,
    source: &Source,
) {
    let defaults = matches!(owner, Owner::Defaults(_) | Owner::Subagent(..));
    let anchor = owner.model_trigger();
    let window = rune::memo::window_layout("shell");
    let (body, preferred_height) = view(s, k, owner, source);
    let mut width = window.map_or(MAX_WIDTH, |r| (r[2] - 32.0).min(MAX_WIDTH));
    let height = window.map_or(preferred_height, |r| (r[3] - 16.0).min(preferred_height));
    let mut placement = if defaults {
        rune_kit::Placement::BottomStart
    } else {
        rune_kit::Placement::TopStart
    };

    if defaults
        && let Some(window) = window
        && let Some(trigger) = rune::memo::window_layout(&anchor)
        && trigger[1].max(window[3] - trigger[1] - trigger[3]) < MAX_HEIGHT + 16.0
        && trigger[0] >= MAX_WIDTH + 16.0
    {
        width = width.min(trigger[0] - 16.0);
        placement = rune_kit::Placement::Left;
    }
    layers.push(ui::popup_scrim("models-scrim", close));
    let content = col()
        .key("model-popover")
        .role("dialog")
        .label("Choose model")
        .modal(true, close)
        .focus_return(owner.editor_key())
        .w(width)
        .h(height)
        .min_h(0.0)
        .padding(8.0)
        .child(body);
    layers.push(rune_kit::popover::anchored(
        k,
        rune_kit::popover::raised(k, content, ui::POPUP_RADIUS),
        &anchor,
        placement,
        ui::POPUP_OFFSET,
    ));
}
