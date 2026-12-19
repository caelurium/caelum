use super::{
    Filter, Owner, Source, brand, browse,
    catalog::{self, Group, Model},
    choose, close, favorite, filter, key, selected_index,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use rune::{Color, El, Icon, ScrollSpec, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::collections::BTreeMap;

const ROW_HEIGHT: f32 = 32.0;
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

fn filters(s: &Workspace, items: &[Model], k: &Kit) -> El {
    let active = &live(s).models.filter;
    let mut connections = BTreeMap::<&str, &str>::new();
    for m in items.iter().filter(|m| !m.id.is_empty() && m.available) {
        connections.insert(&m.connection_id, &m.connection);
    }
    // Tab visits each filter; arrow keys belong to the searchable results.
    let mut rail = row()
        .gap(2.0)
        .center_y()
        .role("tablist")
        .label("Filter models")
        .child(
            ui::inline_choice("All", *active == Filter::All, k.ty.small, k)
                .key("model-filter-all")
                .on_press(|s: &mut Workspace, tx: &mut rune::Tx| filter(s, Filter::All, tx)),
        )
        .child(
            ui::inline_choice("Favourites", *active == Filter::Favorites, k.ty.small, k)
                .key("model-filter-favorites")
                .on_press(|s: &mut Workspace, tx: &mut rune::Tx| filter(s, Filter::Favorites, tx)),
        );
    if let Filter::Connection(id) = active {
        // Keep the active filter visible while the catalogue refreshes.
        connections.entry(id).or_insert(id);
    }
    for (id, name) in connections
        .iter()
        .filter(|_| connections.len() > 1 || matches!(active, Filter::Connection(_)))
    {
        let selected = *active == Filter::Connection((*id).into());
        let target = (*id).to_owned();
        rail = rail.child(
            ui::inline_choice(name, selected, k.ty.small, k)
                .key(format!("model-filter-connection-{id}"))
                .help(format!("Models available through {name}"))
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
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
            ui::inline_choice(tab.name(), selected, k.ty.small, k)
                .key(format!("model-tab-{}", tab.id()))
                .disabled(!enabled)
                .focusable(enabled)
                .opacity(if enabled { 1.0 } else { 0.5 })
                .help(format!(
                    "Browse {} models · ⌥← / ⌥→ to switch tabs",
                    tab.name()
                ))
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| browse(s, tab.clone(), tx)),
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

struct Results {
    source: Source,
    current: Option<String>,
    selected: Option<usize>,
    default_name: Option<String>,
    show_connections: bool,
}

fn model_row(s: &Workspace, m: &Model, i: usize, results: &Results, k: &Kit) -> El {
    let source = &results.source;
    let selected = Some(i) == results.selected && m.available;
    let current = results.current.as_deref() == Some(m.id.as_str());
    let id = m.id.clone();
    let mark = if m.id.is_empty() {
        icon(&ui::CHOICE, 16.0).color(k.c.text_muted).a11y_hidden()
    } else if m.brand.is_none() && m.connection_id == source.id() {
        icon(super::pill::glyph(source), 16.)
            .color(k.c.text_base)
            .a11y_hidden()
    } else {
        brand::logo(m.brand, &m.connection, 16.0, k)
    };
    let tab = source.clone();
    let connection = if m.id.is_empty() {
        results.default_name.as_deref()
    } else if !m.available {
        Some(if current {
            "Current model"
        } else {
            "Saved favourite"
        })
    } else {
        results.show_connections.then_some(m.connection.as_str())
    };
    let details = [
        m.company.as_str(),
        &m.connection,
        &m.context,
        if m.reasoning { "Thinking" } else { "" },
    ];
    let mut details: Vec<_> = details
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    details.dedup();
    let details = details.join(" · ");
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
                .fill(if selected {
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
                        .help_when_truncated(&m.name)
                        .min_w(0.0)
                        .grow(1.0),
                )
                .children(connection.map(|name| {
                    ui::caption(name, k)
                        .max_w(108.0)
                        .min_w(0.0)
                        .truncate()
                        .help_when_truncated(name)
                }))
                .children((m.reasoning && m.context.is_empty()).then(|| ui::caption("Thinking", k)))
                .children((!m.context.is_empty()).then(|| {
                    ui::metadata(m.context.trim_end_matches(" context"), k)
                        .w(42.)
                        .align(rune::Align::End)
                        .help(&m.context)
                }))
                .child(
                    icon(k.glyph.check_small, 13.0)
                        .color(k.c.text_accent)
                        .opacity(if current { 1.0 } else { 0.0 }),
                ),
        )
        .role("button")
        .label(&m.name)
        .description(&details)
        .help(if m.id.is_empty() {
            m.connection.clone()
        } else {
            format!("{details}\n{}", m.id)
        })
        .disabled(!m.available)
        .focusable(m.available)
        .focus_selected(selected)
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
        choice.key(format!("model-item-{}", m.id))
    };
    let mut entry = row()
        .w_full()
        .h(ROW_HEIGHT)
        .gap(2.0)
        .center_y()
        .hover_group()
        .child(choice);
    if !m.id.is_empty() && (m.available || m.favorite) {
        let id = m.id.clone();
        let tab = source.clone();
        let favorite_key = format!("model-favorite-{id}");
        let visible = m.favorite || selected || live(s).focus_key.as_deref() == Some(&favorite_key);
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
            .group_opacity(if visible { 1.0 } else { 0.0 }, 1.0)
            .help(if m.favorite {
                "Remove favourite"
            } else {
                "Pin to favourites"
            }),
        );
    } else {
        entry = entry.pr(26.);
    }
    entry
}

fn search(s: &Workspace, owner: &Owner, k: &Kit) -> El {
    let query = &live(s).models.query;
    let field = if matches!(owner, Owner::Boat { .. }) {
        "vm-model-search"
    } else {
        "model-search"
    };
    let input = ui::picker::input(query, "Search models", "Search models…", k)
        .on_input_key(key)
        .help("Search models, companies or connections · ↑↓ Navigate · ↵ Choose · Esc Close");
    ui::picker::filter(
        input,
        field,
        query,
        |s| Some(&mut live_mut(s).models.query),
        super::reset_results,
        k,
    )
}

fn view(s: &Workspace, k: &Kit, owner: &Owner, source: &Source) -> (El, f32) {
    let l = live(s);
    let current = (owner.source() == *source).then(|| owner.options(l).model.unwrap_or_default());
    let all = catalog::all(s);
    let filters = filters(s, &all, k);
    let default_name = source
        .default_model(&l.app)
        .filter(|_| !matches!(owner, Owner::Subagent(..) | Owner::Focus(_)))
        .and_then(|id| all.iter().find(|m| m.available && m.id == id))
        .map(|m| m.name.clone());
    // Size the picker to the catalogue, so typing never moves the field under the pointer.
    let groups = all
        .iter()
        .enumerate()
        .filter(|(i, m)| m.group != Group::Default && (*i == 0 || all[*i - 1].group != m.group))
        .count();
    let show_tabs = !matches!(
        owner,
        Owner::Defaults(_) | Owner::Focus(_) | Owner::Subagent(..)
    );
    let height = if source.notice(&l.app).is_some() {
        MAX_HEIGHT
    } else {
        let chrome = if show_tabs { 162.0 } else { 130.0 };
        (chrome + (all.len() as f32 * ROW_HEIGHT + groups as f32 * GROUP_HEIGHT).max(80.0))
            .min(MAX_HEIGHT)
    };
    let items = catalog::filtered(s, all);
    let count = items.len();
    let model_count = items.iter().filter(|m| !m.id.is_empty()).count();
    let mut routes = items.iter().filter(|m| m.available && !m.id.is_empty());
    let first = routes.next();
    let mixed = first.is_some_and(|first| routes.any(|m| m.connection_id != first.connection_id));
    let connection = first
        .filter(|m| {
            !mixed
                && m.connection != source.name()
                && !matches!(l.models.filter, Filter::Connection(_))
        })
        .map(|m| m.connection.clone());
    let current_name = items
        .iter()
        .find(|m| m.available && current.as_ref() == Some(&m.id))
        .map(|m| {
            if mixed && !m.id.is_empty() {
                format!("{} · {}", m.name, m.connection)
            } else {
                m.name.clone()
            }
        });
    let results = Results {
        source: source.clone(),
        current,
        selected: selected_index(s, &items),
        default_name,
        show_connections: mixed,
    };
    let kit = k.clone();
    let rows = col()
        .key("model-list")
        .w_full()
        .pr(8.) // Keep favourite buttons clear of the scrollbar.
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            ROW_HEIGHT,
            |_: &Workspace, i| format!("option{i}").into(),
            move |s: &Workspace, i| {
                let m = &items[i];
                let entry = model_row(s, m, i, &results, &kit);
                if m.group != Group::Default
                    && !(m.group == Group::Favorites && live(s).models.filter == Filter::Favorites)
                    && (i == 0 || items[i - 1].group != m.group)
                {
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
        .children(show_tabs.then(|| tabs(s, owner, source, k)))
        .child(search(s, owner, k))
        .child(ui::divider(k))
        .child(filters);
    if let Some(error) = source.notice(&l.app) {
        body = body.child(ui::notice(
            &format!("{} catalogue", source.name()),
            error,
            k,
        ));
    }
    let body = body.child(if count == 0 {
        let favorites =
            l.models.filter == Filter::Favorites && l.models.query.text.trim().is_empty();
        col().w_full().grow(1.0).center().child(
            text(if favorites {
                "No favourite models"
            } else {
                "No matching models"
            })
            .font(k.ty.ui_medium)
            .color(k.c.text_base),
        )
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
    });
    let mut footer = row()
        .w_full()
        .h(24.0)
        .pl(6.0)
        .center_y()
        .gap(6.)
        .child(
            ui::caption(
                format!(
                    "{model_count} {}",
                    if model_count == 1 { "model" } else { "models" }
                ),
                k,
            )
            .key("model-result-count"),
        )
        .children(connection.map(|name| {
            ui::caption(format!("· {name}"), k)
                .min_w(0.)
                .shrink()
                .truncate()
                .help_when_truncated(name)
        }))
        .child(rune::el().grow(1.));
    if !show_tabs {
        let location = crate::settings::provider_location(l);
        footer = footer.child(
            ui::caption(&location, k)
                .key("model-settings-location")
                .min_w(0.)
                .shrink()
                .truncate_middle()
                .help_when_truncated(location),
        );
    }
    if matches!(owner, Owner::Session(..))
        && let Some(name) = current_name
    {
        let help = format!(
            "{} · {name}\nUse this model, effort and agent for new sessions",
            source.name()
        );
        footer = footer.child(if owner.defaults_saved(l) {
            row()
                .pr(6.)
                .gap(4.)
                .center_y()
                .key("provider-defaults-saved")
                .role("status")
                .label(format!("{name} saved as default"))
                .help(help)
                .child(
                    icon(k.glyph.check_small, 13.)
                        .color(k.c.text_muted)
                        .a11y_hidden(),
                )
                .child(ui::caption("Saved as default", k))
        } else {
            let owner = owner.clone();
            ui::Button::new("Save as default")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| owner.save_defaults(live_mut(s)))
                .build(k)
                .h(24.0)
                .px(6.0)
                .radius(5.0)
                .help(help)
                .key("save-provider-defaults")
        });
    }
    (body.child(ui::divider(k)).child(footer), height)
}

pub(super) fn overlay(
    s: &Workspace,
    k: &Kit,
    layers: &mut Vec<El>,
    owner: &Owner,
    source: &Source,
) {
    let defaults = matches!(
        owner,
        Owner::Defaults(_) | Owner::Focus(_) | Owner::Subagent(..)
    );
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
