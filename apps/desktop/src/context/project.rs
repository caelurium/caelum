use super::{Item, Menu, show};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::{ProjectMove, Task};
use rune::{El, PointerPress};
use rune_kit::glyphs;

pub(crate) fn project_tab(el: El, path: &str, origin: String) -> El {
    let path = path.to_owned();
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        let path = path.clone();
        let pinned = live(s).app.preferences.pinned_projects.contains(&path);
        let label = if pinned {
            "Unpin project"
        } else {
            "Pin project"
        };
        let menu = Menu::new().item(
            Item::new("pin-project", label)
                .key("pin-project")
                .icon(&ui::PIN),
        );
        show(s, at, origin.clone(), menu, move |s, _, tx| {
            let l = live_mut(s);
            let pins = &mut l.app.preferences.pinned_projects;
            if pinned {
                pins.retain(|p| p != &path);
            } else if !pins.contains(&path) {
                pins.push(path.clone());
                tx.scroll_into_view(format!("t-project-{path}"));
            }
            l.sync_tabs();
            l.schedule();
        });
    })
}

pub(crate) fn remote_checkout(el: El, id: String, origin: String) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        let id = id.clone();
        let checkout = live(s).app.remote.saved.checkouts.get(&id);
        let personal = checkout.is_some_and(|c| c.is_personal(&id));
        let mut menu = Menu::new()
            .item(Item::new("open", "Open session").icon(&ui::SERVER))
            .item(
                Item::new(
                    "new",
                    if personal {
                        "New session on this machine"
                    } else {
                        "New Codex session on this VM"
                    },
                )
                .icon(&crate::PLUS)
                .enabled(live(s).app.can_open_vm_session(&id)),
            );
        if !personal {
            if checkout.is_some_and(|c| c.opencode_runner) {
                menu = menu.item(
                    Item::new("chatgpt", "ChatGPT sign-in on VM…")
                        .icon(&ui::SERVER)
                        .enabled(live(s).app.can_open_vm_session(&id)),
                );
            }
            menu = menu.separator().item(
                Item::new(
                    "remove",
                    if live(s)
                        .app
                        .remote
                        .saved
                        .checkouts
                        .get(&id)
                        .and_then(|c| c.machine())
                        .is_some()
                    {
                        "Delete VM on Boat…"
                    } else {
                        "Remove from project…"
                    },
                )
                .icon(&glyphs::CLOSE)
                .danger(true)
                .enabled(live(s).app.can_remove_remote(&id)),
            );
        }
        show(s, at, origin.clone(), menu, move |s, pick, _| match pick {
            "open" => crate::remote::select(s, &id),
            "new" => crate::remote::new_session(s, &id),
            "chatgpt" => crate::remote::login::open_for(s, &id),
            "remove" => crate::remote::request_removal(s, &id),
            _ => {}
        });
    })
}

fn moves(menu: Menu, up: bool, down: bool, sidebar: bool) -> Menu {
    let mut up = Item::new("up", "Move project up")
        .icon(&glyphs::CHEVRON_UP)
        .enabled(up);
    let mut down = Item::new("down", "Move project down")
        .icon(&glyphs::CHEVRON_DOWN)
        .enabled(down);
    if sidebar {
        let mac = cfg!(target_os = "macos");
        up = up.shortcut(if mac { "⌥↑" } else { "Alt+↑" });
        down = down.shortcut(if mac { "⌥↓" } else { "Alt+↓" });
    }
    menu.item(up).item(down)
}

fn close_item() -> Item {
    Item::new("close", "Close project").icon(&glyphs::CLOSE)
}

pub(crate) fn project_group(
    s: &mut Workspace,
    at: PointerPress,
    origin: String,
    project: String,
    index: usize,
    count: usize,
    step: fn(&mut Workspace, &str, ProjectMove),
) {
    let app = &live(s).app;
    let mut menu = Menu::new();
    if count > 1 {
        menu = moves(menu, index > 0, index + 1 < count, true);
    }
    if !app.preferences.project_order.is_empty() {
        menu = menu
            .separator()
            .item(Item::new("activity", "Sort projects by activity"));
    }
    if app.can_close_project(&project) {
        menu = menu.separator().item(close_item());
    }
    show(s, at, origin.clone(), menu, move |s, pick, tx| {
        match pick {
            "up" => step(s, &project, ProjectMove::Up),
            "down" => step(s, &project, ProjectMove::Down),
            "activity" => live_mut(s).app.preferences.project_order.clear(),
            "close" => return live_mut(s).close_project(&project),
            _ => return,
        }
        tx.scroll_into_view(origin);
    });
}

pub(crate) fn project(el: El, project: String, origin: String) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        let project = project.clone();
        let app = &live(s).app;
        let mut menu = Menu::new();
        if app
            .selected
            .is_some_and(|i| app.sessions[i].scope.project != project)
        {
            menu = menu.split_actions(live(s), false);
        }
        let menu = menu
            .item(Item::new("new", "New session").icon(&crate::PLUS))
            .item(Item::new("worktree", "Create worktree…").icon(&ui::BRANCH))
            .item(Item::new("automations", "Automations…").icon(&crate::automations::SCHEDULE))
            .item(Item::new("remote", "Open on remote machine…").icon(&ui::SERVER));
        let menu = moves(
            menu.separator(),
            app.can_move_project(&project, ProjectMove::Up),
            app.can_move_project(&project, ProjectMove::Down),
            false,
        )
        .separator()
        .item(Item::new("copy", "Copy project path").icon(&glyphs::COPY))
        .item(Item::new("reveal", "Reveal in Finder").icon(&ui::FOLDER))
        .separator()
        .item(close_item());
        let focus = origin.clone();
        show(s, at, origin.clone(), menu, move |s, pick, tx| match pick {
            "split-vertical" => {
                crate::split::open_project(s, &project, crate::split::SplitOrientation::Vertical);
            }
            "split-horizontal" => {
                crate::split::open_project(s, &project, crate::split::SplitOrientation::Horizontal);
            }
            "up" | "down" => {
                let direction = if pick == "up" {
                    ProjectMove::Up
                } else {
                    ProjectMove::Down
                };
                live_mut(s).app.move_project(&project, direction);
                tx.scroll_into_view(&focus);
            }
            "copy" => tx.copy(project.clone()),
            "remote" => crate::remote::open(s, Some(project.clone())),
            "close" => live_mut(s).close_project(&project),
            "reveal" => live_mut(s).app.task(Task::Reveal {
                project: project.clone(),
                path: ".".into(),
            }),
            "new" => {
                let l = live_mut(s);
                l.app.select_project(&project);
                l.new_session();
            }
            "worktree" => {
                let provider = crate::worktree::provider(live(s), &project);
                crate::worktree::open(s, project.clone(), provider);
            }
            "automations" => crate::automations::open(s, project.clone()),
            _ => {}
        });
    })
}
