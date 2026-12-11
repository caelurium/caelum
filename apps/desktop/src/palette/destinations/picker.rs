//! The lightweight project switcher: one anchored surface shared by the
//! sidebar's Projects control and Home's destination.
use std::collections::BTreeSet;

use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, icon, row, text};
use rune_kit::{Dialog, Kit, Placement, ScrollBar, glyphs};

mod menu;
mod results;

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

const ROW_HEIGHT: f32 = 40.0;
const PROJECT_ROW_HEIGHT: f32 = 42.0;
const PICKER_WIDTH: f32 = 360.0;

pub(crate) struct Picker {
    anchor: Option<String>,
    expanded: BTreeSet<String>,
    menu: bool,
}

impl Picker {
    fn new(l: &Live, anchor: Option<String>) -> Self {
        let expanded = context_project(l)
            .filter(|path| l.app.project_is_open(path))
            .into_iter()
            .collect();
        Self {
            anchor,
            expanded,
            menu: false,
        }
    }
}

pub(crate) fn open_picker(l: &mut Live, anchor: Option<String>) {
    let picker = Picker::new(l, anchor);
    l.panels.open_palette(State {
        destinations: true,
        picker: Some(picker),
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
    let anchor_rect = picker.anchor.as_deref().and_then(rune::memo::window_layout);
    let width = anchor_rect.map_or(PICKER_WIDTH, |rect| rect[2].clamp(PICKER_WIDTH, 420.0));
    let max_list = anchor_rect.map_or(360.0, |rect| {
        let shell = rune::memo::window_layout("shell").map_or(800.0, |shell| shell[3]);
        let below = shell - (rect[1] + rect[3]) - 20.0;
        let above = rect[1] - 20.0;
        (below.max(above) - 46.0).clamp(96.0, 360.0)
    });
    if let Some(anchor) = picker.anchor.as_deref().filter(|_| anchor_rect.is_some()) {
        let content = view(s, k, state, picker, width, max_list).on_key_preview(menu::key);
        ui::popup(
            "project-picker",
            anchor,
            content,
            Placement::BottomStart,
            close,
            k,
            layers,
        );
        return;
    }
    let frame = col()
        .w_full()
        .min_h(0.0)
        .px(16.0)
        .pb(16.0)
        .child(view(s, k, state, picker, 492.0, 360.0).on_key_preview(menu::key));
    let shell = rune::memo::window_layout("shell");
    let available = shell.map_or(520.0, |rect| (rect[3] - 120.0).max(280.0));
    Dialog::new("workspace", "Choose a destination")
        .open(true)
        .click_outside(true)
        .width(shell.map_or(540.0, |rect| 540.0_f32.min((rect[2] - 24.0).max(1.0))))
        .fit()
        .on_close(close)
        .child(frame.shrink().max_h(available))
        .build(k, layers);
}

fn destinations(
    l: &Live,
    k: &Kit,
    state: &State,
    picker: &Picker,
    width: f32,
    max_list: f32,
) -> El {
    let results = Results::new(l, picker, &state.query.text);
    let active = state.active.min(results.choices.len().saturating_sub(1));
    let focused = results.choices.get(active);
    let mut list = col()
        .w_full()
        .gap(3.0)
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
            .fill(super::focus_fill(
                matches!(focused, Some(Choice::General)),
                k,
            ))
            .on_press(|s: &mut Workspace| activate(s, &Choice::General))
            .h(ROW_HEIGHT),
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
        let project = group.project.clone();
        let toggle_path = project.clone();
        let mut project_row = row().w_full().gap(2.0).pr(4.0).radius(6.0).center_y();
        if group.disclosable {
            project_row = project_row.child(
                k.interactive(
                    row().size(24.0, 24.0).center().radius(5.0).child(
                        icon(
                            if group.expanded {
                                &glyphs::CHEVRON_DOWN
                            } else {
                                &glyphs::CARET_RIGHT
                            },
                            10.0,
                        )
                        .color(k.c.icon_muted)
                        .a11y_hidden(),
                    ),
                )
                .role("button")
                .label(if group.expanded {
                    "Collapse worktrees and VMs"
                } else {
                    "Show worktrees and VMs"
                })
                .focusable(true)
                .focus_ring(1.5, 0.0, k.c.border_focus)
                .on_press(move |s: &mut Workspace| {
                    if let Some(picker) = live_mut(s)
                        .panels
                        .palette_mut()
                        .and_then(|state| state.picker.as_mut())
                        && !picker.expanded.remove(&toggle_path)
                    {
                        picker.expanded.insert(toggle_path.clone());
                    }
                })
                .key(crate::code_view::source_key(&project, "disclosure")),
            );
        } else {
            project_row = project_row.child(rune::el().size(26.0, 26.0));
        }
        project_row = project_row.child(if group.parent_matches {
            ui::choice(
                &group.name,
                if group.available {
                    &group.detail
                } else {
                    "Unavailable"
                },
                group.selected,
                k,
            )
            .disabled(!group.available)
            .focusable(group.available)
            .h(PROJECT_ROW_HEIGHT)
            .grow(1.0)
            .min_w(0.0)
            .max_w((width - 40.0).max(1.0))
            .fill(super::focus_fill(
                matches!(focused, Some(Choice::Project(path)) if path == &group.project),
                k,
            ))
            .label(if l.panels.screen == Screen::Home {
                format!("Use {} for this draft", group.name)
            } else {
                format!("Open {}", group.name)
            })
            .help(&group.project)
            .on_press(move |s: &mut Workspace| activate(s, &Choice::Project(project.clone())))
            .key(crate::code_view::source_key(&group.project, "launch"))
        } else {
            col()
                .key(crate::code_view::source_key(&group.project, "heading"))
                .grow(1.0)
                .min_w(0.0)
                .h(PROJECT_ROW_HEIGHT)
                .justify_center()
                .gap(1.0)
                .px(10.0)
                .child(
                    text(&group.name)
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted)
                        .truncate(),
                )
        });
        let mut card = col()
            .w_full()
            .gap(1.0)
            .role("group")
            .label(format!("Destinations for {}", group.name))
            .key(crate::code_view::source_key(&group.project, "launch-group"))
            .child(crate::context::project(
                project_row,
                group.project.clone(),
                crate::code_view::source_key(&group.project, "launch"),
            ));
        if !group.shown.is_empty() {
            let mut children = col()
                .w_full()
                .pl(28.0)
                .gap(1.0)
                .key(crate::code_view::source_key(
                    &group.project,
                    "picker-children",
                ));
            for child in group.shown.iter().map(|&index| &group.children[index]) {
                let selected = child.selected;
                let focus = child.vm.as_ref().map_or_else(
                    || {
                        matches!(
                            focused,
                            Some(Choice::Local(path)) if path == &child.path
                        )
                    },
                    |id| matches!(focused, Some(Choice::Vm(active)) if active == id),
                );
                let detail = &child.detail;
                let name = &child.name;
                let path = child.path.clone();
                let vm = child.vm.clone();
                let key = vm.as_ref().map_or_else(
                    || crate::code_view::source_key(&path, "launch"),
                    |id| format!("launch-vm-{id}"),
                );
                let choice = ui::choice(name, detail, selected, k)
                    .fill(super::focus_fill(focus, k))
                    .disabled(!child.available)
                    .focusable(child.available)
                    .max_w((width - 40.0).max(1.0))
                    .h(ROW_HEIGHT)
                    .label(match &vm {
                        Some(_) if l.panels.screen == Screen::Home => {
                            format!("Continue draft on VM {name}")
                        }
                        Some(_) => format!("Open VM session on {name}"),
                        None if l.panels.screen == Screen::Home => {
                            format!("Use {name} for this draft")
                        }
                        None => format!("Open {name}"),
                    })
                    .help(&child.path)
                    .on_press(move |s: &mut Workspace| match &vm {
                        Some(id) => activate(s, &Choice::Vm(id.clone())),
                        None => activate(s, &Choice::Local(path.clone())),
                    })
                    .key(&key);
                children = children.child(if let Some(id) = &child.vm {
                    crate::context::remote_checkout(choice, id.clone(), key)
                } else {
                    crate::context::worktree(choice, group.project.clone(), child.path.clone(), key)
                });
            }
            card = card.child(children);
        }
        list = list.child(card);
    }
    col()
        .w(width)
        .key("launcher-projects-scroll")
        .max_h(max_list)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k)
}

