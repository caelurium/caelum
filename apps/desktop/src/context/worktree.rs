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
use rune_kit::{Kit, glyphs};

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
    let can_open = app.checkout_available(&directory)
        && app
            .selected
            .is_some_and(|i| app.sessions[i].scope.project != directory);
    let current_name = checkouts::name(tree).to_owned();
    let blocker = app.worktree_removal_blocker(project, path);
    let mut remove = Item::new("delete", "Delete worktree")
        .key(source_key(path, "remove-worktree"))
        .icon(&glyphs::CLOSE)
        .danger(true)
        .enabled(blocker.is_none());
    let detail = tree.locked.as_deref().filter(|s| !s.is_empty()).or(blocker);
    remove.detail = Some(
        detail
            .unwrap_or(if !tree.available {
                "Remove missing entry only"
            } else if tree.branch.is_none() {
                "Detached HEAD"
            } else {
                "Keep branch and commits"
            })
            .into(),
    );
    let mut menu = Menu::new();
    if can_open {
        menu = menu.split_actions(live(s), false);
    }
    let menu = menu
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
            if app.worktree_removal_blocker(&project, &path).is_none() {
                app.task(Task::RemoveWorktree {
                    project,
                    path,
                    discard: None,
                });
            }
        }
        _ => {}
    });
}
