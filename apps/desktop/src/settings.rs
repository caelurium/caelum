//! Settings navigation and native controls. Preferences and async work live in core.
mod providers;
mod search;
mod sections;

pub(crate) use search::{Cursor as SearchCursor, key};

use crate::{
    Workspace,
    live::{live, live_mut},
    panels, ui,
};
use crate::{select::Select, ui::Button};
use caelum_core::{
    application::{Preferences, Provider},
    remote::native::checkout_id,
};
use rune::{El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, SelectAppearance, shell::Page as WindowPage};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Appearance,
    Providers,
    Remote,
    Worktrees,
    Notifications,
    About,
}

impl Page {
    pub(crate) const ALL: [Page; 6] = [
        Page::Appearance,
        Page::Providers,
        Page::Remote,
        Page::Worktrees,
        Page::Notifications,
        Page::About,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Providers => "Providers",
            Self::Remote => "Remote machines",
            Self::Worktrees => "Worktrees",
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
            Self::Notifications => &ui::BELL,
            Self::About => &crate::ORBIT,
        }
    }

    pub(crate) fn key(self) -> String {
        format!("settings-{}", self.label().to_lowercase())
    }
}

fn settings_provider(s: &Workspace) -> Provider {
    let available = live(s)
        .app
        .selectable_providers(settings_project(s).as_deref());
    let current = live(s).panels.settings_provider;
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

// Use the same project captured when Settings opened as the controls that write defaults.
pub(crate) fn provider_location(l: &crate::live::Live) -> String {
    let Some(project) = l
        .panels
        .settings_project
        .as_deref()
        .filter(|p| checkout_id(p).is_some())
    else {
        return "Local machine".into();
    };
    let Some(checkout) = l.app.native_checkout(project) else {
        return "Remote checkout unavailable".into();
    };
    let kind = if checkout.ssh_machine_id().is_some() {
        "SSH"
    } else {
        "VM"
    };
    let machine =
        crate::checkouts::session_machine(l, project).unwrap_or_else(|| checkout.title().into());
    let folder = checkout
        .root
        .as_deref()
        .unwrap_or(&checkout.source.repository);
    format!("Remote ({kind}) · {machine} · {folder}")
}

fn picker_owner(s: &Workspace, route: Option<u64>, page: Page) -> bool {
    let p = &live(s).panels;
    p.route_id() == route
        && p.overlay() == Some(panels::Screen::Settings)
        && p.settings_page == page
}

pub(crate) fn open(l: &mut crate::live::Live) {
    if l.panels.overlay() != Some(panels::Screen::Settings) {
        l.panels.settings_project = match l.panels.screen {
            panels::Screen::Home => l.app.home.draft.project.clone(),
            panels::Screen::Conversation if l.managed_thread() => l
                .app
                .remote
                .saved
                .selected
                .as_deref()
                .map(caelum_core::remote::native::project_key),
            _ => crate::split::composer_target(l)
                .and_then(|i| l.app.sessions.get(i))
                .map(|s| s.scope.project.clone())
                .or_else(|| l.app.active_project.clone()),
        };
        l.panels.settings_search.clear();
        l.panels.settings_search.focused = false;
        l.panels.settings_search_cursor = None;
        panels::open_page(l, panels::Screen::Settings);
    }
}

pub(crate) fn is_open(s: &Workspace) -> bool {
    s.live
        .as_ref()
        .is_some_and(|l| l.panels.route_screen() == Some(panels::Screen::Settings))
}

pub(crate) fn heading(title: &str, detail: &str, k: &Kit) -> El {
    col()
        .w_full()
        .gap(4.0)
        .pb(8.0)
        .child(
            text(title)
                .font(crate::theme::page_title())
                .color(k.c.text_base),
        )
        .children((!detail.is_empty()).then(|| ui::caption(detail, k)))
}

pub(crate) fn group_heading(title: &str, k: &Kit) -> El {
    text(title)
        .font(k.ty.small_medium)
        .color(k.c.text_muted)
        .role("heading")
}

pub(crate) fn group_rows(rows: impl IntoIterator<Item = El>, k: &Kit) -> El {
    let mut body = ui::card(k).gap(0.).py(0.).border(1., k.c.border_weak);
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            body = body.child(ui::divider(k));
        }
        body = body.child(row);
    }
    body
}

