use super::{Mode, refresh};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    quiet_button,
    select::Select,
    ui,
};
use caelum_protocol::StatsProvider;
use rune::{El, Key, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, Placement, ScrollBar, glyphs};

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
                        state.project_cursor = 0;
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
    let selected = state
        .project
        .as_deref()
        .map(|path| l.app.session_group(path));
    let display = selected.map_or("All projects", |path| {
        l.app
            .projects
            .iter()
            .find(|p| p.path == path)
            .map_or("No project", |p| p.name.as_str())
    });
    if state.menu == Some(Menu::Project) {
        project_menu(l, selected, k, layers);
    }
    Menu::Project
        .select(l, &[display])
        .current(Some(display))
        .label("Usage project")
        .trigger(k)
        .min_w(40.)
        .shrink()
}

fn choose_project(s: &mut Workspace, path: Option<String>, tx: &mut Tx) {
    let state = &mut live_mut(s).commands.stats;
    state.project = path;
    state.session = None;
    reload(s, tx);
    tx.focus_when_shown("stats-project-trigger", tx.by_keys());
}

fn project_menu(l: &Live, selected: Option<&str>, k: &Kit, layers: &mut Vec<El>) {
    const SCROLL: &str = "stats-project-scroll";
    let state = &l.commands.stats;
    let mut list = col()
        .w_full()
        .gap(2.)
        .focus_group()
        .role("listbox")
        .label("Usage project");
    let mut paths = Vec::new();
    let options = crate::palette::destinations::project_options(l, &state.search.text, selected, k);
    for (i, (path, content)) in options.enumerate() {
        paths.push(path.clone());
        let focused = state.search.focused && state.project_cursor == i;
        let item = k
            .interactive(content.w_full())
            .key(format!("option{i}"))
            .role("option")
            .focusable(true)
            .focus_selected(selected == path.as_deref())
            .focus_ring(1., -1., k.c.border_focus)
            .fill(if focused {
                k.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
            .on_press(move |s: &mut Workspace, tx: &mut Tx| choose_project(s, path.clone(), tx));
        list = list.child(item);
    }
    let input = ui::picker::input(&state.search, "Find usage project", "Search projects…", k)
        .autofocus()
        .on_input_key(move |s: &mut Workspace, ev, tx| {
            let cursor = &mut live_mut(s).commands.stats.project_cursor;
            let count = paths.len();
            match ev.key {
                Key::Down => *cursor = (*cursor + 1) % count,
                Key::Up => *cursor = (*cursor + count - 1) % count,
                Key::Enter => {
                    if !tx.key_repeat()
                        && let Some(path) = paths.get(*cursor)
                    {
                        choose_project(s, path.clone(), tx);
                    }
                    return true;
                }
                _ => return false,
            }
            tx.scroll_center_in_instant(SCROLL, format!("option{cursor}"));
            true
        });
    let search = ui::picker::filter(
        input,
        "stats-project-search",
        &state.search,
        |s| Some(&mut live_mut(s).commands.stats.search),
        |s, tx| {
            let state = &mut live_mut(s).commands.stats;
            state.project_cursor = usize::from(!state.search.text.trim().is_empty());
            tx.scroll_to_instant(SCROLL, 0., 0.);
        },
        k,
    );
    let viewport = col()
        .key(SCROLL)
        .w_full()
        .max_h(360.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k);
    ui::popup(
        "stats-project-content",
        "stats-project-trigger",
        col()
            .w(320.)
            .gap(4.)
            .child(search)
            .child(ui::divider(k))
            .child(viewport),
        Placement::BottomStart,
        |s: &mut Workspace| live_mut(s).commands.stats.close_menu(),
        k,
        layers,
    );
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
    let font = if compact { k.ty.small } else { k.ty.ui };
    let mut modes = ui::segmented_track().label("Usage view");
    for (title, choice) in [
        ("Cost", Mode::Cost),
        ("Tokens", Mode::Tokens),
        ("Limits", Mode::Limits),
    ] {
        modes = modes.child(
            ui::inline_choice(title, mode == choice, font, k)
                .key(format!("usage-{}", title.to_lowercase()))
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
