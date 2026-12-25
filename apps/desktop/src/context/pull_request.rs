use super::{Anchor, Item, Menu, show};
use crate::{Workspace, live::live, quiet_button, ui};
use rune::El;
use rune_kit::{Kit, glyphs};

pub(crate) fn actions(el: El, project: String, url: String) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        open(s, &project, &url, Anchor::Point(at));
    })
}

const MORE: &str = "pr-more";

pub(crate) fn button(s: &Workspace, k: &Kit, project: String, url: String) -> El {
    quiet_button(&ui::MORE, "Pull request actions")
        .expanded(super::is_open_for(s, MORE))
        .on_press(move |s: &mut Workspace| {
            open(
                s,
                &project,
                &url,
                Anchor::Trigger {
                    key: MORE.into(),
                    menu: "pr-actions",
                    label: "Pull request actions",
                },
            );
        })
        .build(k)
        .key(MORE)
        .has_popup(rune::HasPopup::Menu)
}

fn open(s: &mut Workspace, project: &str, url: &str, anchor: Anchor) {
    let inline = matches!(anchor, Anchor::Trigger { .. });
    let origin = if inline {
        MORE.into()
    } else {
        crate::code_view::source_key(url, "pull-request")
    };
    let mut menu = Menu::new();
    if !inline {
        menu = menu.item(Item::new("open", "Open pull request").icon(&ui::BRANCH));
    }
    if live(s).can_split_review() {
        menu = menu.item(
            Item::new("split", "Open in split right")
                .icon(crate::split::SplitOrientation::Vertical.icon())
                .shortcut("⇧↵"),
        );
    }
    if !inline {
        menu = menu.item(Item::new("browser", "Open in browser").icon(&ui::EXTERNAL));
    }
    let mut menu = menu
        .separator()
        .item(Item::new("copy", "Copy pull request URL").icon(&glyphs::COPY));
    let project = project.to_owned();
    let url = url.to_owned();
    let branch = live(s)
        .app
        .services
        .reviews
        .get(&(project.clone(), url.clone()))
        .and_then(|r| r.details())
        .map(|d| d.head_ref_name.clone())
        .filter(|b| !b.is_empty());
    if branch.is_some() {
        menu = menu.item(Item::new("branch", "Copy head branch").icon(&ui::BRANCH));
    }
    show(s, anchor, origin, menu, move |s, pick, tx| match pick {
        "open" | "split" => {
            crate::overview::open_pull_request(s, project, url, pick == "split", tx)
        }
        "browser" => {
            let _ = tx.open_url(&url);
        }
        "copy" => tx.copy(url),
        "branch" => {
            if let Some(branch) = branch {
                tx.copy(branch);
            }
        }
        _ => {}
    });
}
