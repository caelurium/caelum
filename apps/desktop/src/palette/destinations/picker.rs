//! The project switcher shared by the sidebar and Home's draft destination.
use std::collections::BTreeSet;

use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col};
use rune_kit::{Dialog, Kit, Placement, ScrollBar};

mod menu;
mod results;
mod rows;

use results::Results;

use crate::panels::Screen;
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    quiet_button, ui,
};

use super::{Choice, Mode, State, switch};

const PICKER_WIDTH: f32 = 320.0;

/// The switcher's project groups as filter choices. A worktree or branch
/// search finds its owning project, without making each checkout a filter.
pub(crate) fn project_options<'a>(
    l: &'a Live,
    query: &str,
    selected: Option<&'a str>,
    k: &'a Kit,
) -> impl Iterator<Item = (Option<String>, El)> + 'a {
    let folder = rune::icon(&ui::FOLDER, 16.)
        .mx(2.)
        .color(k.c.icon_muted)
        .a11y_hidden();
    let all = rows::project_content(folder, "All projects", selected.is_none(), None, k)
        .label("All projects");
    let groups = Results::new(l, &Picker::default(), query).groups;
    std::iter::once((None, all)).chain(groups.into_iter().map(move |group| {
        let content = rows::project_content(
            l.feed.project_badge(&l.app, Some(&group.project), k),
            &group.name,
            selected == Some(&group.project),
            group.duplicate_name.then_some(group.project.as_str()),
            k,
        )
        .label(group.name);
        (Some(group.project), content)
    }))
}

#[derive(Default)]
pub(crate) struct Picker {
    anchor: Option<String>,
    expanded: BTreeSet<String>,
    menu: bool,
}

impl Picker {
    pub(super) fn first_choice(&self, l: &Live, query: &str) -> Option<Choice> {
        Results::new(l, self, query).choices.into_iter().next()
    }

    pub(super) fn reset_for_search(&mut self) {
        self.menu = false;
        self.expanded.clear();
    }
}

fn picker_mut(s: &mut Workspace) -> Option<&mut Picker> {
    match &mut live_mut(s).panels.palette_mut()?.mode {
        Mode::Projects(picker) => Some(picker),
        _ => None,
    }
}

pub(crate) fn open_picker(l: &mut Live, anchor: Option<String>) {
    l.panels.open_palette(State::new(Mode::Projects(Picker {
        anchor,
        ..Picker::default()
    })));
    super::remember_first(l);
}

pub(crate) fn shown(l: &Live) -> bool {
    l.panels
        .palette()
        .is_some_and(|state| matches!(state.mode, Mode::Projects(_)))
}

pub(crate) fn toggle_projects(s: &mut Workspace, anchor: &str) {
    if shown(live(s)) {
        close(s);
    } else {
        open_picker(live_mut(s), Some(anchor.to_owned()));
    }
}

fn close(s: &mut Workspace) {
    let l = live_mut(s);
    l.panels.set_overlay(None);
    if l.panels.route_id().is_none() {
        l.focus();
    } else {
        l.panels.focus_route_close();
    }
}

fn context_project(l: &Live) -> Option<String> {
    crate::checkouts::displayed_checkout(l).map(|path| l.app.worktree_project(&path).to_owned())
}

fn project_name(l: &Live, path: &str) -> String {
    crate::checkouts::checkout_label(&l.app, path)
}

pub(crate) fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> bool {
    let Some(state) = live(s).panels.palette() else {
        return false;
    };
    let Mode::Projects(picker) = &state.mode else {
        return false;
    };
    let title = if live(s).panels.screen == Screen::Home {
        "Choose a destination"
    } else {
        "Projects"
    };
    let shell = rune::memo::window_layout("shell");
    if let Some(anchor) = picker.anchor.as_deref()
        && let Some(rect) = rune::memo::window_layout(anchor)
    {
        let width = rect[2].clamp(PICKER_WIDTH, 420.0);
        let below = shell.map_or(800.0, |shell| shell[3]) - rect[1] - rect[3] - 20.0;
        let above = rect[1] - 20.0;
        let max_list = (below.max(above) - 53.0).clamp(96.0, 360.0);
        ui::popup(
            "project-picker",
            anchor,
            view(s, k, state, picker, width, max_list)
                .role("dialog")
                .label(title),
            if anchor == "home-destination-trigger" {
                Placement::Bottom
            } else {
                Placement::BottomStart
            },
            close,
            k,
            layers,
        );
        return true;
    }
    let width = shell.map_or(540.0, |rect| 540.0_f32.min((rect[2] - 24.0).max(1.0)));
    let available = shell.map_or(520.0, |rect| (rect[3] - 120.0).max(280.0));
    let frame = col().w_full().min_h(0.0).px(16.0).pb(16.0).child(view(
        s,
        k,
        state,
        picker,
        (width - 48.0).max(1.0),
        360.0,
    ));
    Dialog::new("workspace", title)
        .open(true)
        .click_outside(true)
        .width(width)
        .fit()
        .on_close(close)
        .child(frame.shrink().max_h(available))
        .build(k, layers);
    true
}

