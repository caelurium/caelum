use super::{
    Filter, Owner, Source, brand, browse,
    catalog::{self, Group, Model},
    choose, close, effort, favorite, filter, key, selected_index,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use rune::{Color, El, Icon, ScrollSpec, col, el, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, Switch};
use std::{collections::BTreeMap, rc::Rc};

const ROW_HEIGHT: f32 = 32.0;
const GROUP_HEIGHT: f32 = 22.0;
const LIST_WIDTH: f32 = 400.;
const RAIL_WIDTH: f32 = 44.;
const EFFORT_WIDTH: f32 = 224.;
const PICKER_WIDTH: f32 = RAIL_WIDTH + 1. + LIST_WIDTH;
const PANEL_WIDTH: f32 = 1. + EFFORT_WIDTH;
const CHROME: f32 = 94.; // Search, dividers, footer and insets.
const FILTER_HEIGHT: f32 = 26. + 6.;
const MAX_HEIGHT: f32 = CHROME + FILTER_HEIGHT + 10. * ROW_HEIGHT; // Default + ⌘1–9.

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

fn filters(s: &Workspace, items: &[Model], settings: bool, k: &Kit) -> Option<El> {
    let active = &live(s).models.filter;
    if !settings && *active == Filter::Favorites {
        return None;
    }
    let mut connections = BTreeMap::<&str, &str>::new();
    for m in items.iter().filter(|m| !m.id.is_empty() && m.available) {
        connections.insert(&m.connection_id, &m.connection);
    }
    if !settings && connections.len() < 2 && !matches!(active, Filter::Connection(_)) {
        return None;
    }
    // Tab visits each filter; arrow keys belong to the searchable results.
    let mut rail = ui::tab_list()
        .label("Filter models")
        .child(
            ui::inline_choice("All", *active == Filter::All, k.ty.small, k)
                .key("model-filter-all")
                .press_on_return()
                .on_press(|s: &mut Workspace, tx: &mut rune::Tx| filter(s, Filter::All, tx)),
        )
        .children(settings.then(|| {
            ui::inline_choice("Favourites", *active == Filter::Favorites, k.ty.small, k)
                .key("model-filter-favorites")
                .press_on_return()
                .on_press(|s: &mut Workspace, tx: &mut rune::Tx| filter(s, Filter::Favorites, tx))
        }));
    if let Filter::Connection(id) = active {
        // Keep the active filter visible while the catalogue refreshes.
        connections.entry(id).or_insert(id);
    }
    for (id, name) in connections
        .iter()
        .filter(|_| connections.len() > 1 || matches!(active, Filter::Connection(_)))
    {
        let selected = matches!(active, Filter::Connection(current) if current == *id);
        let target = (*id).to_owned();
        rail = rail.child(
            ui::inline_choice(name, selected, k.ty.small, k)
                .key(format!("model-filter-connection-{id}"))
                .press_on_return()
                .help(format!("Models available through {name}"))
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    filter(s, Filter::Connection(target.clone()), tx)
                }),
        );
    }
    Some(
        col()
            .key("model-filters")
            .w_full()
            .h(26.0)
            .scroll_x()
            .child(rail.self_start()),
    )
}

fn rail_item(glyph: &'static Icon, name: &str, selected: bool, k: &Kit) -> El {
    k.interactive(
        row()
            .size(32., 32.)
            .center()
            .radius(6.)
            .hover_group()
            .children(selected.then(|| {
                el().absolute(-5., 8.)
                    .size(2., 16.)
                    .radius(1.)
                    .fill(k.c.text_accent)
            }))
            .child(
                icon(glyph, 16.)
                    .color(if selected {
                        k.c.icon_base
                    } else {
                        k.c.icon_muted
                    })
                    .group_color(k.c.icon_base)
                    .a11y_hidden(),
            ),
    )
    .role("tab")
    .label(name)
    .press_on_return()
    .focusable(true)
    .focus_selected(selected)
    .focus_ring(1.5, -1.5, k.c.border_focus)
}

