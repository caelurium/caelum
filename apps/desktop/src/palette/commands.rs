//! Commands available in the current workspace and settings pages.
use super::{Action, BadgeTone, Entry, Section, SettingsPage, density, inspector, monitor, splits};
use crate::{Workspace, live::live};

pub(super) fn new_sessions(entries: &mut Vec<Entry>) {
    entries.extend([
        Entry::cmd(
            "New session",
            "Start a fresh conversation in the current project",
            Some("⌘N"),
            "create chat conversation draft",
            Action::NewSession,
        ),
        Entry::cmd(
            "New session in…",
            "Choose a project, worktree, or remote machine",
            Some("⇧⌘N"),
            "launcher start checkout vm ssh worktree",
            Action::Launcher,
        ),
        Entry::cmd(
            "New chat",
            "Start a chat without a project (attach one later)",
            None,
            "general unbound scratch chat no project",
            Action::NewGeneralSession,
        ),
    ]);
}

pub(super) fn append(s: &Workspace, entries: &mut Vec<Entry>) {
    let l = live(s);
    let composer = crate::split::composer_target(l);
    let active_session = composer
        .or(l.app.selected)
        .and_then(|i| l.app.sessions.get(i));
    let has_project = l.app.active_project.is_some();
    let provider_available = active_session.is_some_and(|sess| sess.scope.provider_available());
    let has_remote_session = active_session.is_some_and(|sess| sess.remote_id.is_some());

    entries.extend([
        Entry::cmd(
            "Home",
            "Open the home composer and project overview",
            None,
            "start dashboard",
            Action::Home,
        ),
        Entry::cmd(
            "Overview",
            "Sessions and worktrees",
            Some("⌘J"),
            "overview active conversations switcher dashboard",
            Action::Overview,
        ),
        Entry::pull_requests(),
        Entry::automations(),
        Entry::clone_repository(),
        Entry::cmd(
            "Open project…",
            "Add a local Git repository or folder to Caelum",
            Some("⌘O"),
            "folder repository add",
            Action::OpenProject,
        ),
    ]);
    if crate::panels::terminal_owner(l).is_some() {
        inspector::append_terminal(entries);
    }
    if let Some(project) = crate::checkouts::navigation_path(l)
        && l.app
            .native_checkout(project)
            .is_some_and(|c| c.ssh_machine_id().is_some())
    {
        if crate::remote::native::git_ready(l, project) {
            entries.push(Entry::cmd(
                "New worktree…",
                "Create on this SSH machine",
                None,
                "git branch checkout",
                Action::Worktrees,
            ));
        }
    } else if has_project {
        entries.push(Entry::cmd(
            "Manage worktrees",
            "Create, rename, or remove Caelum worktrees",
            None,
            "git branch checkout",
            Action::Worktrees,
        ));
    }
    if crate::panels::inspector_project(l).is_some() {
        entries.extend([
            Entry::cmd(
                "Project files",
                "Browse and search files in the current project",
                Some("⌘P"),
                "explorer tree search",
                Action::Files,
            ),
            Entry::cmd(
                "Git changes",
                "Inspect modified files and diffs in the inspector",
                None,
                "diff status review",
                Action::Changes,
            ),
        ]);
    }
    if has_project {
        entries.push(Entry::cmd(
            "Git checkpoints",
            "Inspect per-turn Git snapshots and restore checkout files",
            None,
            "checkpoint snapshot rewind restore undo diff",
            Action::Checkpoints,
        ));
        if crate::runner::active_project(s).is_some() {
            entries.push(Entry::cmd(
                "Run checkout command",
                "Run a shell command in this checkout and attach output",
                None,
                "shell test build runner",
                Action::Runner,
            ));
        }
    }
    if !l.split.is_visible(l.window_width.get())
        && let Some(i) = composer.filter(|&i| l.app.can_attach_to_project(i))
    {
        entries.push(Entry::cmd(
            "Attach session to project",
            "Attach this chat to a project or worktree",
            None,
            "attach project bind promote general chat",
            Action::AttachToProject(i),
        ));
    }
    splits::commands(l, entries);
    entries.push(Entry::cmd(
        "Statistics",
        "View usage, cost, tokens and provider limits",
        None,
        "usage tokens cost metrics stats quota limits allowance",
        Action::Stats,
    ));
    monitor::commands(entries);
    if crate::models::can_open_composer(l) {
        entries.push(Entry::cmd(
            "Choose model",
            "Switch the composer model",
            None,
            "llm reasoning effort variant",
            Action::ChooseModel,
        ));
    }
    if provider_available {
        entries.push(Entry::cmd(
            "Timeline",
            "Find a prompt or reply in this conversation",
            None,
            "history turns prompts replies bookmarks scroll",
            Action::Timeline,
        ));
        entries.push(Entry::cmd(
            "Provider sessions",
            "Browse and resume earlier conversations from this provider",
            None,
            "resume import history",
            Action::ProviderSessions,
        ));
        entries.push(Entry::cmd(
            "Fork conversation",
            "Branch a new conversation from an earlier message",
            None,
            "branch split",
            Action::Fork,
        ));
        if has_remote_session && composer.is_some() {
            entries.push(Entry::cmd(
                "Rename session",
                "Set a custom title saved with the provider",
                None,
                "title label",
                Action::Rename,
            ));
        }
        if let Some(index) = composer
            && has_remote_session
            && !l.commands.side_editors.contains_key(&index)
            && crate::questions::active(l, index).is_none()
        {
            entries.push(Entry::cmd(
                "Side question",
                "Ask a quick side question without altering the main thread",
                None,
                "btw ask aside",
                Action::SideQuestion(index),
            ));
        }
    }
    entries.push(Entry::cmd(
        if s.sidebar_visible() {
            "Hide sidebar"
        } else {
            "Show sidebar"
        },
        "Toggle the left project and session sidebar",
        Some("⌘\\"),
        "toggle sidebar navigation",
        Action::ToggleSidebar,
    ));
    inspector::append_toggle(entries, s.inspector.is_open());
    entries.push(Entry::new(
        Section::Commands,
        if l.app.preferences.peaceful_mode {
            "Disable peaceful mode"
        } else {
            "Enable peaceful mode"
        },
        "Hide tool calls and reasoning in conversations",
        None,
        l.app
            .preferences
            .peaceful_mode
            .then_some(("On", BadgeTone::Accent)),
        "peaceful quiet focus hide tool calls reasoning clean",
        Action::TogglePeacefulMode,
    ));
    density::append(entries, l.app.preferences.density);
    entries.push(Entry::cmd(
        "Settings",
        "Open workspace preferences and provider configuration",
        Some("⌘,"),
        "preferences config options",
        Action::Settings(l.panels.settings_page),
    ));
}

pub(super) fn settings(entries: &mut Vec<Entry>) {
    for page in SettingsPage::ALL {
        let (detail, keywords) = match page {
            SettingsPage::Appearance => (
                "Theme, density, and visual preferences",
                "theme dark light font ui",
            ),
            SettingsPage::Providers => (
                "Configure Codex, OpenCode, and Antigravity providers",
                "codex opencode antigravity api",
            ),
            SettingsPage::Remote => (
                "Manage Boat VMs and remote SSH checkouts",
                "boat vm ssh cloud",
            ),
            SettingsPage::Worktrees => (
                "Configure default worktree directory",
                "git checkout folder path",
            ),
            SettingsPage::Automations => continue, // Already offered as a direct command.
            SettingsPage::Notifications => (
                "Desktop alerts when sessions finish or need input",
                "alerts sound badges",
            ),
            SettingsPage::About => (
                "Version, updates, and build information",
                "version update info",
            ),
        };
        entries.push(Entry::new(
            Section::Settings,
            format!("Settings: {}", page.label()),
            detail,
            None,
            None,
            keywords,
            Action::Settings(page),
        ));
    }
}
