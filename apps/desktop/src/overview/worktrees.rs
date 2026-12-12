use crate::{
    Workspace, checkouts,
    live::{Live, live},
    ui,
};
use rune::{El, col};
use rune_kit::{Kit, ScrollBar};

pub(super) fn count(l: &Live) -> usize {
    l.app
        .projects
        .iter()
        .filter(|p| l.app.group_path(&p.path) == p.path)
        .filter_map(|p| l.app.services.worktrees(&p.path))
        .map(|list| list.worktrees.len())
        .sum()
}

pub(crate) fn scoped(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let owner = l.checkouts.project.as_deref();
    let rows = if owner.and_then(|p| l.app.native_checkout(p)).is_some() {
        crate::worktree::view(s, k, layers)
    } else {
        project_list(s, k, layers, owner, "")
    }
    .max_w(944.0)
    .px(12.0)
    .pt(16.0)
    .self_center();
    crate::panels::scroll(rows)
        .key("worktrees-scroll")
        .scroll_bar(k)
}

pub(super) fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    project_list(
        s,
        k,
        layers,
        None,
        &live(s).overview.search.text.trim().to_lowercase(),
    )
}

fn project_list(
    s: &Workspace,
    k: &Kit,
    layers: &mut Vec<El>,
    owner: Option<&str>,
    query: &str,
) -> El {
    let app = &live(s).app;
    let mut list = col()
        .w_full()
        .gap(12.)
        .label("Worktrees")
        .role("list")
        .key("overview-worktrees");
    let mut empty = true;
    for root in app
        .projects
        .iter()
        .filter(|p| app.group_path(&p.path) == p.path && owner.is_none_or(|path| path == p.path))
    {
        let project_matches = format!("{} {}", root.name, root.path)
            .to_lowercase()
            .contains(query);
        let trees: Vec<_> = app
            .services
            .worktrees(&root.path)
            .into_iter()
            .flat_map(|l| &l.worktrees)
            .filter(|t| {
                !t.main
                    && (project_matches
                        || format!(
                            "{} {} {}",
                            checkouts::name(t),
                            t.path,
                            t.branch.as_deref().unwrap_or_default()
                        )
                        .to_lowercase()
                        .contains(query))
            })
            .collect();
        if project_matches || !trees.is_empty() {
            list = list.child(checkouts::section(
                s,
                k,
                &root.path,
                &trees,
                layers,
                owner.is_some(),
            ));
            empty = false;
        }
    }
    if !empty {
        list
    } else if query.is_empty() {
        ui::empty(
            "No open projects",
            "Open a Git repository to create a worktree.",
            k,
        )
    } else {
        ui::empty(
            "No matching worktrees",
            "Try another project, branch, or worktree name.",
            k,
        )
    }
}
