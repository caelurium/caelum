//! Index static labels and aliases once. Availability follows the current workspace.
use super::{Cursor, Hit, Live, Page, Target, rank};
use crate::{panels, settings};
use caelum_core::application::{Provider, Scope};
use std::{borrow::Cow, sync::LazyLock};

struct Entry {
    cursor: Cursor,
    title: &'static str,
    lower_title: String,
    category: Option<&'static str>,
    text: String,
    available: fn(&Live) -> bool,
}

pub(super) fn matches(l: &Live, query: &str) -> Vec<Hit> {
    let tokens: Vec<_> = query.split_whitespace().collect();
    let mut location = None;
    let mut hits = Vec::new();
    for entry in ENTRIES.iter() {
        if !tokens.iter().all(|token| entry.text.contains(token)) || !(entry.available)(l) {
            continue;
        }
        let page = entry.cursor.page;
        let parent = if entry.cursor.target == Target::Section {
            entry.category.unwrap_or("Settings")
        } else {
            page.label()
        };
        let detail = if page == Page::Providers {
            let location = location.get_or_insert_with(|| settings::provider_location(l));
            format!("{parent} · {location}").into()
        } else {
            Cow::Borrowed(parent)
        };
        hits.push(Hit {
            cursor: entry.cursor.clone(),
            title: Cow::Borrowed(entry.title),
            detail,
            rank: rank(page, &entry.lower_title, entry.category, query),
        });
    }
    hits
}

impl Entry {
    fn when(mut self, available: fn(&Live) -> bool) -> Self {
        self.available = available;
        self
    }
}

fn entry(page: Page, title: &'static str, target: Target, terms: &str) -> Entry {
    let category = if target == Target::Section {
        page.category()
    } else {
        None
    };
    Entry {
        cursor: Cursor { page, target },
        title,
        lower_title: title.to_lowercase(),
        category,
        text: format!("{} {title} {terms}", category.unwrap_or_default()).to_lowercase(),
        available: |_| true,
    }
}

fn section(page: Page, terms: &str) -> Entry {
    entry(page, page.label(), Target::Section, terms)
}

fn control(key: &'static str) -> Target {
    Target::Key {
        scroll: key,
        focus: key,
    }
}

fn project_open(l: &Live) -> bool {
    l.panels.settings_project.is_some()
}

fn scope(l: &Live) -> Option<Scope> {
    Some(Scope {
        project: settings::provider_project(l)?,
        provider: settings::settings_provider(l),
    })
}

fn default_provider_choice(l: &Live) -> bool {
    l.app
        .selectable_providers(l.panels.settings_project.as_deref())
        .len()
        > 1
}

fn codex_remote_permissions(l: &Live) -> bool {
    settings::settings_provider(l) == Provider::Codex
        && l.panels
            .settings_project
            .as_deref()
            .and_then(caelum_core::remote::native::checkout_id)
            .is_some()
}

fn opencode_project(l: &Live) -> bool {
    project_open(l) && settings::settings_provider(l) == Provider::OpenCode
}

fn opencode_subagents(l: &Live) -> bool {
    scope(l).is_some_and(|scope| {
        scope.provider == Provider::OpenCode && l.app.choices.contains_key(&scope)
    })
}

fn selected_model(l: &Live) -> bool {
    scope(l)
        .and_then(|scope| l.app.provider_options(&scope))
        .is_some_and(|options| options.model.is_some())
}

static ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    use Page::*;
    use Target::{AppearanceAction, Key, Row};

    vec![
        section(Appearance, "look visual interface"),
        entry(
            Appearance,
            "System",
            control("theme-system"),
            "appearance theme mode automatic follow system",
        ),
        entry(
            Appearance,
            "Light",
            control("theme-light"),
            "appearance theme mode",
        ),
        entry(
            Appearance,
            "Dark",
            control("theme-dark"),
            "appearance theme mode",
        ),
        entry(
            Appearance,
            "Light theme family",
            control("Light theme-trigger"),
            "appearance theme family light mode colour color scheme caelum vercel linear catppuccin nord tokyo night translucent",
        ),
        entry(
            Appearance,
            "Dark theme family",
            control("Dark theme-trigger"),
            "appearance theme family dark mode colour color scheme caelum vercel linear catppuccin nord tokyo night translucent",
        ),
        entry(
            Appearance,
            "Accent colour",
            Row("accent-theme"),
            "appearance accent color violet blue teal green amber rose",
        ),
        entry(
            Appearance,
            "Compact density",
            control("density-compact"),
            "appearance density transcript spacing compact tight",
        ),
        entry(
            Appearance,
            "Comfortable density",
            control("density-comfortable"),
            "appearance density transcript spacing comfortable balanced default legacy normal",
        ),
        entry(
            Appearance,
            "Relaxed density",
            control("density-relaxed"),
            "appearance density transcript spacing relaxed roomy",
        ),
        entry(
            Appearance,
            "UI font",
            control("ui-font-field"),
            "appearance fonts typeface interface ui system family",
        ),
        entry(
            Appearance,
            "Code font",
            control("code-font-field"),
            "appearance fonts code monospace typeface mono family",
        ),
        entry(
            Appearance,
            "Contrast",
            Row("contrast-default"),
            "appearance soft default high",
        ),
        entry(
            Appearance,
            "Translucent sidebar",
            Row("translucent-sidebar-switch"),
            "appearance transparency blur sidebar",
        ),
        entry(
            Appearance,
            "Home background",
            control("home-bg-default"),
            "appearance home background gradient",
        ),
        entry(
            Appearance,
            "Sidebar sessions",
            Row("session-scope-all"),
            "appearance sidebar sessions scope all projects current project",
        ),
        entry(
            Appearance,
            "Group tool calls and thoughts",
            Row("group-tool-calls-switch"),
            "appearance transcript activity grouping tools reads reasoning collapse fold expand steps summary",
        ),
        entry(
            Appearance,
            "Peaceful mode",
            Row("peaceful-mode-switch"),
            "appearance peaceful hide tool calls reasoning",
        ),
        entry(
            Appearance,
            "Dim inactive split pane",
            Row("dim-inactive-split-switch"),
            "appearance split pane fade unfocused dim",
        ),
        entry(
            Appearance,
            "Copy JSON",
            AppearanceAction("appearance-copy"),
            "appearance export copy json theme",
        ),
        entry(
            Appearance,
            "Import theme JSON",
            AppearanceAction("appearance-import"),
            "appearance import theme json appearance share load",
        ),
        entry(
            Appearance,
            "Reset appearance",
            AppearanceAction("appearance-reset"),
            "appearance reset defaults theme accent density fonts contrast",
        ),
        entry(
            Appearance,
            "Restore settings defaults",
            control("settings-restore-defaults"),
            "settings restore defaults reset all preferences",
        ),
        section(Providers, "connection model agent cli"),
        entry(
            Providers,
            "Provider scope",
            control("provider-scope-trigger"),
            "providers local machine ssh remote checkout vm",
        )
        .when(settings::scope::can_switch),
        entry(
            Providers,
            "Diagnose provider connection",
            control("provider-diagnose"),
            "diagnostics checkout authentication login version timeout",
        )
        .when(project_open),
        entry(
            Providers,
            "Default for new sessions",
            Row("default-provider-trigger"),
            "providers default new sessions codex opencode antigravity pi",
        )
        .when(default_provider_choice),
        entry(
            Providers,
            "Model",
            Row("settings-model-trigger"),
            "providers default model",
        )
        .when(project_open),
        entry(
            Providers,
            "Session titles and progress",
            Row("settings-focus-model-trigger"),
            "providers session title progress summary background model",
        )
        .when(project_open),
        entry(
            Providers,
            "Reasoning effort",
            Row("Default effort-trigger"),
            "providers effort reasoning model default",
        )
        .when(project_open),
        entry(
            Providers,
            "Permissions",
            Row("Default remote permissions-trigger"),
            "providers permissions approval sandbox codex remote vm ssh",
        )
        .when(codex_remote_permissions),
        entry(
            Providers,
            "Agent",
            Row("Default agent-trigger"),
            "providers agent default build plan",
        )
        .when(opencode_project),
        entry(
            Providers,
            "Orchestrator subagent",
            Row("settings-orchestrator-switch"),
            "providers subagent orchestrator parallel workers",
        )
        .when(opencode_subagents),
        entry(
            Providers,
            "Subagent models",
            control("settings-subagent-models"),
            "providers subagents models effort",
        )
        .when(opencode_subagents),
        entry(
            Providers,
            "Favourite model",
            control("favorite-model"),
            "providers favourite favorite star model",
        )
        .when(selected_model),
        entry(
            Providers,
            "Reset provider defaults",
            control("reset-provider-defaults"),
            "providers reset defaults",
        )
        .when(project_open),
        section(Remote, "ssh host folder checkout vm boat connected"),
        entry(
            Remote,
            "Add SSH machine",
            control("add-ssh-machine"),
            "remote machine add host alias destination port",
        ),
        entry(
            Remote,
            "Boat account",
            control("boat-api-key"),
            "remote boat sign in with boat api key credential connection oauth change disconnect",
        ),
        entry(
            Remote,
            "Create VM",
            control("settings-create-vm"),
            "remote create machine vm boat",
        )
        .when(|l| !l.panels.has_route(panels::Screen::VmSetup)),
        section(Worktrees, "checkout storage cleanup"),
        entry(
            Worktrees,
            "Local clone directory",
            control("projects-directory-browse"),
            "git clone projects root folder repository",
        ),
        entry(
            Worktrees,
            "Storage directory",
            control("worktree-directory-field"),
            "worktrees storage directory folder location",
        ),
        entry(
            Worktrees,
            "Stale threshold",
            Row("worktree-idle-7"),
            "worktrees stale idle days badge",
        ),
        entry(
            Worktrees,
            "Reset worktrees",
            control("reset-worktrees"),
            "worktrees reset defaults stale cleanup",
        ),
        entry(
            Worktrees,
            "Weekly cleanup",
            Row("weekly-worktree-cleanup"),
            "worktrees weekly cleanup merged prune",
        ),
        section(
            Automations,
            "scheduled tasks cron triggers runs inbox manage storage",
        ),
        section(Notifications, "alerts sounds background always off"),
        entry(
            Notifications,
            "When to notify",
            Row("notification-background"),
            "notifications mode off background always",
        ),
        entry(
            Notifications,
            "Notification volume",
            Key {
                scroll: "settings-notification-volume",
                focus: "notification-volume-50",
            },
            "notifications volume sound mute percentage",
        ),
        entry(
            Notifications,
            "Test sound",
            control("test-sound"),
            "notifications test sound volume",
        )
        .when(|l| l.app.preferences.sound_volume > 0),
        entry(
            Notifications,
            "Reset notifications",
            control("reset-notifications"),
            "notifications reset defaults sound modes",
        ),
        entry(
            Notifications,
            "Background shell completions",
            Row("background-shells-switch"),
            "notifications background shells commands completions",
        ),
        entry(
            Notifications,
            "Approvals and questions needing input",
            Row("input-needed-switch"),
            "notifications approvals questions input needed",
        ),
        section(About, "version platform licence license source"),
        entry(
            About,
            "Version",
            control("about-summary"),
            "about version build platform apple silicon intel arm64 x64",
        ),
        entry(
            About,
            "Source code",
            control("about-repository"),
            "about source code repository github",
        ),
        entry(
            About,
            "Release notes",
            control("about-releases"),
            "about release notes changelog",
        ),
        entry(
            About,
            "MIT licence",
            control("about-licence"),
            "about mit licence license",
        ),
        entry(
            About,
            "Import preferences",
            Row("import-settings"),
            "about import preferences legacy json settings",
        ),
        entry(
            About,
            "Workspace recovery",
            Row("workspace-recovery"),
            "about workspace recovery backup restore snapshot export import json",
        ),
        entry(
            About,
            "Check for updates",
            control("check-updates"),
            "about updates check download release",
        ),
        entry(
            About,
            "Copy app details",
            control("copy-app-details"),
            "about copy details version platform",
        ),
    ]
});
