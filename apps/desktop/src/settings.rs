//! Settings navigation and native controls. Preferences and async work live in core.
pub(crate) mod diagnostics;
mod providers;
mod scope;
mod search;
mod sections;

pub(crate) use search::{Cursor as SearchCursor, key};

use crate::{
    Workspace,
    live::{live, live_mut},
    panels, ui,
};
use crate::{select::Select, ui::Button};
use caelum_core::application::{Preferences, Provider};
use rune::{El, ScrollSpec, col, icon, row, text};
use rune_kit::{
    Kit, ScrollBar, SelectAppearance, glyphs,
    shell::{Page as WindowPage, Toolbar},
};

pub(crate) const CONTENT_WIDTH: f32 = 760.;
pub(crate) const CONTROL_WIDTH: f32 = 232.;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Appearance,
    Notifications,
    Providers,
    Automations,
    Worktrees,
    Remote,
    About,
}

impl Page {
    pub(crate) const ALL: [Page; 7] = [
        Page::Appearance,
        Page::Notifications,
        Page::Providers,
        Page::Automations,
        Page::Worktrees,
        Page::Remote,
        Page::About,
    ];

    fn category(self) -> Option<&'static str> {
        match self {
            Self::Appearance | Self::Notifications | Self::About => None,
            Self::Providers | Self::Automations => Some("Agents"),
            Self::Worktrees => Some("Code"),
            Self::Remote => Some("Connections"),
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Providers => "Providers",
            Self::Remote => "Remote machines",
            Self::Worktrees => "Worktrees",
            Self::Automations => "Automations",
            Self::Notifications => "Notifications",
            Self::About => "About",
        }
    }

    pub(crate) fn glyph(self) -> &'static rune::Icon {
        match self {
            Self::Appearance => &crate::APPEARANCE,
            Self::Providers => &ui::SLIDERS,
            Self::Remote => &ui::SERVER,
            Self::Worktrees => &ui::BRANCH,
            Self::Automations => &crate::automations::SCHEDULE,
            Self::Notifications => &ui::BELL,
            Self::About => &crate::ORBIT,
        }
    }

    pub(crate) fn key(self) -> String {
        format!("settings-{}", self.label().to_lowercase())
    }
}

fn settings_provider(l: &crate::live::Live) -> Provider {
    let available = Provider::for_project(l.panels.settings_project.as_deref());
    let current = l.panels.settings_provider;
    if available.contains(&current) {
        current
    } else {
        available[0]
    }
}

fn settings_project(s: &Workspace) -> Option<String> {
    provider_project(live(s))
}

pub(crate) fn provider_project(l: &crate::live::Live) -> Option<String> {
    l.panels.settings_project.clone()
}

pub(crate) fn provider_location(l: &crate::live::Live) -> String {
    scope::location(l, l.panels.settings_project.as_deref())
}

fn picker_owner(s: &Workspace, route: Option<u64>, page: Page) -> bool {
    let p = &live(s).panels;
    p.route_id() == route
        && p.overlay() == Some(panels::Screen::Settings)
        && p.settings_page == page
}

pub(crate) fn open(l: &mut crate::live::Live) {
    if l.panels.overlay() != Some(panels::Screen::Settings) {
        open_to(l, l.panels.settings_page);
    }
}

pub(crate) fn open_to(l: &mut crate::live::Live, page: Page) {
    if l.panels.overlay() != Some(panels::Screen::Settings) {
        if !l.panels.directory_loaded {
            l.panels.directory = rune::TextEdit::new(&l.app.preferences.worktree_directory);
            l.panels.directory_loaded = true;
        }
        // A resize can hide the split pane that opened this Settings visit.
        l.panels.settings_origin = scope::workspace_project(l);
        l.panels
            .settings_project
            .clone_from(&l.panels.settings_origin);
        panels::open_page(l, panels::Screen::Settings);
    }
    select_page(l, page);
}

