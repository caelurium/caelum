//! The project switcher shared by the sidebar and Home's draft destination.
use std::collections::BTreeSet;

use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row};
use rune_kit::{Dialog, Kit, Placement, ScrollBar};

mod menu;
mod results;
mod rows;

use results::{Choice, Results};

use crate::panels::Screen;
use crate::{
    Workspace,
    context::EditMenu,
    live::{Live, live, live_mut},
    quiet_button, ui,
};

use super::super::State;
use super::switch;

const PICKER_WIDTH: f32 = 360.0;

#[derive(Default)]
pub(crate) struct Picker {
    anchor: Option<String>,
    expanded: BTreeSet<String>,
    menu: bool,
}

pub(crate) fn open_picker(l: &mut Live, anchor: Option<String>) {
    l.panels.open_palette(State {
        destinations: true,
        picker: Some(Picker {
            anchor,
            ..Picker::default()
        }),
        ..State::new()
    });
}

pub(crate) fn shown(l: &Live) -> bool {
    l.panels
        .palette()
        .is_some_and(|p| p.destinations && p.picker.is_some())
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
        l.panels.focus_route("workspace-back");
    }
}

fn context_project(l: &Live) -> Option<String> {
    crate::checkouts::displayed_checkout(l).map(|path| l.app.group_path(path.as_str()).to_owned())
}

fn project_name(l: &Live, path: &str) -> String {
    l.app
        .projects
        .iter()
        .find(|project| project.path == path)
        .map_or_else(|| path.to_owned(), |project| project.name.clone())
}

pub(super) fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let Some(state) = live(s).panels.palette() else {
        return;
    };
    let Some(picker) = &state.picker else {
        return;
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
        let max_list = (below.max(above) - 46.0).clamp(96.0, 360.0);
        ui::popup(
            "project-picker",
            anchor,
            view(s, k, state, picker, width, max_list)
                .role("dialog")
                .label(title),
            Placement::BottomStart,
            close,
            k,
            layers,
        );
        return;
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
}

fn destinations(l: &Live, k: &Kit, state: &State, picker: &Picker, width: f32, height: f32) -> El {
    let results = Results::new(l, picker, &state.query.text);
    let active = state.active.min(results.choices.len().saturating_sub(1));
    let focused = results.choices.get(active);
    let mut list = col()
        .w_full()
        .gap(4.0)
        .role("list")
        .label("Projects, worktrees and VMs");
    if results.general {
        list = list.child(
            ui::choice(
                "General",
                "Continue without a project",
                l.app.home.draft.project.is_none(),
                k,
            )
            .key("launch-general")
            .fill(super::focus_fill(focused == Some(&Choice::General), k))
            .on_press(|s: &mut Workspace| activate(s, &Choice::General)),
        );
    }
    if results.groups.is_empty() && !results.general {
        list = list.child(
            ui::empty("No matching destinations", "Try another name.", k)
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
    let search = ui::field(
        &state.query,
        "Find a project, worktree or VM",
        "Find a project, worktree or VM…",
        k,
    )
    .edit_menu_changed(
        "launch-search",
        |s| Some(&mut live_mut(s).panels.palette_mut()?.query),
        |s, tx| {
            if let Some(p) = live_mut(s).panels.palette_mut() {
                p.active = 0;
                if let Some(picker) = &mut p.picker {
                    picker.menu = false;
                    picker.expanded.clear();
                }
            }
            tx.scroll_to_instant("launcher-projects-scroll", 0., 0.);
        },
    )
    .on_input_key(on_key)
    .autofocus();
    let manage = quiet_button(&ui::MORE, "Manage projects, worktrees and VMs")
        .expanded(picker.menu)
        .on_press_tx(|s: &mut Workspace, tx| {
            if let Some(picker) = live_mut(s)
                .panels
                .palette_mut()
                .and_then(|state| state.picker.as_mut())
            {
                picker.menu = !picker.menu;
                if picker.menu {
                    tx.focus_when_shown("launch-open-folder", true);
                } else {
                    tx.focus("launch-search", true);
                }
            }
        })
        .build(k)
        .key("picker-manage");
    let controls = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(search.grow(1.0).min_w(0.0))
        .child(manage);
    let list = if picker.menu {
        menu::view(k, live(s), height)
    } else {
        destinations(live(s), k, state, picker, width, height)
    };
    col()
        .w(outer)
        .child(col().w(width).gap(8.0).child(controls).child(list))
        .on_key_preview(menu::key)
}

fn activate(s: &mut Workspace, choice: &Choice) {
    match choice {
        Choice::General => switch::general(s),
        Choice::Project(path) | Choice::Local(path) => switch::local(s, path),
        Choice::Vm(id) => switch::vm(s, id),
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
    let Some(picker) = &state.picker else {
        return false;
    };
    if picker.menu {
        return menu::key(s, ev, tx);
    }
    if ev.key == Key::Enter && tx.focused().is_some_and(|key| key != "launch-search") {
        return false;
    }
    let results = Results::new(l, picker, &state.query.text);
    let count = results.choices.len();
    if count == 0 {
        return matches!(ev.key, Key::Enter | Key::Up | Key::Down);
    }
    let current = state.active.min(count - 1);
    let next = match ev.key {
        Key::Down => (current + 1) % count,
        Key::Up => (current + count - 1) % count,
        Key::Enter => {
            if !tx.key_repeat() {
                activate(s, &results.choices[current]);
            }
            return true;
        }
        _ => return false,
    };
    let key = results.choices[next].key();
    if let Some(p) = live_mut(s).panels.palette_mut() {
        p.active = next;
    }
    tx.focus("launch-search", false);
    tx.scroll_center_in_instant("launcher-projects-scroll", key);
    true
}
