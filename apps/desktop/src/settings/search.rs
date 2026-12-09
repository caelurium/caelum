//! Settings search over section and control names.
use super::{Page, is_open};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use rune::{El, Key, KeyEvent, Tx, col, icon, row, text};
use rune_kit::Kit;

struct SearchEntry {
    page: Page,
    title: &'static str,
    terms: &'static str,
}

const SEARCH_ENTRIES: &[SearchEntry] = &[
    SearchEntry {
        page: Page::Appearance,
        title: "Appearance",
        terms: "appearance look visual interface",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "System",
        terms: "appearance theme mode automatic follow system",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Light",
        terms: "appearance theme mode",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dark",
        terms: "appearance theme mode",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Theme family",
        terms: "appearance colour color scheme caelum vercel linear catppuccin nord tokyo night",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Accent colour",
        terms: "appearance accent color violet blue teal green amber rose",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Density",
        terms: "appearance spacing compact default",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Contrast",
        terms: "appearance soft default high",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Translucent sidebar",
        terms: "appearance transparency blur sidebar",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Home background",
        terms: "appearance home background gradient",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Sidebar sessions",
        terms: "appearance sidebar sessions scope all projects current project",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Peaceful mode",
        terms: "appearance peaceful hide tool calls reasoning",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dim inactive split pane",
        terms: "appearance split pane fade unfocused dim",
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Copy JSON",
        terms: "appearance export copy json",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Providers",
        terms: "provider connection model agent cli",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Default provider",
        terms: "providers default new sessions codex opencode pi",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Model",
        terms: "providers default model",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Reasoning effort",
        terms: "providers effort reasoning model default",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Permissions",
        terms: "providers permissions approval sandbox codex vm",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Agent",
        terms: "providers agent default build plan",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Orchestrator subagent",
        terms: "providers subagent orchestrator parallel workers",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Subagent models",
        terms: "providers subagent models effort",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Favourite model",
        terms: "providers favourite favorite star model",
    },
    SearchEntry {
        page: Page::Providers,
        title: "Reset provider defaults",
        terms: "providers reset model effort agent permissions",
    },
    SearchEntry {
        page: Page::Remote,
        title: "Remote machines",
        terms: "remote machines vm boat checkout",
    },
    SearchEntry {
        page: Page::Remote,
        title: "Boat API key",
        terms: "remote boat api key credential connection",
    },
    SearchEntry {
        page: Page::Remote,
        title: "Connected machines",
        terms: "remote connected machines vm inventory",
    },
    SearchEntry {
        page: Page::Remote,
        title: "Create VM",
        terms: "remote create machine vm boat",
    },
    SearchEntry {
        page: Page::Remote,
        title: "Disconnect Boat",
        terms: "remote disconnect boat connection",
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Worktrees",
        terms: "worktrees checkout storage cleanup",
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Storage directory",
        terms: "worktrees storage directory folder location",
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Stale threshold",
        terms: "worktrees stale idle days badge",
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Weekly cleanup",
        terms: "worktrees weekly cleanup merged prune",
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Use default location",
        terms: "worktrees directory default location reset",
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Save directory",
        terms: "worktrees directory save storage",
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Notifications",
        terms: "notifications alerts sounds background always off",
    },
    SearchEntry {
        page: Page::Notifications,
        title: "When to notify",
        terms: "notifications mode off background always",
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Notification volume",
        terms: "notifications volume sound mute percentage",
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Test sound",
        terms: "notifications test sound volume",
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Background shell completions",
        terms: "notifications background shells commands completions",
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Approvals and questions needing input",
        terms: "notifications approvals questions input needed",
    },
    SearchEntry {
        page: Page::About,
        title: "About",
        terms: "about version platform licence license source",
    },
    SearchEntry {
        page: Page::About,
        title: "Version",
        terms: "about version build platform apple silicon intel arm64 x64",
    },
    SearchEntry {
        page: Page::About,
        title: "Source code",
        terms: "about source code repository github",
    },
    SearchEntry {
        page: Page::About,
        title: "Release notes",
        terms: "about release notes changelog",
    },
    SearchEntry {
        page: Page::About,
        title: "MIT licence",
        terms: "about mit licence license",
    },
    SearchEntry {
        page: Page::About,
        title: "Import preferences",
        terms: "about import preferences legacy json settings",
    },
    SearchEntry {
        page: Page::About,
        title: "Check for updates",
        terms: "about updates check download release",
    },
    SearchEntry {
        page: Page::About,
        title: "Copy app details",
        terms: "about copy details version platform",
    },
];

fn page_order(page: Page) -> usize {
    Page::ALL.iter().position(|p| *p == page).unwrap_or(0)
}

fn matching_entries(query: &str) -> Vec<&'static SearchEntry> {
    let trimmed = query.trim().to_lowercase();
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut entries: Vec<(usize, &'static SearchEntry)> = SEARCH_ENTRIES
        .iter()
        .enumerate()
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

fn choose_result(s: &mut Workspace, page: Page, tx: &mut Tx) {
    let l = live_mut(s);
    l.panels.settings_page = page;
    l.panels.settings_menu = None;
    l.panels.settings_search.clear();
    l.panels.settings_search.focused = false;
    l.panels.settings_search_cursor = 0;
    if page == Page::Remote && !l.fixture {
        l.app.list_machines();
        l.schedule();
    }
    tx.scroll_to_y("settings-scroll", 0.0);
    tx.focus_when_shown(page.key(), false);
}

pub(super) fn results(s: &Workspace, k: &Kit, query: &str) -> El {
    let entries = matching_entries(query);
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
            .on_press_tx(move |s: &mut Workspace, tx| choose_result(s, page, tx))
            .key(format!("settings-result-{index}")),
        );
    }
    list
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
        return false;
    }
    let entries = matching_entries(&query);
    if entries.is_empty() {
        return false;
    }
    let current = live(s)
        .panels
        .settings_search_cursor
        .min(entries.len().saturating_sub(1));
    match ev.key {
        Key::Down => {
            live_mut(s).panels.settings_search_cursor = (current + 1) % entries.len();
            true
        }
        Key::Up => {
            live_mut(s).panels.settings_search_cursor = if current == 0 {
                entries.len() - 1
            } else {
                current - 1
            };
            true
        }
        Key::Enter => {
            choose_result(s, entries[current].page, tx);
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
