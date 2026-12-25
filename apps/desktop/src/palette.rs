//! Global command palette (`⌘K`) for jumping to sessions, projects, worktrees, settings, and actions.
pub(crate) mod clone;
mod density;
pub(crate) mod destinations;
mod entry;
mod execute;
mod inspector;
mod monitor;
mod projects;
mod sessions;
mod splits;

use entry::title_rank;
use execute::execute;
pub(crate) use splits::choose_split;

use crate::{
    Workspace,
    live::{live, live_mut},
    settings::Page as SettingsPage,
    split::SplitOrientation,
    ui,
};
use caelum_core::application::{FeedSession, Provider};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Kit, ScrollBar};

pub struct State {
    pub query: TextEdit,
    active: Option<(Section, Action)>,
    destination: Option<destinations::Choice>,
    mode: Mode,
}

enum Mode {
    Clone(Box<clone::Form>),
    Commands,
    Split(SplitOrientation),
    NewSession,
    Projects(destinations::picker::Picker),
}

impl State {
    fn new(mode: Mode) -> Self {
        let mut query = TextEdit::new("");
        query.focused = true;
        Self {
            query,
            active: None,
            destination: None,
            mode,
        }
    }

    pub(crate) fn shows_destinations(&self) -> bool {
        matches!(self.mode, Mode::NewSession | Mode::Projects(_))
    }

    pub(crate) fn title(&self) -> &'static str {
        match self.mode {
            Mode::Clone(_) => "Clone repository",
            Mode::Split(SplitOrientation::Horizontal) => "Open below",
            Mode::Split(SplitOrientation::Vertical) => "Open to the right",
            _ => "Command palette",
        }
    }

    fn current(&self, entries: &[Entry]) -> Option<usize> {
        match &self.active {
            None => (!entries.is_empty()).then_some(0),
            Some((section, action)) => entries
                .iter()
                .position(|e| e.section == *section && e.action == *action),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Commands,
    Sessions,
    Projects,
    PullRequests,
    Settings,
}

impl Section {
    const fn label(self) -> &'static str {
        match self {
            Self::Commands => "Commands",
            Self::Sessions => "Sessions",
            Self::Projects => "Projects & Worktrees",
            Self::PullRequests => "Pull requests",
            Self::Settings => "Settings",
        }
    }
}

#[derive(Clone, Copy)]
enum BadgeTone {
    Accent,
    Muted,
}

#[derive(Clone, PartialEq, Eq)]
enum Action {
    NewSession,
    NewGeneralSession,
    AttachToProject(usize),
    Launcher,
    Home,
    Overview,
    PullRequests,
    Settings(SettingsPage),
    Worktrees,
    Automations,
    ToggleSidebar,
    ToggleInspector,
    TogglePeacefulMode,
    Density(caelum_core::application::TranscriptDensity),
    Files,
    Changes,
    Terminal,
    Runner,
    ChooseSplit(SplitOrientation),
    RotateSplit,
    ToggleSplitOrientation,
    CloseSplit,
    OpenProject,
    Clone,
    ChooseModel,
    Timeline,
    Checkpoints,
    Usage,
    Stats,
    Monitor(Option<caelum_core::application::MonitorKind>),
    ProviderSessions,
    Fork,
    Rename,
    SideQuestion(usize),
    SelectSession(FeedSession),
    SelectCheckout(String),
    VmChatGptLogin(String),
    Review { project: String, url: String },
}