fn tabs(s: &Workspace, owner: &Owner, source: &Source, k: &Kit) -> El {
    let l = live(s);
    let favorites = l.models.filter == Filter::Favorites;
    let mut rail = col()
        .key("model-providers")
        .w(RAIL_WIDTH)
        .h_full()
        .padding(6.)
        .gap(4.0)
        .role("tablist")
        .label("Provider")
        .child(
            rail_item(
                if favorites { &STAR_FILLED } else { &STAR },
                "Favourites",
                favorites,
                k,
            )
            .key("model-filter-favorites")
            .help("Favourite models")
            .on_press(|s: &mut Workspace, tx: &mut rune::Tx| filter(s, Filter::Favorites, tx)),
        );
    for (tab, enabled) in owner.tab_states(l) {
        let selected = !favorites && &tab == source;
        rail = rail.child(
            rail_item(super::pill::glyph(&tab), tab.name(), selected, k)
                .key(format!("model-tab-{}", tab.id()))
                .disabled(!enabled)
                .focusable(enabled)
                .opacity(if enabled { 1.0 } else { 0.5 })
                .help(format!("{} · ⌥← / ⌥→", tab.name()))
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| browse(s, tab.clone(), tx)),
        );
    }
    if matches!(source, Source::Boat(..)) {
        rail = rail.child(el().grow(1.)).child(
            crate::quiet_button(&ui::REFRESH, "Refresh Boat models")
                .disabled(matches!(
                    l.app.remote.models,
                    caelum_core::remote::ModelCatalogue::Loading(_)
                ))
                .on_press(|s: &mut Workspace| live_mut(s).app.refresh_vm_models())
                .build(k)
                .self_center()
                .key("vm-model-refresh"),
        );
    }
    rail
}

struct Results {
    items: Rc<Vec<Model>>,
    selected: Option<usize>,
    default_name: Option<String>,
    shortcuts: Vec<usize>,
    favorites: bool,
}