fn select_page(l: &mut crate::live::Live, page: Page) {
    l.panels.settings_page = page;
    l.panels.settings_menu = None;
    l.panels.settings_search.clear();
    l.panels.settings_search.focused = false;
    l.panels.settings_search_cursor = None;
    if page == Page::Automations {
        crate::automations::prepare(l);
    }
}

pub(crate) fn is_open(s: &Workspace) -> bool {
    s.live
        .as_ref()
        .is_some_and(|l| l.panels.route_screen() == Some(panels::Screen::Settings))
}

pub(crate) fn heading(page: Page, k: &Kit) -> El {
    row().w_full().min_h(30.).center_y().gap(8.).child(
        text(page.label())
            .font(crate::theme::section_title())
            .color(k.c.text_base)
            .role("heading")
            .min_w(0.)
            .grow(1.)
            .truncate(),
    )
}

pub(crate) use ui::{group, group_heading, group_rows};

pub(crate) fn row_key(title: &str) -> String {
    let mut key = String::from("settings-row-");
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            key.push(ch.to_ascii_lowercase());
        } else if !key.ends_with('-') {
            key.push('-');
        }
    }
    while key.ends_with('-') {
        key.pop();
    }
    key
}

pub(crate) fn setting_row(title: &str, detail: &str, control: El, k: &Kit) -> El {
    let mut label = col().grow(1.0).min_w(128.0).gap(3.0).child(
        text(title)
            .font(crate::theme::row_title(k))
            .color(k.c.text_base)
            .wrap(),
    );
    if !detail.is_empty() {
        label = label.child(ui::caption(detail, k));
    }
    row()
        .w_full()
        .min_h(54.0)
        .py(10.0)
        .flex_wrap()
        .gaps(6.0, 16.0)
        .center_y()
        .child(label)
        .child(control.min_w(CONTROL_WIDTH))
        .role("group")
        .label(title)
        .key(row_key(title))
}

pub(crate) fn window(
    s: &Workspace,
    k: &Kit,
    titlebar_inset: f32,
    layers: &mut Vec<El>,
    glass: bool,
) -> El {
    let width = navigation_width();
    let toolbar = Toolbar::new()
        .label("Settings")
        .leading(breadcrumb(s, k))
        .trailing(close_button(s, k));
    let page = WindowPage::new(surface(s, k, layers))
        .titlebar_inset(titlebar_inset)
        .past_lights((width - titlebar_inset).max(ui::workspace::GUTTER), width)
        .toolbar(toolbar)
        .flat_main(true)
        .build(&ui::workspace::shell_kit(k));
    crate::live::overlays(s, k, layers);
    panels::overlays(s, k, layers);
    crate::models::overlay(s, k, layers);
    crate::context::overlay(s, k, layers);
    crate::live::delete_confirmation(s, k, layers);
    col()
        .w_full()
        .h_full()
        .on_key(crate::keys::on_key)
        .on_secondary_press(crate::context::workspace)
        .child(crate::theme::window_tint(
            k,
            glass,
            live(s).app.preferences.translucent_sidebar,
        ))
        .child(page)
        .children(std::mem::take(layers))
}

pub fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    surface(s, k, layers)
}

fn surface(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    row()
        .key("settings-page")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(navigation(s, k))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .h_full()
                .pr(ui::workspace::GUTTER)
                .pb(ui::workspace::GUTTER)
                .child(ui::workspace::canvas(k, content(s, k, layers)).key("settings-canvas")),
        )
}

fn breadcrumb(s: &Workspace, k: &Kit) -> El {
    let p = &live(s).panels;
    let section = if p.settings_search.text.trim().is_empty() {
        p.settings_page.label()
    } else {
        "Search results"
    };
    row()
        .key("settings-breadcrumb")
        .center_y()
        .gap(8.)
        .min_w(0.)
        .shrink()
        .child(text("Settings").font(k.ty.ui).color(k.c.text_muted))
        .child(text("/").font(k.ty.ui).color(k.c.text_faint).a11y_hidden())
        .child(
            text(section)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate(),
        )
}