struct Entry {
    section: Section,
    title: String,
    detail: String,
    shortcut: Option<&'static str>,
    badge: Option<(&'static str, BadgeTone)>,
    search: String,
    action: Action,
}

impl Entry {
    fn new(
        section: Section,
        title: impl Into<String>,
        detail: impl Into<String>,
        shortcut: Option<&'static str>,
        badge: Option<(&'static str, BadgeTone)>,
        keywords: &str,
        action: Action,
    ) -> Self {
        let title = title.into();
        let detail = detail.into();
        let search = format!("{} {} {}", title, detail, keywords).to_lowercase();
        Self {
            section,
            title,
            detail,
            shortcut,
            badge,
            search,
            action,
        }
    }
}

pub fn open(s: &mut Workspace) {
    crate::context::close(s);
    let l = live_mut(s);
    l.panels.open_palette(State::new(Mode::Commands));
}

fn new_sessions(entries: &mut Vec<Entry>) {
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

fn commands(s: &Workspace, entries: &mut Vec<Entry>) {
    let l = live(s);
    let composer = crate::split::composer_target(l);
    let active_session = composer
        .or(l.app.selected)
        .and_then(|i| l.app.sessions.get(i));
    let has_project = l.app.active_project.is_some();
    let provider = active_session.map(|sess| sess.scope.provider);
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
            "Sessions, worktrees, activity and usage",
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
        "Inspect token usage, cost, and activity history",
        None,
        "tokens cost metrics stats",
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
    if active_session.is_some() && provider_available {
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
        if matches!(provider, Some(Provider::OpenCode | Provider::Antigravity)) {
            entries.push(Entry::cmd(
                "Usage",
                "Check provider subscription allowances and reset windows",
                None,
                "quota limits allowance",
                Action::Usage,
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

fn settings(entries: &mut Vec<Entry>) {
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

fn build_entries(s: &Workspace, state: &State) -> (Vec<Entry>, usize) {
    let l = live(s);
    let trimmed = state.query.text.trim().to_lowercase();
    let split = matches!(state.mode, Mode::Split(_));
    let mut entries = Vec::new();
    if split {
        entries.push(Entry::cmd(
            "Overview",
            "Open the workspace dashboard",
            None,
            "overview dashboard",
            Action::Overview,
        ));
    } else {
        new_sessions(&mut entries);
    }
    let more = sessions::append(l, &trimmed, split, &mut entries);
    if !split {
        commands(s, &mut entries);
    }
    projects::append_entries(l, split, &mut entries);
    projects::append_vm_login(l, &mut entries);
    if !split {
        settings(&mut entries);
    }
    if !trimmed.is_empty() {
        let tokens: Vec<_> = trimmed.split_whitespace().collect();
        entries.retain(|entry| {
            entry.section == Section::Sessions
                || tokens.iter().all(|tok| entry.search.contains(tok))
        });
    }
    if (!split && !trimmed.is_empty())
        || (matches!(state.mode, Mode::Split(SplitOrientation::Vertical))
            && SplitOrientation::Vertical.fits(l.window_width.get()))
    {
        projects::pull_requests(l, &trimmed, &mut entries);
    }
    if trimmed.is_empty() {
        return (entries, 0);
    }
    entries
        .sort_by_cached_key(|entry| (title_rank(&entry.title, &trimmed), entry.section as usize));
    (entries, more)
}

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(state) = live(s).panels.palette() else {
        return false;
    };
    if matches!(state.mode, Mode::Clone(_)) {
        return clone::key(s, ev, tx);
    }
    if state.shows_destinations() {
        return destinations::on_key(s, ev, tx);
    }
    if !matches!(ev.key, Key::Up | Key::Down | Key::Enter)
        || (ev.key == Key::Enter && tx.focused().is_some_and(|key| key != "palette-search"))
    {
        return false;
    }
    let (entries, _) = build_entries(s, state);
    let count = entries.len();
    if count == 0 {
        return true;
    }
    let current = state.current(&entries);
    let next = match ev.key {
        Key::Down => current.map_or(0, |i| (i + 1) % count),
        Key::Up => (current.unwrap_or(0) + count - 1) % count,
        Key::Enter => {
            if !tx.key_repeat()
                && let Some(i) = current
            {
                let action = entries[i].action.clone();
                if ev.mods.shift
                    && matches!(state.mode, Mode::Commands)
                    && let Some(orientation) = splits::shortcut(live(s), &action)
                {
                    splits::open(s, action, orientation, tx);
                } else {
                    execute(s, tx, action);
                }
            }
            return true;
        }
        _ => return false,
    };
    let entry = &entries[next];
    live_mut(s).panels.palette_mut().unwrap().active = Some((entry.section, entry.action.clone()));
    tx.focus("palette-search", false);
    tx.scroll_center_in_instant("palette-scroll", format!("palette-item-{next}"));
    true
}

pub fn view(s: &Workspace, k: &Kit) -> El {
    let Some(state) = live(s).panels.palette() else {
        return col();
    };
    if let Mode::Clone(form) = &state.mode {
        return clone::view(state, form, k);
    }
    if state.shows_destinations() {
        return destinations::view(s, k, state);
    }
    let (entries, more) = build_entries(s, state);
    let count = entries.len();
    let active = state.current(&entries);
    let split = matches!(state.mode, Mode::Split(_));
    let browsing = state.query.text.trim().is_empty();
    let can_split =
        !split && active.is_some_and(|i| splits::shortcut(live(s), &entries[i].action).is_some());

    let mut list = col()
        .w_full()
        .gap(2.0)
        .key("palette-list")
        .role("list")
        .focus_group();
    let mut last_section: Option<Section> = None;
    for (idx, entry) in entries.into_iter().enumerate() {
        if last_section != Some(entry.section)
            && !(browsing && idx == 0 && entry.section == Section::Commands)
        {
            let label = if browsing && entry.section == Section::Sessions {
                "Recent sessions"
            } else {
                entry.section.label()
            };
            list = list.child(
                text(label)
                    .font(k.ty.small)
                    .color(k.c.text_faint)
                    .px(10.0)
                    .pt(if last_section.is_some() { 8.0 } else { 2.0 })
                    .pb(2.0),
            );
        }
        last_section = Some(entry.section);
        let selected = Some(idx) == active;
        let action = entry.action;
        let badge = entry.badge.map(|(label, tone)| {
            let color = match tone {
                BadgeTone::Accent => k.c.text_accent,
                BadgeTone::Muted => k.c.text_muted,
            };
            text(label)
                .font(k.ty.small)
                .color(color)
                .px(6.0)
                .py(1.0)
                .radius(4.0)
                .fill(k.c.layer_02)
        });
        let shortcut = entry.shortcut.map(|sc| {
            text(ui::shortcut(sc))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .px(6.0)
                .py(1.0)
                .radius(4.0)
                .fill(k.c.layer_02)
                .border(1.0, k.c.border_base)
                .a11y_hidden()
        });
        let row_el = k
            .interactive(
                row()
                    .w_full()
                    .min_h(32.0)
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
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                row()
                                    .w_full()
                                    .center_y()
                                    .gap(8.0)
                                    .child(
                                        text(ui::tabs::title_line(&entry.title))
                                            .font(k.ty.ui_medium)
                                            .color(k.c.text_base)
                                            .truncate()
                                            .help_when_truncated(&entry.title)
                                            .grow(1.0)
                                            .min_w(0.0),
                                    )
                                    .children(badge),
                            )
                            .children(
                                matches!(
                                    entry.section,
                                    Section::Sessions | Section::Projects | Section::PullRequests
                                )
                                .then(|| {
                                    ui::caption(&entry.detail, k)
                                        .truncate()
                                        .help_when_truncated(&entry.detail)
                                }),
                            ),
                    )
                    .children(shortcut),
            )
            .key(format!("palette-item-{idx}"))
            .role("button")
            .label(&entry.title)
            .description(&entry.detail)
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut Tx| execute(s, tx, action.clone()));
        list = list.child(row_el);
    }

    let body = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .child(ui::picker::filter(
            ui::picker::input(
                &state.query,
                "Command palette search",
                match state.mode {
                    Mode::Split(SplitOrientation::Vertical) => {
                        "Find a session, checkout or pull request…"
                    }
                    Mode::Split(SplitOrientation::Horizontal) => {
                        "Find a session, project or worktree…"
                    }
                    _ => "Find a session, project, pull request or command…",
                },
                k,
            )
            .autofocus()
            .on_input_key(on_key),
            "palette-search",
            &state.query,
            |s| live_mut(s).panels.palette_mut().map(|p| &mut p.query),
            search_changed,
            k,
        ))
        .child(ui::divider(k))
        .child(if count == 0 {
            col()
                .key("palette-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .child(
                    ui::caption("No matching results", k)
                        .key("palette-empty")
                        .role("status")
                        .label("No matching results"),
                )
        } else {
            col()
                .key("palette-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list)
                .scroll_bar(k)
        });

    let count_label = match (count, more) {
        (_, 1..) => format!("{count} of {} results", count + more),
        (1, _) => "1 result".into(),
        _ => format!("{count} results"),
    };
    body.child(ui::divider(k)).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(8.0)
            .child(ui::caption(
                if count == 0 {
                    "Esc Close"
                } else if can_split {
                    "↑↓ Navigate · ↵ Open · ⇧↵ Split · Esc Close"
                } else if split {
                    "↑↓ Navigate · ↵ Split · Esc Close"
                } else {
                    "↑↓ Navigate · ↵ Open · Esc Close"
                },
                k,
            ))
            .children((count > 0).then(|| ui::caption(count_label, k))),
    )
}

fn search_changed(s: &mut Workspace, tx: &mut Tx) {
    let Some(state) = live(s).panels.palette() else {
        return;
    };
    // A refresh between typing and Enter must never substitute another result.
    let first = build_entries(s, state)
        .0
        .into_iter()
        .next()
        .map(|e| (e.section, e.action));
    if matches!(state.mode, Mode::Commands) && clone::detect(s, tx, first.is_some()) {
        return;
    }
    live_mut(s).panels.palette_mut().unwrap().active = first;
    tx.scroll_to_instant("palette-scroll", 0.0, 0.0);
}
