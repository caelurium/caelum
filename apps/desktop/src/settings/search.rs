//! Settings search over section names, controls and saved SSH hosts.
use super::{Page, is_open, row_key, settings_project, settings_provider};
use crate::{
    Workspace,
    live::{live, live_mut},
    panels, ui,
};
use caelum_core::application::{Provider, Scope};
use rune::{El, Key, KeyEvent, Tx, col, icon, row, text};
use rune_kit::Kit;

#[derive(Clone, PartialEq)]
enum Target {
    Section,
    Machine(String, Option<String>),
    Row(&'static str),
    AppearanceAction(&'static str),
    Key {
        scroll: &'static str,
        focus: &'static str,
    },
}

impl Target {
    const fn control(key: &'static str) -> Self {
        Self::Key {
            scroll: key,
            focus: key,
        }
    }
}

struct SearchEntry {
    page: Page,
    title: &'static str,
    terms: &'static str,
    target: Target,
    available: Option<fn(&Workspace) -> bool>,
}

const fn section(page: Page, terms: &'static str) -> SearchEntry {
    SearchEntry {
        page,
        title: page.label(),
        terms,
        target: Target::Section,
        available: None,
    }
}

fn project_open(s: &Workspace) -> bool {
    settings_project(s).is_some()
}

fn scope(s: &Workspace) -> Option<Scope> {
    Some(Scope {
        project: settings_project(s)?,
        provider: settings_provider(live(s)),
    })
}

fn default_provider_choice(s: &Workspace) -> bool {
    let project = settings_project(s);
    live(s).app.selectable_providers(project.as_deref()).len() > 1
}

fn codex_remote_permissions(s: &Workspace) -> bool {
    let Some(scope) = scope(s) else {
        return false;
    };
    scope.provider == Provider::Codex
        && caelum_core::remote::native::checkout_id(&scope.project).is_some()
}

fn opencode_project(s: &Workspace) -> bool {
    project_open(s) && settings_provider(live(s)) == Provider::OpenCode
}

fn opencode_subagents(s: &Workspace) -> bool {
    let Some(scope) = scope(s) else {
        return false;
    };
    opencode_project(s) && live(s).app.choices.contains_key(&scope)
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
    section(Page::Appearance, "look visual interface"),
    SearchEntry {
        page: Page::Appearance,
        title: "System",
        terms: "appearance theme mode automatic follow system",
        target: Target::control("theme-system"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Light",
        terms: "appearance theme mode",
        target: Target::control("theme-light"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dark",
        terms: "appearance theme mode",
        target: Target::control("theme-dark"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Light theme family",
        terms: "appearance theme family light mode colour color scheme caelum vercel linear catppuccin nord tokyo night translucent",
        target: Target::control("Light theme-trigger"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dark theme family",
        terms: "appearance theme family dark mode colour color scheme caelum vercel linear catppuccin nord tokyo night translucent",
        target: Target::control("Dark theme-trigger"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Accent colour",
        terms: "appearance accent color violet blue teal green amber rose",
        target: Target::Row("accent-theme"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Compact density",
        terms: "appearance density transcript spacing compact tight",
        target: Target::control("density-compact"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Comfortable density",
        terms: "appearance density transcript spacing comfortable balanced default legacy normal",
        target: Target::control("density-comfortable"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Relaxed density",
        terms: "appearance density transcript spacing relaxed roomy",
        target: Target::control("density-relaxed"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "UI font",
        terms: "appearance fonts typeface interface ui system family",
        target: Target::control("ui-font-field"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Code font",
        terms: "appearance fonts code monospace typeface mono family",
        target: Target::control("code-font-field"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Contrast",
        terms: "appearance soft default high",
        target: Target::Row("contrast-default"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Translucent sidebar",
        terms: "appearance transparency blur sidebar",
        target: Target::Row("translucent-sidebar-switch"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Home background",
        terms: "appearance home background gradient",
        target: Target::control("home-bg-default"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Sidebar sessions",
        terms: "appearance sidebar sessions scope all projects current project",
        target: Target::Row("session-scope-all"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Group tool calls and thoughts",
        terms: "appearance transcript activity grouping tools reads reasoning collapse fold expand steps summary",
        target: Target::Row("group-tool-calls-switch"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Peaceful mode",
        terms: "appearance peaceful hide tool calls reasoning",
        target: Target::Row("peaceful-mode-switch"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Dim inactive split pane",
        terms: "appearance split pane fade unfocused dim",
        target: Target::Row("dim-inactive-split-switch"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Copy JSON",
        terms: "appearance export copy json theme",
        target: Target::AppearanceAction("appearance-copy"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Import theme JSON",
        terms: "appearance import theme json appearance share load",
        target: Target::AppearanceAction("appearance-import"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Reset appearance",
        terms: "appearance reset defaults theme accent density fonts contrast",
        target: Target::AppearanceAction("appearance-reset"),
        available: None,
    },
    SearchEntry {
        page: Page::Appearance,
        title: "Restore settings defaults",
        terms: "settings restore defaults reset all preferences",
        target: Target::control("settings-restore-defaults"),
        available: None,
    },
    section(Page::Providers, "connection model agent cli"),
    SearchEntry {
        page: Page::Providers,
        title: "Provider scope",
        terms: "providers local machine ssh remote checkout vm",
        target: Target::control("provider-scope-trigger"),
        available: Some(|s| super::scope::can_switch(live(s))),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Diagnose provider connection",
        terms: "diagnostics checkout authentication login version timeout",
        target: Target::control("provider-diagnose"),
        available: Some(project_open),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Default for new sessions",
        terms: "providers default new sessions codex opencode antigravity pi",
        target: Target::Row("default-provider-trigger"),
        available: Some(default_provider_choice),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Model",
        terms: "providers default model",
        target: Target::Row("settings-model-trigger"),
        available: Some(project_open),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Session titles and progress",
        terms: "providers session title progress summary background model",
        target: Target::Row("settings-focus-model-trigger"),
        available: Some(project_open),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Reasoning effort",
        terms: "providers effort reasoning model default",
        target: Target::Row("Default effort-trigger"),
        available: Some(project_open),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Permissions",
        terms: "providers permissions approval sandbox codex remote vm ssh",
        target: Target::Row("Default remote permissions-trigger"),
        available: Some(codex_remote_permissions),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Agent",
        terms: "providers agent default build plan",
        target: Target::Row("Default agent-trigger"),
        available: Some(opencode_project),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Orchestrator subagent",
        terms: "providers subagent orchestrator parallel workers",
        target: Target::Row("settings-orchestrator-switch"),
        available: Some(opencode_subagents),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Subagent models",
        terms: "providers subagents models effort",
        target: Target::control("settings-subagent-models"),
        available: Some(opencode_subagents),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Favourite model",
        terms: "providers favourite favorite star model",
        target: Target::control("favorite-model"),
        available: Some(selected_model),
    },
    SearchEntry {
        page: Page::Providers,
        title: "Reset provider defaults",
        terms: "providers reset defaults",
        target: Target::control("reset-provider-defaults"),
        available: Some(project_open),
    },
    section(Page::Remote, "ssh host folder checkout vm boat connected"),
    SearchEntry {
        page: Page::Remote,
        title: "Add SSH machine",
        terms: "remote machine add host alias destination port",
        target: Target::control("add-ssh-machine"),
        available: None,
    },
    SearchEntry {
        page: Page::Remote,
        title: "Boat account",
        terms: "remote boat sign in with boat api key credential connection oauth change disconnect",
        target: Target::control("boat-api-key"),
        available: None,
    },
    SearchEntry {
        page: Page::Remote,
        title: "Create VM",
        terms: "remote create machine vm boat",
        target: Target::control("settings-create-vm"),
        available: Some(remote_create),
    },
    section(Page::Worktrees, "checkout storage cleanup"),
    SearchEntry {
        page: Page::Worktrees,
        title: "Local clone directory",
        terms: "git clone projects root folder repository",
        target: Target::control("projects-directory-browse"),
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Storage directory",
        terms: "worktrees storage directory folder location",
        target: Target::control("worktree-directory-field"),
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Stale threshold",
        terms: "worktrees stale idle days badge",
        target: Target::Row("worktree-idle-7"),
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Reset worktrees",
        terms: "worktrees reset defaults stale cleanup",
        target: Target::control("reset-worktrees"),
        available: None,
    },
    SearchEntry {
        page: Page::Worktrees,
        title: "Weekly cleanup",
        terms: "worktrees weekly cleanup merged prune",
        target: Target::Row("weekly-worktree-cleanup"),
        available: None,
    },
    section(
        Page::Automations,
        "scheduled tasks cron triggers runs inbox manage storage",
    ),
    section(Page::Notifications, "alerts sounds background always off"),
    SearchEntry {
        page: Page::Notifications,
        title: "When to notify",
        terms: "notifications mode off background always",
        target: Target::Row("notification-background"),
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
        target: Target::control("test-sound"),
        available: Some(sound_enabled),
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Reset notifications",
        terms: "notifications reset defaults sound modes",
        target: Target::control("reset-notifications"),
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Background shell completions",
        terms: "notifications background shells commands completions",
        target: Target::Row("background-shells-switch"),
        available: None,
    },
    SearchEntry {
        page: Page::Notifications,
        title: "Approvals and questions needing input",
        terms: "notifications approvals questions input needed",
        target: Target::Row("input-needed-switch"),
        available: None,
    },
    section(Page::About, "version platform licence license source"),
    SearchEntry {
        page: Page::About,
        title: "Version",
        terms: "about version build platform apple silicon intel arm64 x64",
        target: Target::control("about-summary"),
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Source code",
        terms: "about source code repository github",
        target: Target::control("about-repository"),
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Release notes",
        terms: "about release notes changelog",
        target: Target::control("about-releases"),
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "MIT licence",
        terms: "about mit licence license",
        target: Target::control("about-licence"),
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Import preferences",
        terms: "about import preferences legacy json settings",
        target: Target::Row("import-settings"),
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Workspace recovery",
        terms: "about workspace recovery backup restore snapshot export import json",
        target: Target::Row("workspace-recovery"),
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Check for updates",
        terms: "about updates check download release",
        target: Target::control("check-updates"),
        available: None,
    },
    SearchEntry {
        page: Page::About,
        title: "Copy app details",
        terms: "about copy details version platform",
        target: Target::control("copy-app-details"),
        available: None,
    },
];

fn page_order(page: Page) -> usize {
    Page::ALL.iter().position(|p| *p == page).unwrap_or(0)
}

struct Hit {
    page: Page,
    title: String,
    detail: String,
    target: Target,
}

// Dynamic targets can move or disappear while Settings is open.
pub(crate) struct Cursor(Page, Target);

fn selected(s: &Workspace, entries: &[Hit]) -> Option<usize> {
    match &live(s).panels.settings_search_cursor {
        Some(Cursor(page, target)) => entries
            .iter()
            .position(|e| e.page == *page && e.target == *target),
        None => (!entries.is_empty()).then_some(0),
    }
}

fn matching_entries(s: &Workspace, query: &str) -> Vec<Hit> {
    let trimmed = query.trim().to_lowercase();
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut entries: Vec<_> = SEARCH_ENTRIES
        .iter()
        .filter(|entry| {
            let category = if entry.target == Target::Section {
                entry.page.category().unwrap_or_default()
            } else {
                ""
            };
            let haystack = format!("{category} {} {}", entry.title, entry.terms).to_lowercase();
            tokens.iter().all(|token| haystack.contains(token))
        })
        .filter(|entry| entry.available.is_none_or(|available| available(s)))
        .map(|entry| Hit {
            page: entry.page,
            title: entry.title.into(),
            detail: {
                let parent = if entry.target == Target::Section {
                    entry.page.category().unwrap_or("Settings")
                } else {
                    entry.page.label()
                };
                if entry.page == Page::Providers {
                    format!("{parent} · {}", super::provider_location(live(s)))
                } else {
                    parent.into()
                }
            },
            target: entry.target.clone(),
        })
        .collect();
    entries.extend(
        crate::remote::matching_ssh_machines(live(s), &trimmed).map(|hit| {
            let machine = hit.machine;
            let endpoint = machine.display_address();
            let mut detail = if endpoint == machine.name {
                "SSH".into()
            } else {
                format!("SSH · {endpoint}")
            };
            if let Some(path) = hit
                .checkout
                .and_then(|id| live(s).app.remote.saved.checkouts.get(id))
                .and_then(|c| c.root.as_deref())
            {
                detail.push_str(" · ");
                detail.push_str(path);
            }
            Hit {
                page: Page::Remote,
                title: machine.name.clone(),
                detail,
                target: Target::Machine(hit.id.into(), hit.checkout.map(str::to_owned)),
            }
        }),
    );
    entries.sort_by_cached_key(|entry| {
        let title = entry.title.to_lowercase();
        let rank = if title == trimmed
            || (entry.target == Target::Section
                && entry
                    .page
                    .category()
                    .is_some_and(|name| name.eq_ignore_ascii_case(&trimmed)))
        {
            0
        } else if title.starts_with(&trimmed) {
            1
        } else if title.contains(&trimmed) {
            2
        } else {
            3
        };
        (rank, page_order(entry.page))
    });
    entries
}

fn choose_result(s: &mut Workspace, entry: &Hit, tx: &mut Tx) {
    let l = live_mut(s);
    super::select_page(l, entry.page);
    if entry.page == Page::Remote && !matches!(entry.target, Target::Machine(..)) {
        crate::remote::show_machine_list(l);
        if matches!(
            entry.target,
            Target::Key {
                focus: "boat-api-key",
                ..
            }
        ) {
            l.remote.changing_boat = true;
        }
        if matches!(
            entry.target,
            Target::Key {
                focus: "boat-api-key" | "settings-create-vm",
                ..
            }
        ) && !l.fixture
        {
            l.app.list_machines();
            l.schedule();
        }
    }
    match entry.target {
        Target::Machine(ref id, ref checkout) => {
            if checkout.is_none() {
                tx.scroll_to_y("settings-scroll", 0.);
            }
            crate::remote::show_ssh_match(s, id, checkout.as_deref());
        }
        Target::Section => {
            tx.scroll_to_y("settings-scroll", 0.0);
            tx.focus_when_shown(entry.page.key(), true);
        }
        Target::Row(focus) => {
            tx.scroll_center_in("settings-scroll", row_key(&entry.title));
            tx.focus_when_shown(focus, true);
        }
        Target::AppearanceAction(focus) => {
            l.panels.settings_menu = Some("appearance-actions".into());
            tx.scroll_to_y("settings-scroll", 0.0);
            tx.focus_when_shown(focus, true);
        }
        Target::Key { scroll, focus } => {
            tx.scroll_center_in("settings-scroll", scroll);
            tx.focus_when_shown(focus, true);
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
    let cursor = selected(s, &entries);
    let mut list = col()
        .w_full()
        .gap(2.0)
        .role("list")
        .label("Settings search results")
        .focus_group()
        .key("settings-results");
    for (index, entry) in entries.into_iter().enumerate() {
        let page = entry.page;
        let selected = Some(index) == cursor;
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
                                text(&entry.title)
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .help_when_truncated(&entry.title)
                                    .truncate(),
                            )
                            .child(
                                ui::caption(&entry.detail, k)
                                    .truncate_middle()
                                    .help_when_truncated(&entry.detail),
                            ),
                    ),
            )
            .role("button")
            .label(if entry.target == Target::Section {
                entry.title.clone()
            } else {
                format!("{} in {}", entry.title, page.label())
            })
            .description(&entry.detail)
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| choose_result(s, &entry, tx))
            .key(format!("settings-result-{index}")),
        );
    }
    list
}

fn reveal_result(tx: &mut Tx, index: usize) {
    tx.scroll_center_in_instant("settings-scroll", format!("settings-result-{index}"));
}

pub(super) fn input_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let query = live(s).panels.settings_search.text.trim();
    if ev.key == Key::Escape && !query.is_empty() {
        let l = live_mut(s);
        l.panels.settings_search.clear();
        l.panels.settings_search_cursor = None;
        return true;
    }
    if query.is_empty() {
        return ev.key == Key::Escape && crate::on_key(s, ev, tx);
    }
    if !matches!(ev.key, Key::Up | Key::Down | Key::Enter) {
        return false;
    }
    let entries = matching_entries(s, query);
    if entries.is_empty() {
        return false;
    }
    let current = selected(s, &entries);
    match ev.key {
        Key::Down | Key::Up => {
            let next = if ev.key == Key::Down {
                current.map_or(0, |i| (i + 1) % entries.len())
            } else {
                (current.unwrap_or(0) + entries.len() - 1) % entries.len()
            };
            let hit = &entries[next];
            live_mut(s).panels.settings_search_cursor = Some(Cursor(hit.page, hit.target.clone()));
            reveal_result(tx, next);
            true
        }
        Key::Enter => {
            if let Some(i) = current
                && !tx.key_repeat()
            {
                choose_result(s, &entries[i], tx);
            }
            true
        }
        _ => false,
    }
}

pub(crate) fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !is_open(s) || !ev.is_command('f') {
        return false;
    }
    live_mut(s).panels.settings_search.focused = true;
    tx.focus_when_shown("settings-search", true);
    tx.select_all_text("settings-search");
    true
}
