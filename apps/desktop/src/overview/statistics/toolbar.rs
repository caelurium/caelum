use super::{Mode, refresh};
use crate::{
    Workspace,
    context::EditMenu,
    live::{Live, live, live_mut},
    quiet_button,
    select::Select,
    ui,
};
use caelum_protocol::StatsProvider;
use rune::{El, Tx, el, row, text};
use rune_kit::{Kit, glyphs};

const RANGES: [(&str, Option<u64>); 5] = [
    ("Past 24h", Some(1)),
    ("7 days", Some(7)),
    ("30 days", Some(30)),
    ("90 days", Some(90)),
    ("All", None),
];

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Menu {
    Project,
    Provider,
    Range,
}

impl Menu {
    fn key(self) -> &'static str {
        match self {
            Self::Project => "stats-project",
            Self::Provider => "stats-provider",
            Self::Range => "stats-range",
        }
    }

    fn select(self, l: &Live, options: &[impl AsRef<str>]) -> Select {
        Select::new(self.key(), options)
            .compact_menu()
            .open(l.commands.stats.menu == Some(self))
            .on_close(|s: &mut Workspace| live_mut(s).commands.stats.close_menu())
            .on_toggle(move |s: &mut Workspace| {
                let state = &mut live_mut(s).commands.stats;
                let open = state.menu != Some(self);
                state.close_menu();
                if open {
                    state.menu = Some(self);
                    if self == Self::Project {
                        state.search.clear();
                        state.search.focused = true;
                    }
                }
            })
    }
}

pub(crate) fn dismiss_menu(s: &mut Workspace, tx: &mut Tx) -> bool {
    let state = &mut live_mut(s).commands.stats;
    let Some(menu) = state.menu else { return false };
    state.close_menu();
    tx.focus_when_shown(format!("{}-trigger", menu.key()), true);
    true
}

fn project(l: &Live, k: &Kit, layers: &mut Vec<El>) -> El {
    let state = &l.commands.stats;
    let history = state
        .target
        .as_ref()
        .and_then(|p| l.app.services.checkouts.get(p))
        .map_or(&[][..], |c| c.stats_projects.as_slice());
    let selected = state.project.as_deref();
    let display = selected.map_or("All projects", |path| {
        history
            .iter()
            .find(|p| p.id == path)
            .and_then(|p| p.name.as_deref())
            .or_else(|| {
                l.app
                    .projects
                    .iter()
                    .find(|p| p.path == path)
                    .map(|p| p.name.as_str())
            })
            .unwrap_or(path)
    });
    // Chart hover also redraws the toolbar. Only prepare the catalogue while
    // the picker is open; a new checkout can have limits before its first turn.
    if state.menu != Some(Menu::Project) {
        return Menu::Project
            .select(l, &[display])
            .current(Some(display))
            .label("Usage project")
            .trigger(k)
            .min_w(40.)
            .shrink();
    }
    let mut projects = vec![("All projects".to_owned(), None)];
    let query = state.search.text.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let catalogue = history
        .iter()
        .map(|p| (&p.id, p.name.as_deref(), &p.canonical))
        .chain(
            l.app
                .projects
                .iter()
                .map(|p| (&p.path, Some(p.name.as_str()), &p.path)),
        );
    for (id, name, path) in catalogue {
        if !seen.insert(id) {
            continue;
        }
        let title = format!("{} · {path}", name.unwrap_or("Project"));
        if title.to_lowercase().contains(&query) {
            projects.push((title, Some(id.to_owned())));
        }
    }
    let options: Vec<_> = projects.iter().map(|p| &p.0).collect();
    let current = projects
        .iter()
        .find(|p| p.1 == state.project)
        .map(|p| p.0.as_str());
    Menu::Project
        .select(l, &options)
        .current(current)
        .display(display)
        .label("Usage project")
        .on_choose(move |s: &mut Workspace, value, tx| {
            let state = &mut live_mut(s).commands.stats;
            state.project = projects
                .iter()
                .find(|p| p.0 == value)
                .and_then(|p| p.1.clone());
            state.session = None;
            reload(s, tx);
        })
        .search(
            ui::field(&state.search, "Find usage project", "Search projects…", k)
                .edit_menu("stats-project-search", |s| {
                    Some(&mut live_mut(s).commands.stats.search)
                }),
        )
        .build(k, layers)
        .min_w(40.)
        .shrink()
}