fn close_button(s: &Workspace, k: &Kit) -> El {
    let route = live(s).panels.route_id();
    crate::quiet_button(&glyphs::CLOSE, "Close Settings")
        .help("Close Settings · Esc")
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            if live(s).panels.route_id() == route {
                panels::back(s, tx);
            }
        })
        .build(k)
        .press_on_return()
        .key("workspace-back")
}

fn navigation_width() -> f32 {
    match rune::memo::window_layout("shell") {
        Some(r) if r[2] < 800. => 184.,
        Some(r) if r[2] < 960. => 196.,
        _ => 232.,
    }
}

fn navigation(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let page = l.panels.settings_page;
    let query = &l.panels.settings_search;
    let width = navigation_width();
    let search = ui::picker::sidebar(
        ui::picker::input(query, "Search settings", "Search settings…", k)
            .on_input_key(search::input_key),
        "settings-search",
        query,
        |s| Some(&mut live_mut(s).panels.settings_search),
        |s, tx| {
            live_mut(s).panels.settings_search_cursor = None;
            tx.scroll_to_y("settings-scroll", 0.);
        },
        k,
    )
    .key("settings-search-field");
    let mut sections = col()
        .w_full()
        .min_h(0.)
        .grow(1.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(2.0)
        .role("tablist")
        .label("Settings sections")
        .focus_group()
        .focus_follows()
        .key("settings-navigation");
    let mut category = None;
    for target in Page::ALL {
        if target.category() != category {
            category = target.category();
            sections = sections.child(match category {
                Some(title) => ui::group_heading(title, k)
                    .font(rune::TextStyle {
                        size: 11.,
                        ..k.ty.small_medium
                    })
                    .mt(12.)
                    .px(8.),
                None => ui::divider(k).mt(12.).mb(8.),
            });
        }
        let name = target.label();
        let status = match target {
            Page::Providers if scope::local_unavailable(l) => {
                Some((k.c.danger.fg, "Local provider unavailable"))
            }
            Page::Automations if crate::automations::attention_count(l) > 0 => {
                Some((k.c.warning.fg, "Runs need attention"))
            }
            _ => None,
        };
        sections = sections.child(
            k.interactive(
                row()
                    .w_full()
                    .h(34.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .hover_group()
                    .radius(6.0)
                    .fill(if page == target {
                        ui::tonal_fill(k)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(
                        icon(target.glyph(), 14.0)
                            .color(if page == target {
                                k.c.icon_base
                            } else {
                                k.c.icon_muted
                            })
                            .group_color(k.c.icon_base)
                            .a11y_hidden(),
                    )
                    .child(
                        text(name)
                            .grow(1.)
                            .min_w(0.)
                            .font(crate::theme::row_title(k))
                            .color(if page == target {
                                k.c.text_base
                            } else {
                                k.c.text_muted
                            })
                            .group_color(k.c.text_base)
                            .help_when_truncated(name)
                            .truncate(),
                    )
                    .children(status.map(|(ink, _)| ui::status_dot(ink))),
            )
            .role("tab")
            .label(name)
            .description(status.map_or("", |(_, label)| label))
            .focusable(true)
            .press_on_return()
            .focus_selected(page == target)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                if target == Page::Automations && crate::automations::active(s) {
                    return;
                }
                select_page(live_mut(s), target);
                tx.scroll_to_y("settings-scroll", 0.0);
            })
            .key(target.key()),
        );
    }
    col()
        .w(width)
        .min_w(width)
        .h_full()
        .min_h(0.0)
        .px(12.0)
        .pt(12.0)
        .gap(6.0)
        .child(search)
        .child(sections.pt(6.).scroll_bar(k))
        .child(ui::divider(k))
        .child(
            k.interactive(
                row().w_full().h(30.0).px(8.0).center_y().radius(6.0).child(
                    text("Restore defaults")
                        .font(k.ty.ui)
                        .color(k.c.text_muted)
                        .truncate(),
                ),
            )
            .role("button")
            .label("Restore defaults")
            .help("Reset settings without removing provider credentials or worktrees")
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(restore_defaults)
            .key("settings-restore-defaults"),
        )
        .child(ui::navigation::footer(l, k))
}

pub(crate) fn insets() -> (f32, f32) {
    match rune::memo::window_layout("settings-page") {
        Some(r) if r[2] >= 960. => (40., 26.),
        Some(r) if r[2] < 800. => (12., 16.),
        _ => (20., 18.),
    }
}

fn content(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let panels = &live(s).panels;
    let query = panels.settings_search.text.trim();
    let body = if query.is_empty() {
        match panels.settings_page {
            Page::Appearance => panels::appearance_settings(s, k, layers),
            Page::Providers => providers::providers(s, k, layers),
            Page::Remote => crate::remote::settings(s, k),
            Page::Worktrees => sections::worktrees(s, k),
            // The editor and run list keep their own headers outside the scroller.
            Page::Automations => return crate::automations::view(s, k, layers),
            Page::Notifications => sections::notifications(s, k),
            Page::About => sections::about(s, k),
        }
    } else {
        search::results(s, k, query)
    };
    let (x, y) = insets();
    let mut column = col()
        .key(if query.is_empty() {
            panels.settings_page.label()
        } else {
            "search"
        })
        .w_full()
        .max_w(CONTENT_WIDTH + x * 2.)
        .px(x)
        .py(y)
        .gap(12.0)
        .child(body);
    if let Some(error) = live(s).app.persistence_error() {
        column = column.child(
            ui::notice("Couldn’t save settings", error, k)
                .key("settings-save-error")
                .role("alert")
                .child(
                    Button::new("Retry save")
                        .on_press(|s: &mut Workspace| live_mut(s).app.retry_save())
                        .build(k)
                        .key("retry-settings-save")
                        .self_start(),
                ),
        );
    }
    col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .items_center()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_key_preview(|s: &mut Workspace, ev, tx| {
            (ev.key == rune::Key::Escape || ev.is_command('f'))
                && live(s).panels.settings_menu.is_none()
                && crate::on_key(s, ev, tx)
        })
        .child(column)
        .key("settings-scroll")
        .scroll_bar(k)
}

fn restore_defaults(s: &mut Workspace) {
    let defaults = Preferences::default();
    let l = live_mut(s);
    let p = &mut l.app.preferences;
    p.reset_appearance();
    p.session_scope = defaults.session_scope;
    p.notifications = defaults.notifications;
    p.notification_mode = defaults.notification_mode;
    p.sound_volume = defaults.sound_volume;
    p.background_shells = defaults.background_shells;
    p.input_needed = defaults.input_needed;
    p.worktree_idle_days = defaults.worktree_idle_days;
    p.weekly_worktree_cleanup = defaults.weekly_worktree_cleanup;
    p.context_warning_percent = defaults.context_warning_percent;
    p.context_critical_percent = defaults.context_critical_percent;
}

pub(crate) fn picker(
    s: &Workspace,
    k: &Kit,
    layers: &mut Vec<El>,
    id: &str,
    values: &[String],
    current: &str,
    change: impl Fn(&mut Workspace, &str) + Clone + 'static,
) -> El {
    picker_field(s, id, values, current, change).build(k, layers)
}

fn picker_field(
    s: &Workspace,
    id: &str,
    values: &[String],
    current: &str,
    change: impl Fn(&mut Workspace, &str) + Clone + 'static,
) -> Select {
    let menu_id = id.to_owned();
    let toggle_id = menu_id.clone();
    Select::new(id, values)
        .appearance(SelectAppearance::Field)
        .width(CONTROL_WIDTH)
        .current(Some(current))
        .label(id)
        .open(live(s).panels.settings_menu.as_deref() == Some(menu_id.as_str()))
        .on_toggle(move |s: &mut Workspace| {
            let p = &mut live_mut(s).panels;
            p.settings_menu = if p.settings_menu.as_deref() == Some(toggle_id.as_str()) {
                None
            } else {
                Some(toggle_id.clone())
            };
        })
        .on_close(|s: &mut Workspace| live_mut(s).panels.settings_menu = None)
        .on_choose(move |s: &mut Workspace, value, _| {
            change(s, value);
            live_mut(s).panels.settings_menu = None;
        })
}
