//! Settings search over section and control names.
use super::{Page, is_open, row_key, settings_project, settings_provider};
use crate::{
    Workspace,
    live::{live, live_mut},
    panels, ui,
};
use caelum_core::application::{Provider, Scope};
use rune::{El, Key, KeyEvent, Tx, col, icon, row, text};
use rune_kit::Kit;

#[derive(Clone, Copy)]
enum Target {
    Section,
    Row {
        focus: Option<&'static str>,
    },
    Key {
        scroll: &'static str,
        focus: &'static str,
    },
    Family {
        dark: bool,
    },
}

struct SearchEntry {
    page: Page,
    title: &'static str,
    terms: &'static str,
    target: Target,
    available: Option<fn(&Workspace) -> bool>,
}

fn project_open(s: &Workspace) -> bool {
    settings_project(s).is_some()
}

fn scope(s: &Workspace) -> Option<Scope> {
    Some(Scope {
        project: settings_project(s)?,
        provider: settings_provider(s),
    })
}

fn default_provider_choice(s: &Workspace) -> bool {
    let project = settings_project(s);
    live(s).app.selectable_providers(project.as_deref()).len() > 1
}

fn codex_vm_permissions(s: &Workspace) -> bool {
    let Some(scope) = scope(s) else {
        return false;
    };
    settings_provider(s) == Provider::Codex
        && caelum_core::remote::native::checkout_id(&scope.project).is_some()
}

fn opencode_project(s: &Workspace) -> bool {
    project_open(s) && settings_provider(s) == Provider::OpenCode
}

fn opencode_subagents(s: &Workspace) -> bool {
    let Some(scope) = scope(s) else {
        return false;
    };
    opencode_project(s)
        && live(s)
            .app
            .choices
            .get(&scope)
            .is_some_and(|choices| !choices.subagents.is_empty())
}

fn selected_model(s: &Workspace) -> bool {
    let Some(scope) = scope(s) else {
        return false;
    };
    live(s)
        .app
        .provider_options(&scope)
        .is_some_and(|options| options.model.is_some())
}

fn remote_create(s: &Workspace) -> bool {
    !live(s).panels.has_route(panels::Screen::VmSetup)
}

fn sound_enabled(s: &Workspace) -> bool {
    live(s).app.preferences.sound_volume > 0
}

