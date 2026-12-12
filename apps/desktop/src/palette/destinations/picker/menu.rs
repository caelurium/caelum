use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    ui,
};

use super::{context_project, project_name};

#[derive(Clone)]
pub(super) enum Action {
    OpenFolder,
    NewWorktree(Option<String>),
    ManageWorktrees(Option<String>),
    Remote(Option<String>),
    CreateVm,
    RemoteSettings,
    WorktreeSettings,
}

pub(super) struct Row {
    pub(super) action: Action,
    pub(super) title: String,
    pub(super) key: String,
    pub(super) enabled: bool,
}

pub(super) fn rows(l: &Live) -> Vec<Row> {
    let project = context_project(l);
    let name = project
        .as_deref()
        .map_or_else(String::new, |project| project_name(l, project));
    let has_hosts = !l.app.remote.saved.ssh_machines.is_empty();
    let ssh = project.as_deref().filter(|p| {
        l.app
            .native_checkout(p)
            .is_some_and(|c| c.ssh_machine_id().is_some())
    });
    let key = |name: &str, suffix: &str| {
        project.as_deref().map_or_else(
            || suffix.to_owned(),
            |project| crate::code_view::source_key(project, name),
        )
    };
    vec![
        Row {
            action: Action::OpenFolder,
            title: "Open folder…".into(),
            key: "launch-open-folder".into(),
            enabled: true,
        },
        Row {
            action: Action::NewWorktree(project.clone()),
            title: if name.is_empty() {
                "New worktree…".into()
            } else {
                format!("New worktree for {name}…")
            },
            key: key("launch-worktree", "launch-worktree"),
            enabled: project.is_some()
                && ssh.is_none_or(|p| crate::remote::native::git_ready(l, p)),
        },
        Row {
            action: Action::ManageWorktrees(project.clone()),
            title: if name.is_empty() {
                "Manage worktrees…".into()
            } else {
                format!("Manage worktrees for {name}…")
            },
            key: key("launch-manage-worktrees", "launch-manage-worktrees"),
            enabled: project.is_some() && ssh.is_none(),
        },
        Row {
            action: Action::Remote(project.clone()),
            title: if name.is_empty() {
                "Open on remote machine…".into()
            } else {
                format!("Open {name} on a remote machine…")
            },
            key: key("launch-remote", "launch-remote"),
            enabled: project.is_some() || has_hosts,
        },
        Row {
            action: Action::CreateVm,
            title: "Create VM…".into(),
            key: "launch-create-vm".into(),
            enabled: true,
        },
        Row {
            action: Action::RemoteSettings,
            title: "Remote machine settings…".into(),
            key: "launch-remote-settings".into(),
            enabled: true,
        },
        Row {
            action: Action::WorktreeSettings,
            title: "Worktree settings…".into(),
            key: "launch-worktree-settings".into(),
            enabled: true,
        },
    ]
}

pub(super) fn view(k: &Kit, l: &Live, height: f32) -> El {
    let mut list = col().w_full().gap(1.0);
    for (index, entry) in rows(l).into_iter().enumerate() {
        if index == 4 {
            list = list.child(ui::divider(k));
        }
        let action = entry.action;
        let row = menu_row(&entry.title, &entry.key, entry.enabled, k);
        list = list.child(if entry.enabled {
            row.on_press_tx(move |s: &mut Workspace, tx| activate(s, tx, &action))
        } else {
            row
        });
    }
    col()
        .w_full()
        .max_h(height)
        .min_h(0.0)
        .key("picker-manage-menu")
        .role("menu")
        .label("Project management")
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k)
}

pub(super) fn activate(s: &mut Workspace, tx: &mut Tx, action: &Action) {
    match action {
        Action::OpenFolder => {
            close_menu(s);
            crate::live::open_project(s, tx);
        }
        Action::NewWorktree(project) => {
            let Some(project) = project.clone() else {
                return;
            };
            let provider = crate::worktree::provider(live(s), &project);
            close_and_settle(s);
            crate::worktree::open(s, project, provider);
        }
        Action::ManageWorktrees(project) => {
            let Some(project) = project.clone() else {
                return;
            };
            close_and_settle(s);
            crate::checkouts::manage(s, project);
        }
        Action::Remote(project) => {
            let project = project
                .as_deref()
                .map(|project| crate::remote::launch_source_for(live(s), project).to_owned());
            close_and_settle(s);
            crate::remote::open(s, project);
        }
        Action::CreateVm => {
            close_and_settle(s);
            crate::remote::open_create(s);
        }
        Action::RemoteSettings => {
            crate::remote::show_machine_list(live_mut(s));
            close_and_settle(s);
            crate::settings::open(live_mut(s));
        }
        Action::WorktreeSettings => {
            live_mut(s).panels.settings_page = crate::settings::Page::Worktrees;
            close_and_settle(s);
            crate::settings::open(live_mut(s));
        }
    }
}

pub(super) fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let open = live(s)
        .panels
        .palette()
        .is_some_and(|state| matches!(&state.mode, super::Mode::Projects(picker) if picker.menu));
    if !open {
        return false;
    }
    let rows = rows(live(s));
    match ev.key {
        Key::Escape => {
            close_menu(s);
            tx.focus("launch-search", true);
            true
        }
        Key::Tab | Key::Down | Key::Up => {
            let targets: Vec<_> = ["launch-search", "picker-manage"]
                .into_iter()
                .filter(|_| ev.key == Key::Tab)
                .chain(
                    rows.iter()
                        .filter(|row| row.enabled)
                        .map(|row| row.key.as_str()),
                )
                .collect();
            let focused = targets.iter().position(|key| Some(*key) == tx.focused());
            let forward = ev.key == Key::Down || (ev.key == Key::Tab && !ev.mods.shift);
            let count = targets.len();
            let next = if forward {
                focused.map_or(0, |i| (i + 1) % count)
            } else {
                focused.map_or(count - 1, |i| (i + count - 1) % count)
            };
            tx.focus(targets[next], true);
            true
        }
        Key::Enter if matches!(tx.focused(), Some("picker-manage" | "launch-search-clear")) => {
            false
        }
        Key::Enter => {
            if !tx.key_repeat()
                && let Some(row) = rows
                    .iter()
                    .find(|r| r.enabled && Some(r.key.as_str()) == tx.focused())
            {
                activate(s, tx, &row.action);
            }
            true
        }
        _ => false,
    }
}

fn menu_row(title: &str, key: &str, enabled: bool, k: &Kit) -> El {
    k.interactive(
        row()
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .child(
                text(title)
                    .font(k.ty.ui)
                    .color(if enabled {
                        k.c.text_base
                    } else {
                        k.c.text_faint
                    })
                    .truncate(),
            ),
    )
    .key(key)
    .role("menuitem")
    .label(title)
    .focusable(enabled)
    .disabled(!enabled)
    .focus_ring(1.0, -1.0, k.c.border_focus)
}

fn close_menu(s: &mut Workspace) {
    if let Some(picker) = super::picker_mut(s) {
        picker.menu = false;
    }
}

fn close_and_settle(s: &mut Workspace) {
    close_menu(s);
    super::close(s);
}