fn provider(l: &Live, k: &Kit, layers: &mut Vec<El>) -> El {
    let names: Vec<_> = std::iter::once("All providers")
        .chain(StatsProvider::ALL.map(StatsProvider::name))
        .collect();
    Menu::Provider
        .select(l, &names)
        .current(Some(
            l.commands
                .stats
                .provider
                .map_or("All providers", StatsProvider::name),
        ))
        .label("Usage provider")
        .on_choose(|s: &mut Workspace, value, tx| {
            let state = &mut live_mut(s).commands.stats;
            state.provider = StatsProvider::ALL.into_iter().find(|p| p.name() == value);
            state.session = None;
            reload(s, tx);
        })
        .build(k, layers)
        .min_w(40.)
        .shrink()
}

fn range(l: &Live, k: &Kit, layers: &mut Vec<El>) -> El {
    let current = RANGES
        .iter()
        .find(|(_, d)| *d == l.commands.stats.days)
        .map(|r| r.0);
    Menu::Range
        .select(l, &RANGES.map(|r| r.0))
        .current(current)
        .label("Time range")
        .on_choose(|s: &mut Workspace, value, tx| {
            live_mut(s).commands.stats.days =
                RANGES.iter().find(|r| r.0 == value).and_then(|r| r.1);
            reload(s, tx);
        })
        .build(k, layers)
}

fn reload(s: &mut Workspace, tx: &mut Tx) {
    tx.scroll_to_instant("command-results", 0., 0.);
    refresh(s);
}

fn switch(s: &mut Workspace, next: Mode, tx: &mut Tx) {
    let state = &mut live_mut(s).commands.stats;
    let previous = state.mode;
    if previous == next {
        return;
    }
    state.mode = next;
    state.hover = None;
    state.table.reset_sort();
    tx.scroll_to_instant("command-results", 0., 0.);
    if next == Mode::Limits || previous == Mode::Limits {
        refresh(s);
    }
}

pub(crate) fn toolbar(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let mode = l.commands.stats.mode;
    let compact = rune::memo::window_layout("usage-toolbar")
        .map_or(l.window_width.get(), |rect| rect[2])
        < 680.;
    let separator = || text("/").font(k.ty.ui).color(k.c.text_faint).a11y_hidden();
    let mut modes = ui::segmented_track().label("Usage view");
    for (title, choice) in [
        ("Cost", Mode::Cost),
        ("Tokens", Mode::Tokens),
        ("Limits", Mode::Limits),
    ] {
        let tab = if compact {
            ui::inline_choice(title, mode == choice, k.ty.small_medium, k).px(6.)
        } else {
            ui::segment(title, mode == choice, k)
        };
        modes = modes.child(
            tab.key(format!("usage-{}", title.to_lowercase()))
                .on_press(move |s: &mut Workspace, tx: &mut Tx| switch(s, choice, tx)),
        );
    }
    row()
        .key("usage-toolbar")
        .w(0.)
        .grow(1.)
        .min_w(0.)
        .center_y()
        .gap(if compact { 2. } else { 8. })
        .child(
            text("Usage")
                .key("workspace-route-title")
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .mr(4.),
        )
        .child(separator())
        .child(project(l, k, layers))
        .child(separator())
        .child(provider(l, k, layers))
        .child(el().grow(1.).min_w(0.))
        .children((mode != Mode::Limits).then(|| range(l, k, layers)))
        .child(modes)
        .child(
            quiet_button(&ui::REFRESH, "Refresh usage")
                .on_press(refresh)
                .build(k)
                .key("stats-refresh"),
        )
        .child(
            quiet_button(&glyphs::CLOSE, "Close Usage")
                .help("Close Usage · Esc")
                .on_press(crate::panels::back)
                .build(k)
                .press_on_return()
                .key("stats-close"),
        )
}