fn destinations(l: &Live, k: &Kit, state: &State, picker: &Picker, width: f32, height: f32) -> El {
    let results = Results::new(l, picker, &state.query.text);
    let focused = super::focused_index(state, &results.choices).map(|i| &results.choices[i]);
    let mut list = col()
        .w_full()
        .gap(2.0)
        .role("list")
        .label("Projects, worktrees and VMs");
    if results.choices.contains(&Choice::General) {
        list = list.child(rows::home(l, k, Choice::General, focused));
    }
    if results.choices.contains(&Choice::OpenFolder) {
        list = list.child(rows::home(l, k, Choice::OpenFolder, focused));
    }
    if results.groups.is_empty() && results.choices.is_empty() {
        list = list.child(
            ui::caption("No matching destinations", k)
                .px(8.0)
                .py(10.0)
                .key("launcher-empty")
                .role("status")
                .label("No matching destinations"),
        );
    }
    for group in &results.groups {
        list = list.child(rows::group(l, k, group, focused));
    }
    col()
        .w(width)
        .key("launcher-projects-scroll")
        .max_h(height)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k)
}

fn view(s: &Workspace, k: &Kit, state: &State, picker: &Picker, outer: f32, height: f32) -> El {
    let width = (outer - 12.0).max(1.0);
    let manage = quiet_button(&ui::MORE, "Manage projects, worktrees and remote machines")
        .expanded(picker.menu)
        .on_press(|s: &mut Workspace, tx: &mut rune::Tx| {
            if let Some(picker) = picker_mut(s) {
                picker.menu = !picker.menu;
                if picker.menu {
                    tx.focus_when_shown("launch-open-folder", tx.by_keys());
                } else {
                    tx.focus("launch-search", true);
                }
            }
        })
        .build(k)
        .key("picker-manage");
    let controls = super::search(state, k)
        .pl(10.0)
        .pr(2.0)
        .gap(9.0)
        .child(manage);
    let list = if picker.menu {
        menu::view(k, live(s), height)
    } else {
        destinations(live(s), k, state, picker, width, height)
    };
    col()
        .w(outer)
        .child(
            col()
                .w(width)
                .gap(4.0)
                .child(controls)
                .child(ui::divider(k))
                .child(list),
        )
        .on_key_preview(menu::key)
}

fn activate(s: &mut Workspace, choice: &Choice, tx: &mut Tx) {
    match choice {
        Choice::General => switch::general(s),
        Choice::OpenFolder => return crate::home::open_project(s, tx),
        Choice::Project(path) | Choice::Local(path) => switch::local(s, path),
        Choice::Vm(id) => switch::vm(s, id),
        Choice::Ssh(..) => unreachable!("SSH hosts are only listed in the new-session launcher"),
    }
    if live(s).panels.overlay() == Some(Screen::Palette) {
        close(s);
    }
}

pub(super) fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live(s);
    let Some(state) = l.panels.palette() else {
        return false;
    };
    let Mode::Projects(picker) = &state.mode else {
        return false;
    };
    if ev.is_command('o') {
        if !tx.key_repeat() {
            menu::activate(s, tx, &menu::Action::OpenFolder);
        }
        return true;
    }
    if picker.menu {
        return menu::key(s, ev, tx);
    }
    if ev.key == Key::Enter && tx.focused().is_some_and(|key| key != "launch-search") {
        return false;
    }
    let disclosure = matches!(ev.key, Key::Left | Key::Right)
        && tx.focused() == Some("launch-search")
        && state.query.text.is_empty()
        && ev.mods == Default::default();
    if !disclosure && !matches!(ev.key, Key::Enter | Key::Up | Key::Down) {
        return false;
    }
    let results = Results::new(l, picker, &state.query.text);
    if disclosure {
        let Some(i) = super::focused_index(state, &results.choices) else {
            return false;
        };
        let choice = &results.choices[i];
        let Some(group) = results.groups.iter().find(|g| {
            g.disclosure.is_some()
                && match choice {
                    Choice::Project(path) => g.project == *path,
                    _ => g.children.iter().any(|c| c.choice() == *choice),
                }
        }) else {
            return false;
        };
        let state = live_mut(s).panels.palette_mut().unwrap();
        let Mode::Projects(picker) = &mut state.mode else {
            return false;
        };
        if ev.key == Key::Right {
            picker.expanded.insert(group.project.clone());
        } else {
            picker.expanded.remove(&group.project);
            let project = Choice::Project(group.project.clone());
            tx.scroll_into_view(project.key());
            state.destination = group.available.then_some(project);
        }
        return true;
    }
    super::navigate(s, ev, tx, &results.choices, activate)
}
