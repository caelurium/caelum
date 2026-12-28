use super::{Target, inspector};
use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    ui,
};
use caelum_core::application::Workspace as Application;
use caelum_protocol::{GitWorktree, ProjectInfo};
use rune::{El, col};
use rune_kit::{CheckboxColors, Kit, ScrollBar};

pub(super) fn count(l: &Live) -> usize {
    l.app
        .projects
        .iter()
        .filter(|p| l.app.group_path(&p.path) == p.path)
        .filter_map(|p| l.app.services.worktrees(&p.path))
        .flat_map(|list| &list.worktrees)
        .filter(|tree| !tree.main)
        .count()
}

pub(crate) fn scoped(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let owner = l.checkouts.project.as_deref();
    let rows = if owner.and_then(|p| l.app.native_checkout(p)).is_some() {
        crate::worktree::view(s, k, layers)
    } else {
        project_list(s, k, layers, owner, "", None).0
    }
    .max_w(944.0)
    .px(12.0)
    .pt(16.0)
    .self_center();
    crate::panels::scroll(rows)
        .key("worktrees-scroll")
        .scroll_bar(k)
}

pub(super) fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> (El, Option<El>) {
    let state = &live(s).overview;
    let cursor = state
        .cursor
        .as_ref()
        .filter(|_| state.frame.borrow().side_by_side);
    // The default unchecked outline blends into the full-row selection.
    let mut kit = k.clone();
    kit.metrics.checkbox = Some(CheckboxColors {
        unchecked_border: Some(k.c.border_strong),
        ..CheckboxColors::kit(k)
    });
    project_list(s, &kit, layers, None, &state.search.text, cursor)
}

pub(super) fn refresh(s: &mut Workspace) {
    let l = live_mut(s);
    let roots: Vec<_> = projects(&l.app, None, &l.overview.search.text)
        .map(|(root, _)| root.path.clone())
        .collect();
    for project in roots {
        checkouts::refresh_worktrees(l, &project);
    }
}

/// Inline creation and the displayed worktrees must agree on which projects
/// a search still includes, or editing the filter can discard a live form.
pub(crate) fn matching<'a>(
    app: &'a Application,
    root: &ProjectInfo,
    query: &str,
) -> Option<Vec<&'a GitWorktree>> {
    let terms = checkouts::checkout_query(query, root);
    let trees: Vec<_> = app
        .services
        .worktrees(&root.path)
        .into_iter()
        .flat_map(|l| &l.worktrees)
        .filter(|t| !t.main)
        .filter(|t| {
            terms.is_empty()
                || ui::picker::matches_terms(
                    &terms,
                    &[
                        checkouts::display_name(app, t),
                        checkouts::name(t),
                        &t.path,
                        checkouts::worktree_branch(app, t),
                    ],
                )
        })
        .collect();
    (terms.is_empty() || !trees.is_empty()).then_some(trees)
}

fn projects<'a>(
    app: &'a Application,
    owner: Option<&'a str>,
    query: &'a str,
) -> impl Iterator<Item = (&'a ProjectInfo, Vec<&'a GitWorktree>)> {
    let query = query.trim().to_lowercase();
    app.projects
        .iter()
        .filter(move |p| {
            owner.is_none_or(|path| path == p.path) && app.group_path(&p.path) == p.path
        })
        .filter_map(move |root| matching(app, root, &query).map(|trees| (root, trees)))
}

pub(super) fn targets(l: &Live) -> impl Iterator<Item = Target> {
    let app = &l.app;
    projects(app, None, &l.overview.search.text).flat_map(move |(root, trees)| {
        trees
            .into_iter()
            .filter(move |tree| app.checkout_available(&tree.project.path))
            .map(move |tree| Target::Worktree {
                project: tree.project.path.clone(),
                managed: app.is_managed_worktree(&root.path, tree),
            })
    })
}

fn project_list(
    s: &Workspace,
    k: &Kit,
    layers: &mut Vec<El>,
    owner: Option<&str>,
    query: &str,
    cursor: Option<&Target>,
) -> (El, Option<El>) {
    let l = live(s);
    let app = &l.app;
    let mut preview = None;
    let mut list = col()
        .w_full()
        .gap(18.)
        .label("Worktrees")
        .role("list")
        .key("overview-worktrees");
    let mut empty = true;
    for (root, trees) in projects(app, owner, query) {
        // Validate the cursor against the same filtered rows we render. A live
        // refresh may have removed, disabled or changed ownership of the tree.
        if let Some(Target::Worktree { project, managed }) = cursor
            && trees.iter().any(|tree| {
                tree.project.path == *project
                    && app.is_managed_worktree(&root.path, tree) == *managed
            })
            && app.checkout_available(project)
        {
            preview = inspector::worktree(l, project, k);
        }
        let section = checkouts::section(s, k, &root.path, &trees, layers, owner.is_some());
        list = list.child(section.key(crate::code_view::source_key(&root.path, "worktree-group")));
        empty = false;
    }
    if empty {
        list = ui::empty(
            if query.trim().is_empty() {
                "No open projects"
            } else {
                "No matching worktrees"
            },
            "",
            k,
        );
    }
    (list, preview)
}
