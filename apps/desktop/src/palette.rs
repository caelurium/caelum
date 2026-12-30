//! Global command palette (`⌘K`) for jumping to sessions, projects, worktrees, settings, and actions.
pub(crate) mod clone;
mod commands;
mod density;
pub(crate) mod destinations;
mod entry;
mod execute;
mod inspector;
mod monitor;
mod projects;
mod search;
mod sessions;
mod splits;

use entry::Entry;
use execute::execute;
pub(crate) use search::matches_terms;
use search::title_rank;
pub(crate) use splits::choose_split;

use crate::{
    Workspace,
    live::{live, live_mut},
    settings::Page as SettingsPage,
    split::SplitOrientation,
    ui,
};
use caelum_core::application::FeedSession;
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

pub fn open(s: &mut Workspace) {
    crate::context::close(s);
    let l = live_mut(s);
    l.panels.open_palette(State::new(Mode::Commands));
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
        commands::new_sessions(&mut entries);
    }
    let more = sessions::append(l, &trimmed, split, &mut entries);
    if !split {
        commands::append(s, &mut entries);
    }
    projects::append_entries(l, split, &mut entries);
    projects::append_vm_login(l, &mut entries);
    if !split {
        commands::settings(&mut entries);
    }
    if !trimmed.is_empty() {
        entries.retain(|entry| entry.matches(&trimmed));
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
    let (mut entries, _) = build_entries(s, state);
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
                let action = entries.swap_remove(i).action;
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
    let entry = entries.swap_remove(next);
    live_mut(s).panels.palette_mut().unwrap().active = Some((entry.section, entry.action));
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
                                            .help_when_truncated(entry.title.as_ref())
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
                                    ui::caption(entry.detail.as_ref(), k)
                                        .truncate()
                                        .help_when_truncated(entry.detail.as_ref())
                                }),
                            ),
                    )
                    .children(shortcut),
            )
            .key(format!("palette-item-{idx}"))
            .role("button")
            .label(entry.title.into_owned())
            .description(entry.detail.into_owned())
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
