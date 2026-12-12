use super::{Item, Menu, show};
use crate::{
    Workspace,
    composer::chrome::Draft,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::Task;
use rune::{El, Tx};
use rune_kit::glyphs;

/// The menu's Open action should use the same target (including a search
/// result's line number) as a primary click. A folder always opens.
pub(crate) fn path(
    el: El,
    project: String,
    path: String,
    directory: bool,
    origin: String,
    press: impl Fn(&mut Workspace, &mut Tx) + Clone + 'static,
) -> El {
    el.key(&origin)
        .on_press_tx(press.clone())
        .on_secondary_press(move |s: &mut Workspace, at, _| {
            let l = live(s);
            let press = press.clone();
            let owner = Draft::for_file(l, &project);
            let project = project.clone();
            let path = path.clone();
            let opened = l
                .app
                .services
                .checkouts
                .get(&project)
                .is_some_and(|c| c.tabs.contains(&path));
            let mut menu = Menu::new()
                .item(
                    Item::new(
                        "open",
                        if directory {
                            "Open folder"
                        } else {
                            "Open file"
                        },
                    )
                    .icon(if directory { &ui::FOLDER } else { &ui::FILE }),
                )
                .separator()
                .item(Item::new("relative", "Copy relative path").icon(&glyphs::COPY))
                .item(Item::new("full", "Copy full path"))
                .item(
                    Item::new("reveal", "Reveal in Finder")
                        .icon(&ui::FOLDER)
                        .enabled(caelum_core::remote::native::checkout_id(&project).is_none()),
                );
            if !directory {
                menu = menu.separator().item(
                    Item::new("attach", "Add to prompt")
                        .icon(&ui::EDIT)
                        .enabled(owner.is_some()),
                );
            }
            if opened {
                menu = menu.item(Item::new("close", "Close file").icon(&glyphs::CLOSE));
            }
            show(s, at, origin.clone(), menu, move |s, pick, tx| match pick {
                "open" if directory => {
                    let l = live_mut(s);
                    l.app
                        .preferences
                        .files
                        .entry(project.clone())
                        .or_default()
                        .expanded
                        .insert(path.clone());
                    l.app.task(Task::Directory {
                        project,
                        path,
                        offset: 0,
                    });
                }
                "open" => press(s, tx),
                "relative" => tx.copy(path),
                "full" => tx.copy(
                    std::path::Path::new(live(s).app.checkout_directory(&project).as_ref())
                        .join(path)
                        .to_string_lossy(),
                ),
                "reveal" => live_mut(s).app.task(Task::Reveal { project, path }),
                "attach" if Draft::for_file(live(s), &project) == owner => {
                    let l = live_mut(s);
                    match owner {
                        Some(Draft::Home(_)) => l.app.home_attach_file(path),
                        Some(Draft::Session(i)) => l.app.attach_file(i, path),
                        _ => {}
                    }
                }
                "close" => crate::panels::close_file(live_mut(s), &project, &path),
                _ => {}
            });
        })
}