fn view(s: &Workspace, k: &Kit, state: &State, picker: &Picker, outer: f32, max_list: f32) -> El {
    let width = (outer - 12.0).max(1.0);
    let search = ui::field(
        &state.query,
        "Find project or worktree",
        "Find a project, worktree or VM…",
        k,
    )
    .edit_menu_changed(
        "launch-search",
        |s| Some(&mut live_mut(s).panels.palette_mut()?.query),
        |s, tx| {
            if let Some(picker) = live_mut(s)
                .panels
                .palette_mut()
                .and_then(|state| state.picker.as_mut())
            {
                picker.menu = false;
            }
            if let Some(p) = live_mut(s).panels.palette_mut() {
                p.active = 0;
            }
            tx.scroll_to_instant("launcher-projects-scroll", 0., 0.);
        },
    )
    .on_input_key(on_key)
    .autofocus();
    let manage = quiet_button(&ui::MORE, "Manage projects, worktrees and VMs")
        .expanded(picker.menu)
        .on_press_tx(|s: &mut Workspace, tx| {
            let open = if let Some(picker) = live_mut(s)
                .panels
                .palette_mut()
                .and_then(|state| state.picker.as_mut())
            {
                picker.menu = !picker.menu;
                picker.menu
            } else {
                false
            };
            if open {
                tx.focus_when_shown("launch-open-folder", true);
            } else {
                tx.focus("launch-search", true);
            }
        })
        .build(k)
        .key("picker-manage");
    let header = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(search.grow(1.0).min_w(0.0))
        .child(manage);
    let list = if picker.menu {
        menu::view(k, live(s), max_list)
    } else {
        destinations(live(s), k, state, picker, width, max_list)
    };
    col()
        .w(outer)
        .child(col().w(width).gap(8.0).child(header).child(list))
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
                let choice = results.choices[current].clone();
                activate(s, &choice);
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