fn model_row(s: &Workspace, i: usize, results: &Results, k: &Kit) -> El {
    let m = &results.items[i];
    let source = &m.source;
    let selected = Some(i) == results.selected && m.available;
    let qualified;
    let key = if results.favorites {
        qualified = format!("{}-{}", source.id(), m.id);
        &qualified
    } else {
        &m.id
    };
    let mark = if m.id.is_empty() {
        icon(&ui::CHOICE, 16.0).color(k.c.text_muted).a11y_hidden()
    } else if m.brand.is_none() && m.connection_id == source.id() {
        icon(super::pill::glyph(source), 16.)
            .color(k.c.text_base)
            .a11y_hidden()
    } else {
        brand::logo(m.brand, &m.connection, 16.0, k)
    };
    let route;
    let connection = if m.id.is_empty() {
        results.default_name.as_deref()
    } else if results.favorites {
        Some(if !m.available {
            source.name()
        } else if m.connection.starts_with(source.name()) {
            &m.connection
        } else {
            route = format!("{} · {}", source.name(), m.connection);
            &route
        })
    } else if !m.available {
        Some(if m.current {
            "Current model"
        } else {
            "Saved favourite"
        })
    } else {
        Some(m.connection.as_str())
    };
    let context = m.context();
    let parts = [
        source.name(),
        m.company(),
        &m.connection,
        &context,
        if m.effort_count > 0 { "Thinking" } else { "" },
    ];
    let mut details = String::with_capacity(parts.iter().map(|s| s.len() + 4).sum());
    let mut previous = "";
    for part in parts {
        if !part.is_empty() && part != previous {
            if !details.is_empty() {
                details.push_str(" · ");
            }
            details.push_str(part);
            previous = part;
        }
    }
    let shortcut = results.shortcuts.iter().position(|&row| row == i);
    let pick = results.items.clone();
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
                        .max_w(if results.favorites { 148. } else { 108. })
                        .min_w(0.0)
                        .truncate()
                        .help_when_truncated(name)
                }))
                .child(
                    icon(k.glyph.check_small, 13.0)
                        .color(k.c.text_accent)
                        .opacity(if m.current { 1.0 } else { 0.0 }),
                )
                .child(
                    ui::caption(
                        shortcut.map_or_else(String::new, |n| {
                            ui::shortcut(&format!("⌘{}", n + 1)).into_owned()
                        }),
                        k,
                    )
                    .w(if cfg!(target_os = "macos") { 22. } else { 40. })
                    .align(rune::Align::End)
                    .a11y_hidden(),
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
        .press_on_return()
        .focus_selected(selected)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .opacity(if m.available { 1.0 } else { 0.55 })
        .on_press(move |s: &mut Workspace| choose(s, &pick[i].source, &pick[i].id));
    let choice = if matches!(source, Source::Boat(..)) {
        choice.key(if m.id.is_empty() {
            "vm-model-default".into()
        } else {
            format!("vm-model-item-{key}")
        })
    } else {
        choice.key(format!("model-item-{key}"))
    };
    let choice = if m.available {
        let highlight = results.items.clone();
        choice.on_hover(move |s: &mut Workspace| {
            live_mut(s).models.selected = Some(highlight[i].key());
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
    if !m.id.is_empty() && (m.available || m.favorite) {
        let star = results.items.clone();
        let favorite_key = format!("model-favorite-{key}");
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
            .on_press(move |s: &mut Workspace| favorite(s, &star[i].source, &star[i].id))
            .build(k)
            .key(favorite_key)
            .press_on_return()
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

fn view(s: &Workspace, k: &Kit, owner: &Owner, source: &Source) -> (El, f32, f32) {
    let l = live(s);
    let settings = owner.settings();
    let starred = l.models.filter == Filter::Favorites;
    let favorites = !settings && starred;
    let all = catalog::all(s);
    let filters = filters(s, &all, settings, k);
    let notice = source.notice(&l.app).filter(|_| !favorites);
    let default_name = source
        .default_model(&l.app)
        .filter(|_| !matches!(owner, Owner::Subagent(..) | Owner::Focus(_)))
        .and_then(|id| all.iter().find(|m| m.available && m.id == id))
        .map(|m| m.name.clone());
    // Size the picker to the catalogue, so typing never moves the field under the pointer.
    let heading = move |items: &[Model], i: usize| {
        let group = &items[i].group;
        let show = match group {
            Group::Default => false,
            Group::Favorites => settings && !starred,
            Group::Company(_) => settings,
            Group::Unavailable => true,
        };
        show && (i == 0 || items[i - 1].group != *group)
    };
    let groups = (0..all.len()).filter(|&i| heading(&all, i)).count();
    let levels = all.iter().map(|m| m.effort_count).max().unwrap_or(0);
    let list_height = CHROME
        + if filters.is_some() { FILTER_HEIGHT } else { 0. }
        + if notice.is_some() { GROUP_HEIGHT } else { 0. }
        + all.len() as f32 * ROW_HEIGHT
        + groups as f32 * GROUP_HEIGHT;
    let height = if settings {
        list_height.clamp(220., 360.)
    } else {
        list_height
            .max(CHROME + levels as f32 * ROW_HEIGHT)
            .clamp(220., MAX_HEIGHT)
    };
    let items = catalog::filtered(s, all);
    let count = items.len();
    let model_count = items.iter().filter(|m| !m.id.is_empty()).count();
    let current_name = items.iter().find(|m| m.available && m.current).map(|m| {
        if !m.id.is_empty() && m.connection != m.source.name() {
            format!("{} · {}", m.name, m.connection)
        } else {
            m.name.clone()
        }
    });
    let results = Results {
        selected: selected_index(s, &items),
        default_name,
        shortcuts: l.models.shortcuts(&items).collect(),
        favorites,
        items: Rc::new(items),
    };
    let reasoning = results
        .selected
        .filter(|_| !settings)
        .and_then(|i| effort::panel(l, owner, &results.items[i], k));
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
                let entry = model_row(s, i, &results, &kit);
                if heading(&results.items, i) {
                    let m = &results.items[i];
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
        )
        .on_fully_visible_rows(|s: &mut Workspace, range| {
            let visible = &mut live_mut(s).models.visible;
            if *visible == range {
                return false;
            }
            *visible = range;
            true
        });
    let mut body = col()
        .h_full()
        .grow(1.0)
        .min_w(0.)
        .min_h(0.0)
        .padding(6.)
        .gap(6.0)
        .child(search(s, owner, k))
        .child(ui::divider(k))
        .children(filters);
    if let Some(error) = notice {
        body = body.child(
            ui::caption(error, k)
                .px(8.)
                .truncate()
                .help_when_truncated(error),
        );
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
        .child(rune::el().grow(1.));
    if current_name.is_some()
        && owner.owns(source)
        && let Some((tier, enabled)) = owner.fast_mode(l)
    {
        let owner = owner.clone();
        footer = footer.child(
            Switch::new(enabled)
                .label("Fast mode")
                .on_toggle(move |s: &mut Workspace| owner.toggle_fast_mode(live_mut(s)))
                .build(k)
                .key("model-fast-mode")
                .help(&tier.description),
        );
    }
    if settings {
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
    if let Owner::Session(_, scope) = owner
        && let Some(name) = current_name
    {
        let help = format!(
            "{} · {name}\nUse these model settings for new sessions",
            scope.provider.name()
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
    let body = body.child(ui::divider(k)).child(footer);
    let mut columns = row().w_full().h_full().min_h(0.);
    if !settings {
        columns = columns
            .child(tabs(s, owner, source, k))
            .child(ui::divider(k).w(1.).h_full());
    }
    columns = columns.child(body);
    let expanded = reasoning.is_some();
    if let Some(panel) = reasoning {
        columns = columns
            .child(ui::divider(k).w(1.).h_full())
            .child(panel.w(EFFORT_WIDTH));
    }
    // Reserve the side panel only for catalogues that can show it. Keep the
    // model rows still under the pointer while the panel opens and closes.
    let width = if settings {
        LIST_WIDTH
    } else if expanded || levels > 0 {
        PICKER_WIDTH + PANEL_WIDTH
    } else {
        PICKER_WIDTH
    };
    let content = col()
        .key("model-popover")
        .role("dialog")
        .label("Choose model")
        .modal(true, close)
        .focus_return(owner.editor_key())
        .w_full()
        .max_w(if expanded { width } else { PICKER_WIDTH })
        .h_full()
        .min_h(0.)
        .child(columns);
    (content, width, height)
}

pub(super) fn overlay(
    s: &Workspace,
    k: &Kit,
    layers: &mut Vec<El>,
    owner: &Owner,
    source: &Source,
) {
    let defaults = owner.settings();
    let anchor = owner.model_trigger();
    let window = rune::memo::window_layout("shell");
    let (content, preferred_width, preferred_height) = view(s, k, owner, source);
    let mut width = window.map_or(preferred_width, |r| (r[2] - 32.).min(preferred_width));
    let height = window.map_or(preferred_height, |r| (r[3] - 16.0).min(preferred_height));
    let mut placement = if defaults {
        rune_kit::Placement::BottomStart
    } else {
        rune_kit::Placement::TopStart
    };

    if defaults
        && let Some(window) = window
        && let Some(trigger) = rune::memo::window_layout(&anchor)
        && trigger[1].max(window[3] - trigger[1] - trigger[3]) < preferred_height + 16.0
        && trigger[0] >= LIST_WIDTH + 16.0
    {
        width = width.min(trigger[0] - 16.0);
        placement = rune_kit::Placement::Left;
    }
    layers.push(ui::popup_scrim("models-scrim", close));
    // Only the visible columns are raised.
    let frame = row()
        .w(width)
        .h(height)
        .min_h(0.)
        .child(rune_kit::popover::raised(k, content, ui::POPUP_RADIUS));
    layers.push(rune_kit::popover::anchored(
        k,
        frame,
        &anchor,
        placement,
        ui::POPUP_OFFSET,
    ));
}