pub(crate) fn group(title: &str, rows: impl IntoIterator<Item = El>, k: &Kit) -> El {
    col()
        .w_full()
        .gap(6.)
        .child(group_heading(title, k))
        .child(group_rows(rows, k))
}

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
        .child(control.min_w(232.0))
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
    let page = WindowPage::new(surface(s, k, layers))
        .titlebar_inset(titlebar_inset)
        .leading(back_button(s, k))
        .title("Settings")
        .flat_main(true)
        .build(k);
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
        .child(crate::theme::window_tint(k, glass))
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
        .child(el().w(1.0).h_full().fill(k.c.border_weak).a11y_hidden())
        .child(content(s, k, layers))
}

fn back_button(s: &Workspace, k: &Kit) -> El {
    let route = live(s).panels.route_id();
    k.interactive(
        row()
            .h(30.0)
            .px(8.0)
            .gap(7.0)
            .center_y()
            .radius(6.0)
            .child(icon(&ui::BACK, 14.0).color(k.c.icon_muted).a11y_hidden())
            .hover_group()
            .child(
                text("Back")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_muted)
                    .group_color(k.c.text_base)
                    .truncate(),
            ),
    )
    .role("button")
    .label("Back to app")
    .help("Return to the workspace")
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
        if live(s).panels.route_id() == route {
            panels::back(s, tx);
        }
    })
    .key("workspace-back")
}

fn navigation(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let page = l.panels.settings_page;
    let query = &l.panels.settings_search;
    let compact = rune::memo::window_layout("shell").is_some_and(|r| r[2] < 960.0);
    let width = if compact { 196.0 } else { 232.0 };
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
        .gap(2.0)
        .role("tablist")
        .label("Settings sections")
        .focus_group()
        .focus_follows()
        .key("settings-navigation");
    for target in Page::ALL {
        let name = target.label();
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
                            .font(crate::theme::row_title(k))
                            .color(if page == target {
                                k.c.text_base
                            } else {
                                k.c.text_muted
                            })
                            .group_color(k.c.text_base)
                            .help_when_truncated(name)
                            .truncate(),
                    ),
            )
            .role("tab")
            .label(name)
            .focusable(true)
            .focus_selected(page == target)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                let l = live_mut(s);
                l.panels.settings_page = target;
                l.panels.settings_menu = None;
                l.panels.settings_search.clear();
                l.panels.settings_search.focused = false;
                l.panels.settings_search_cursor = None;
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
        .pb(12.0)
        .gap(6.0)
        .fill(k.c.bg_deep)
        .child(search)
        .child(sections.pt(6.0))
        .child(el().grow(1.0))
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
}

fn content(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let query = live(s).panels.settings_search.text.trim().to_owned();
    let body = if query.is_empty() {
        page_body(s, k, layers)
    } else {
        search::results(s, k, &query)
    };
    let padding = match rune::memo::window_layout("settings-page") {
        Some(r) if r[2] >= 960. => 40.,
        Some(r) if r[2] < 800. => 12.,
        _ => 24.,
    };
    let mut column = col()
        .w_full()
        .max_w(800.0)
        .px(padding)
        .py(20.0)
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

fn page_body(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    match live(s).panels.settings_page {
        Page::Appearance => panels::appearance_settings(s, k, layers),
        Page::Providers => providers(s, k, layers),
        Page::Remote => crate::remote::settings(s, k),
        Page::Worktrees => sections::worktrees(s, k),
        Page::Notifications => sections::notifications(s, k),
        Page::About => sections::about(s, k),
    }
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
        .width(232.0)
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

fn providers(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    providers::providers(s, k, layers)
}
