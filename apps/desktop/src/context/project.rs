use super::{Item, Menu, show};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::{ProjectMove, Task};
use rune::{El, PointerPress};
use rune_kit::glyphs;

pub(crate) fn remote_checkout(el: El, id: String, origin: String) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        let id = id.clone();
        let personal = live(s)
            .app
            .remote
            .saved
            .checkouts
            .get(&id)
            .is_some_and(|c| c.ssh_machine_id().is_some());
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

pub(crate) fn project_group(
    s: &mut Workspace,
    at: PointerPress,
    origin: String,
    index: usize,
    count: usize,
    step: impl FnOnce(&mut Workspace, ProjectMove) + 'static,
) {
    let mut menu = moves(Menu::new(), index > 0, index + 1 < count, true);
    if !live(s).app.preferences.project_order.is_empty() {
        menu = menu
            .separator()
            .item(Item::new("activity", "Sort projects by activity"));
    }
    show(s, at, origin.clone(), menu, move |s, pick, tx| {
        match pick {
            "up" => step(s, ProjectMove::Up),
            "down" => step(s, ProjectMove::Down),
            "activity" => live_mut(s).app.preferences.project_order.clear(),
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
        .item(
            Item::new("close", "Close project")
                .icon(&glyphs::CLOSE)
                .danger(true),
        );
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
            _ => {}
        });
    })
}
