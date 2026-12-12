use crate::{checkouts, live::Live};

use super::{Action, BadgeTone, Entry, Section};

pub(super) fn append_entries(l: &Live, split: bool, entries: &mut Vec<Entry>) {
    let app = &l.app;
    for checkout in &app.projects {
        let path = checkout.path.as_str();
        if split && !super::splits::checkout_allowed(l, path) {
            continue;
        }
        let root = app.group_path(path);
        let tree = app
            .services
            .worktrees(root)
            .and_then(|list| list.worktrees.iter().find(|tree| tree.project.path == path));
        if !app.checkout_available(path) {
            continue;
        }
        let is_active = checkouts::navigation_path(l) == Some(path);
        let title = if root == path {
            checkout.name.clone()
        } else {
            let name = tree.map_or(checkout.name.as_str(), checkouts::name);
            format!("{} / {name}", checkouts::project_name(app, root))
        };
        let detail = super::destinations::branch(app, path, tree)
            .map_or_else(|| path.to_owned(), |branch| format!("{branch} · {path}"));
        entries.push(Entry::new(
            Section::Projects,
            title,
            detail,
            None,
            is_active.then_some(("Active", BadgeTone::Muted)),
            if root == path {
                "project repository"
            } else {
                "worktree checkout"
            },
            Action::SelectCheckout(checkout.path.clone()),
        ));
    }
}

pub(super) fn pull_requests(l: &Live, query: &str, entries: &mut Vec<Entry>) {
    for (project, pr) in crate::overview::matching_pull_requests(&l.app, query) {
        let name = checkouts::project_name(&l.app, l.app.group_path(project));
        entries.push(Entry::new(
            Section::PullRequests,
            format!("#{} {}", pr.number, pr.title),
            format!("{name} · into {}", pr.base_ref_name),
            None,
            pr.is_draft.then_some(("Draft", BadgeTone::Muted)),
            "",
            Action::Review {
                project: project.to_owned(),
                url: pr.url.clone(),
            },
        ));
    }
}