const SEARCH_ENTRIES: &[SearchEntry] = &[
    SearchEntry {
        page: Page::Appearance,
        title: "Appearance",
        terms: "appearance look visual interface",
        target: Target::Section,
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "System",
        terms: "appearance theme mode automatic follow system",
        target: Target::Key {
            scroll: "theme-system",
            focus: "theme-system",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Light",
        terms: "appearance theme mode",
        target: Target::Key {
            scroll: "theme-light",
            focus: "theme-light",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dark",
        terms: "appearance theme mode",
        target: Target::Key {
            scroll: "theme-dark",
            focus: "theme-dark",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Light theme family",
        terms: "appearance theme family light mode colour color scheme caelum vercel linear catppuccin nord tokyo night",
        target: Target::Family { dark: false },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dark theme family",
        terms: "appearance theme family dark mode colour color scheme caelum vercel linear catppuccin nord tokyo night",
        target: Target::Family { dark: true },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Accent colour",
        terms: "appearance accent color violet blue teal green amber rose",
        target: Target::Row {
            focus: Some("accent-theme"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Compact density",
        terms: "appearance density transcript spacing compact tight",
        target: Target::Key {
            scroll: "density-compact",
            focus: "density-compact",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Comfortable density",
        terms: "appearance density transcript spacing comfortable balanced default legacy normal",
        target: Target::Key {
            scroll: "density-comfortable",
            focus: "density-comfortable",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Relaxed density",
        terms: "appearance density transcript spacing relaxed roomy",
        target: Target::Key {
            scroll: "density-relaxed",
            focus: "density-relaxed",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "UI font",
        terms: "appearance fonts typeface interface ui system family",
        target: Target::Key {
            scroll: "ui-font-field",
            focus: "ui-font-field",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Code font",
        terms: "appearance fonts code monospace typeface mono family",
        target: Target::Key {
            scroll: "code-font-field",
            focus: "code-font-field",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Contrast",
        terms: "appearance soft default high",
        target: Target::Row {
            focus: Some("contrast-default"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Translucent sidebar",
        terms: "appearance transparency blur sidebar",
        target: Target::Row {
            focus: Some("translucent-sidebar-switch"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Home background",
        terms: "appearance home background gradient",
        target: Target::Key {
            scroll: "home-bg-default",
            focus: "home-bg-default",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Sidebar sessions",
        terms: "appearance sidebar sessions scope all projects current project",
        target: Target::Row {
            focus: Some("session-scope-all"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Peaceful mode",
        terms: "appearance peaceful hide tool calls reasoning",
        target: Target::Row {
            focus: Some("peaceful-mode-switch"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dim inactive split pane",
        terms: "appearance split pane fade unfocused dim",
        target: Target::Row {
            focus: Some("dim-inactive-split-switch"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Copy JSON",
        terms: "appearance export copy json theme",
        target: Target::Key {
            scroll: "appearance-copy",
            focus: "appearance-copy",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Import theme JSON",
        terms: "appearance import theme json appearance share load",
        target: Target::Key {
            scroll: "appearance-import",
            focus: "appearance-import",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Reset appearance",
        terms: "appearance reset defaults theme accent density fonts contrast",
        target: Target::Key {
            scroll: "appearance-reset",
            focus: "appearance-reset",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Restore settings defaults",
        terms: "settings restore defaults reset all preferences",
        target: Target::Key {
            scroll: "settings-restore-defaults",
            focus: "settings-restore-defaults",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Providers,
        title: "Providers",
        terms: "provider connection model agent cli",
        target: Target::Section,
        available: None,
    },
    SearchEntry {
        page: Page::Providers,
        title: "Default for new sessions",
        terms: "providers default new sessions codex opencode pi",
        target: Target::Key {
            scroll: "settings-row-default-for-new-sessions",
            focus: "default-provider-trigger",
        },
        available: Some(default_provider_choice),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Model",
        terms: "providers default model",
        target: Target::Row {
            focus: Some("settings-model-trigger"),
        },
        available: Some(project_open),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Reasoning effort",
        terms: "providers effort reasoning model default",
        target: Target::Row {
            focus: Some("Default effort-trigger"),
        },
        available: Some(project_open),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Permissions",
        terms: "providers permissions approval sandbox codex vm",
        target: Target::Row {
            focus: Some("Default VM permissions-trigger"),
        },
        available: Some(codex_vm_permissions),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Agent",
        terms: "providers agent default build plan",
        target: Target::Row {
            focus: Some("Default agent-trigger"),
        },
        available: Some(opencode_project),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Orchestrator subagent",
        terms: "providers subagent orchestrator parallel workers",
        target: Target::Row {
            focus: Some("settings-orchestrator-on"),
        },
        available: Some(opencode_subagents),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Subagent models",
        terms: "providers subagent models effort",
        target: Target::Key {
            scroll: "settings-subagent-models",
            focus: "settings-subagent-models",
        },
        available: Some(opencode_subagents),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Favourite model",
        terms: "providers favourite favorite star model",
        target: Target::Key {
            scroll: "favorite-model",
            focus: "favorite-model",
        },
        available: Some(selected_model),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Reset provider defaults",
        terms: "providers reset defaults",
        target: Target::Key {
            scroll: "reset-provider-defaults",
            focus: "reset-provider-defaults",
        },
        available: Some(project_open),
    },
    SearchEntry {
        page: Page::Remote,
        title: "Remote machines",
        terms: "remote machines vm boat checkout connected",
        target: Target::Section,
        available: None,
    },
    SearchEntry {
        page: Page::Remote,
        title: "Boat API key",
        terms: "remote boat api key credential connection",
        target: Target::Key {
            scroll: "boat-api-key",
            focus: "boat-api-key",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Remote,
        title: "Create VM",
        terms: "remote create machine vm boat",
        target: Target::Key {
            scroll: "settings-create-vm",
            focus: "settings-create-vm",
        },
        available: Some(remote_create),
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Worktrees",
        terms: "worktrees checkout storage cleanup",
        target: Target::Section,
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Storage directory",
        terms: "worktrees storage directory folder location",
        target: Target::Key {
            scroll: "worktree-directory-field",
            focus: "worktree-directory-field",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Stale threshold",
        terms: "worktrees stale idle days badge",
        target: Target::Row {
            focus: Some("worktree-idle-7"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Reset worktrees",
        terms: "worktrees reset defaults stale cleanup",
        target: Target::Key {
            scroll: "reset-worktrees",
            focus: "reset-worktrees",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Weekly cleanup",
        terms: "worktrees weekly cleanup merged prune",
        target: Target::Row {
            focus: Some("weekly-worktree-cleanup"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Notifications",
        terms: "notifications alerts sounds background always off",
        target: Target::Section,
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "When to notify",
        terms: "notifications mode off background always",
        target: Target::Row {
            focus: Some("notification-background"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Notification volume",
        terms: "notifications volume sound mute percentage",
        target: Target::Key {
            scroll: "settings-notification-volume",
            focus: "notification-volume-50",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Test sound",
        terms: "notifications test sound volume",
        target: Target::Key {
            scroll: "test-sound",
            focus: "test-sound",
        },
        available: Some(sound_enabled),
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Reset notifications",
        terms: "notifications reset defaults sound modes",
        target: Target::Key {
            scroll: "reset-notifications",
            focus: "reset-notifications",
        },
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Background shell completions",
        terms: "notifications background shells commands completions",
        target: Target::Row {
            focus: Some("background-shells-switch"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Approvals and questions needing input",
        terms: "notifications approvals questions input needed",
        target: Target::Row {
            focus: Some("input-needed-switch"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "About",
        terms: "about version platform licence license source",
        target: Target::Section,
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Version",
        terms: "about version build platform apple silicon intel arm64 x64",
        target: Target::Key {
            scroll: "about-summary",
            focus: "about-summary",
        },
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Source code",
        terms: "about source code repository github",
        target: Target::Key {
            scroll: "about-repository",
            focus: "about-repository",
        },
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Release notes",
        terms: "about release notes changelog",
        target: Target::Key {
            scroll: "about-releases",
            focus: "about-releases",
        },
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "MIT licence",
        terms: "about mit licence license",
        target: Target::Key {
            scroll: "about-licence",
            focus: "about-licence",
        },
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Import preferences",
        terms: "about import preferences legacy json settings",
        target: Target::Row {
            focus: Some("import-settings"),
        },
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Check for updates",
        terms: "about updates check download release",
        target: Target::Key {
            scroll: "check-updates",
            focus: "check-updates",
        },
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Copy app details",
        terms: "about copy details version platform",
        target: Target::Key {
            scroll: "copy-app-details",
            focus: "copy-app-details",
        },
        available: None,
    },
];

fn page_order(page: Page) -> usize {
    Page::ALL.iter().position(|p| *p == page).unwrap_or(0)
}

fn matching_entries(s: &Workspace, query: &str) -> Vec<&'static SearchEntry> {
    let trimmed = query.trim().to_lowercase();
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut entries: Vec<(usize, &'static SearchEntry)> = SEARCH_ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.available.is_none_or(|available| available(s)))
        .filter(|(_, entry)| {
            let haystack = format!("{} {}", entry.title, entry.terms).to_lowercase();
            tokens.iter().all(|token| haystack.contains(token))
        })
        .collect();
    entries.sort_by_key(|(index, entry)| {
        let title = entry.title.to_lowercase();
        let rank = if title == trimmed {
            0
        } else if title.starts_with(&trimmed) {
            1
        } else if title.contains(&trimmed) {
            2
        } else {
            3
        };
        (rank, page_order(entry.page), *index)
    });
    entries.into_iter().map(|(_, entry)| entry).collect()
}

fn choose_result(s: &mut Workspace, entry: &SearchEntry, tx: &mut Tx) {
    let l = live_mut(s);
    l.panels.settings_page = entry.page;
    l.panels.settings_menu = None;
    l.panels.settings_search.clear();
    l.panels.settings_search.focused = false;
    l.panels.settings_search_cursor = 0;
    if entry.page == Page::Remote && !l.fixture {
        l.app.list_machines();
        l.schedule();
    }
    match entry.target {
        Target::Section => {
            tx.scroll_to_y("settings-scroll", 0.0);
            tx.focus_when_shown(entry.page.key(), true);
        }
        Target::Row { focus } => {
            tx.scroll_center_in("settings-scroll", row_key(entry.title));
            if let Some(focus) = focus {
                tx.focus_when_shown(focus, true);
            }
        }
        Target::Key { scroll, focus } => {
            tx.scroll_center_in("settings-scroll", scroll);
            tx.focus_when_shown(focus, true);
        }
        Target::Family { dark } => {
            let family = l.app.preferences.theme_family_for(dark).to_owned();
            let mode = if dark { "dark" } else { "light" };
            let key = if crate::theme::FAMILIES.iter().any(|(id, _)| *id == family) {
                format!("family-{mode}-{family}")
            } else {
                format!("family-{mode}-caelum")
            };
            tx.scroll_center_in("settings-scroll", key.clone());
            tx.focus_when_shown(key, true);
        }
    }
}

pub(super) fn results(s: &Workspace, k: &Kit, query: &str) -> El {
    let entries = matching_entries(s, query);
    if entries.is_empty() {
        return col()
            .w_full()
            .py(12.0)
            .child(ui::caption("No matching settings", k));
    }
    let cursor = live(s)
        .panels
        .settings_search_cursor
        .min(entries.len().saturating_sub(1));
    let mut list = col()
        .w_full()
        .gap(2.0)
        .role("list")
        .label("Settings search results")
        .focus_group()
        .key("settings-results");
    for (index, entry) in entries.into_iter().enumerate() {
        let page = entry.page;
        let selected = index == cursor;
        list = list.child(
            k.interactive(
                row()
                    .w_full()
                    .min_h(46.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(10.0)
                    .center_y()
                    .radius(6.0)
                    .fill(if selected {
                        k.c.hover
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(icon(page.glyph(), 14.0).color(k.c.icon_muted))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(entry.title)
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .truncate(),
                            )
                            .child(ui::caption(page.label(), k)),
                    ),
            )
            .role("button")
            .label(format!("{} in {}", entry.title, page.label()))
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press_tx(move |s: &mut Workspace, tx| choose_result(s, entry, tx))
            .key(format!("settings-result-{index}")),
        );
    }
    list
}

fn reveal_result(tx: &mut Tx, index: usize) {
    tx.scroll_center_in_instant("settings-scroll", format!("settings-result-{index}"));
}

pub(super) fn input_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let query = live(s).panels.settings_search.text.trim().to_owned();
    if ev.key == Key::Escape && !query.is_empty() {
        let l = live_mut(s);
        l.panels.settings_search.clear();
        l.panels.settings_search_cursor = 0;
        return true;
    }
    if query.is_empty() {
        return ev.key == Key::Escape && crate::on_key(s, ev, tx);
    }
    let entries = matching_entries(s, &query);
    if entries.is_empty() {
        return false;
    }
    let current = live(s)
        .panels
        .settings_search_cursor
        .min(entries.len().saturating_sub(1));
    match ev.key {
        Key::Down => {
            let next = (current + 1) % entries.len();
            live_mut(s).panels.settings_search_cursor = next;
            reveal_result(tx, next);
            true
        }
        Key::Up => {
            let next = if current == 0 {
                entries.len() - 1
            } else {
                current - 1
            };
            live_mut(s).panels.settings_search_cursor = next;
            reveal_result(tx, next);
            true
        }
        Key::Enter => {
            let entry = entries[current];
            choose_result(s, entry, tx);
            true
        }
        _ => false,
    }
}

pub(crate) fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !is_open(s) {
        return false;
    }
    if ev.is_command('f') {
        let l = live_mut(s);
        l.panels.settings_search.focused = true;
        tx.focus_when_shown("settings-search", true);
        tx.select_all_text("settings-search");
        return true;
    }
    false
}
