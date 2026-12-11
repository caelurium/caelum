//! Shared worktree menu for the manager, Overview and project picker.
use super::{Anchor, Item, Menu, show};
use crate::{
    Workspace, checkouts,
    code_view::source_key,
    live::{live, live_mut},
    split::{SplitOrientation, open_checkout},
    ui, worktree,
};
use caelum_core::application::Task;
use rune::El;
use rune_kit::{Kit, glyphs, shell::INSPECTOR};

pub(crate) fn actions(el: El, project: String, path: String, origin: String) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        open(s, &project, &path, origin.clone(), Anchor::Point(at));
    })
}

pub(crate) fn button(s: &Workspace, k: &Kit, project: String, path: String, name: &str) -> El {
    let key = source_key(&path, "worktree-actions");
    crate::quiet_button(&ui::MORE, &format!("Actions for {name}"))
        .expanded(super::is_open_for(s, &key))
        .on_press({
            let key = key.clone();
            move |s: &mut Workspace| {
                let anchor = Anchor::Trigger {
                    key: key.clone(),
                    menu: "worktree",
                    label: "Worktree actions",
                };
                open(s, &project, &path, key.clone(), anchor);
            }
        })
        .build(k)
        .has_popup(rune::HasPopup::Menu)
        .key(key)
}

fn open(s: &mut Workspace, project: &str, path: &str, origin: String, anchor: Anchor) {
    let app = &live(s).app;
    let Some(tree) = app.services.worktrees(project).and_then(|list| {
        list.worktrees
            .iter()
            .find(|tree| !tree.main && tree.path == path)
    }) else {
        return;
    };
    let directory = tree.project.path.clone();
    let can_open = tree.available && app.projects.iter().any(|p| p.path == directory);
    let current_name = checkouts::name(tree).to_owned();
    let mut remove = Item::new("delete", "Delete worktree")
        .key(source_key(path, "remove-worktree"))
        .icon(&glyphs::CLOSE)
        .danger(true)
        .enabled(checkouts::removal(app, project, path).is_some());
    remove.detail = tree.locked.clone().or_else(|| {
        remove.enabled.then(|| {
            if tree.available {
                "Keep branch and commits".into()
            } else {
                "Remove missing entry only".into()
            }
        })
    });
    let menu = Menu::new()
        .item(
            Item::new("split-vertical", "Open in split right")
                .icon(&INSPECTOR)
                .enabled(can_open),
        )
        .item(
            Item::new("split-horizontal", "Open in split below")
                .icon(&INSPECTOR)
                .enabled(can_open),
        )
        .separator()
        .item(Item::new("copy", "Copy worktree path").icon(&glyphs::COPY))
        .item(
            Item::new("reveal", "Reveal in Finder")
                .icon(&ui::FOLDER)
                .enabled(tree.available),
        )
        .item(
            Item::new("rename", "Rename worktree")
                .key(source_key(path, "rename-worktree"))
                .icon(&ui::EDIT)
                .enabled(worktree::rename_allowed(app, project, path)),
        )
        .separator()
        .item(remove);
    let inline = matches!(anchor, Anchor::Trigger { .. });
    let project = project.to_owned();
    let path = path.to_owned();
    show(s, anchor, origin, menu, move |s, pick, tx| match pick {
        "split-vertical" => open_checkout(s, &directory, SplitOrientation::Vertical),
        "split-horizontal" => open_checkout(s, &directory, SplitOrientation::Horizontal),
        "copy" => tx.copy(path),
        "reveal" => live_mut(s).app.task(Task::Reveal {
            project: directory,
            path: ".".into(),
        }),
        "rename" => {
            if !inline {
                checkouts::manage(s, project.clone());
            }
            worktree::begin_rename(s, project, path, current_name);
        }
        "delete" => {
            let app = &mut live_mut(s).app;
            if let Some(task) = checkouts::removal(app, &project, &path) {
                app.task(task);
            }
        }
        _ => {}
    });
}
