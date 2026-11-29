use super::{Draft, Item, Kind, open};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
};
use caelum_core::application::HandoffSource;

pub(super) fn branch<'a>(l: &'a Live, draft: &Draft) -> Option<&'a str> {
    if let Some(vm) = draft.checkout(l) {
        return vm.branch();
    }
    let path = draft.project(l)?;
    l.app
        .services
        .checkouts
        .get(path)
        .and_then(|c| c.git.as_ref())
        .and_then(|g| g.branch.as_deref())
        .or_else(|| {
            l.app
                .services
                .worktrees(l.app.group_path(path))?
                .worktrees
                .iter()
                .find(|t| t.project.path == path)?
                .branch
                .as_deref()
        })
        .or_else(|| match draft {
            Draft::Session(i) => l.app.session_branch(&l.app.sessions[*i]),
            _ => None,
        })
}

fn navigate(s: &mut Workspace, draft: &Draft, path: &str) {
    let l = live_mut(s);
    match draft {
        Draft::Home(_) => l.app.home_select_project(path.into()),
        Draft::Session(i) if l.app.sessions[*i].unbound => {
            l.app.attach_to_project(*i, path.into());
        }
        Draft::Session(i) if l.app.sessions[*i].scope.project == path => {}
        Draft::Session(_) if l.split.is_visible(l.window_width.get()) => {
            crate::split::choose_checkout(s, path);
        }
        _ => crate::checkouts::select(s, path),
    }
    live_mut(s).focus();
}

fn projects(s: &Workspace, owner: &Draft) -> Vec<Item> {
    let l = live(s);
    let mut items = Vec::new();
    if matches!(owner, Draft::Home(_)) {
        items.push(
            Item::new(
                "home-project-general",
                "General",
                "Start without a project",
                |s, _| live_mut(s).app.home_select_general(),
            )
            .current(owner.project(l).is_none()),
        );
    }
    let can_attach = !matches!(owner, Draft::Session(i) if l.app.sessions[*i].unbound && !l.app.can_attach_to_project(*i));
    for p in &l.app.projects {
        let path = p.path.clone();
        let draft = owner.clone();
        let available = can_attach
            && l.app
                .services
                .worktrees(l.app.group_path(&path))
                .and_then(|c| c.worktrees.iter().find(|t| t.project.path == path))
                .is_none_or(|t| t.available);
        items.push(
            Item::new(
                format!("composer-project-{path}"),
                &p.name,
                &p.path,
                move |s, _| {
                    if draft.project(live(s)) != Some(&path) {
                        navigate(s, &draft, &path);
                    }
                },
            )
            .enabled(available)
            .current(owner.project(l) == Some(&p.path)),
        );
    }
    if matches!(owner, Draft::Home(_)) {
        items.push(Item::new(
            "home-open-project",
            "Open project…",
            "Choose a folder",
            crate::home::open_project,
        ));
    } else if let Draft::Session(i) = owner
        && l.app.sessions[*i].unbound
    {
        let i = *i;
        items.push(
            Item::new(
                "composer-attach-project",
                "Attach to project…",
                "Choose a folder for this conversation",
                move |_, tx| crate::live::attach_folder(i, tx),
            )
            .enabled(l.app.can_attach_to_project(i)),
        );
    } else {
        items.push(Item::new(
            "composer-open-project",
            "Open project…",
            "Choose a folder",
            crate::live::open_project,
        ));
    }
    items
}

fn target(s: &Workspace, owner: &Draft) -> Vec<Item> {
    let l = live(s);
    let checkout = owner.checkout(l);
    let local = checkout.map(|v| v.source.project.clone());
    let draft = owner.clone();
    let mut items = vec![
        Item::new(
            "target-local",
            "Local machine",
            local.as_deref().unwrap_or("Use this checkout").to_owned(),
            move |s, _| {
                if let Some(p) = &local {
                    navigate(s, &draft, p);
                }
            },
        )
        .current(checkout.is_none())
        .enabled(checkout.is_none_or(|v| l.app.project_is_open(&v.source.project))),
    ];
    if let Some(vm) = checkout {
        let id = match owner {
            Draft::Boat(id, _) => Some(id.as_str()),
            _ => owner
                .project(l)
                .and_then(caelum_core::remote::native::checkout_id),
        };
        if let Some(id) = id {
            let id = id.to_owned();
            items.push(
                Item::new(
                    "target-machine-stats",
                    vm.title(),
                    "Remote VM · machine stats",
                    move |s, _| crate::remote::inspect_machine(live_mut(s), &id),
                )
                .current(true),
            );
        }
    } else {
        let session = match owner {
            Draft::Session(i) => Some(*i),
            _ => None,
        };
        let linked = session.and_then(|i| l.app.linked_vm(i)).is_some();
        let blocker = session
            .filter(|_| !linked)
            .and_then(|i| l.app.handoff_blocker(HandoffSource::Composer(i)));
        items.push(
            Item::new(
                "continue-on-vm",
                if linked {
                    "Linked VM…"
                } else {
                    "Remote VM…"
                },
                blocker.unwrap_or(if linked {
                    "Inspect or open the linked conversation"
                } else {
                    "Continue this draft on a VM"
                }),
                move |s, _| crate::remote::handoff(s, session),
            )
            .enabled(blocker.is_none()),
        );
    }
    items
}

pub(super) fn items(s: &Workspace, owner: &Draft, kind: Kind) -> Vec<Item> {
    if matches!(kind, Kind::Project) {
        return projects(s, owner);
    }
    if matches!(kind, Kind::Target) {
        return target(s, owner);
    }
    let l = live(s);
    let Some(project) = owner.project(l) else {
        return vec![Item::new(
            "context-choose-project",
            "Choose a project…",
            "Branches and checkouts belong to a project",
            |s, _| open(s, Kind::Project),
        )];
    };
    let vm = owner.checkout(l);
    let root = l.app.group_path(vm.map_or(project, |v| &v.source.project));
    let provider = owner.provider(l);
    let mut items = Vec::new();
    if kind == Kind::Branch {
        if vm.is_none()
            && let Some(listing) = l.app.services.worktrees(root)
        {
            for tree in &listing.worktrees {
                let path = tree.project.path.clone();
                let owned = owner.clone();
                let enabled = tree.available && l.app.projects.iter().any(|p| p.path == path);
                items.push(
                    Item::new(
                        format!("branch-checkout-{path}"),
                        tree.branch.as_deref().unwrap_or("Detached HEAD"),
                        path.clone(),
                        move |s, _| navigate(s, &owned, &path),
                    )
                    .current(tree.project.path == project)
                    .enabled(enabled),
                );
            }
            for base in &listing.branches {
                if listing
                    .worktrees
                    .iter()
                    .any(|t| t.branch.as_ref() == Some(base))
                {
                    continue;
                }
                let root = root.to_owned();
                let name = base.clone();
                items.push(Item::new(
                    format!("branch-base-{name}"),
                    base,
                    "Start a new worktree from this branch",
                    move |s, _| crate::worktree::open_from(s, root.clone(), provider, Some(&name)),
                ));
            }
        }
        if items.is_empty() {
            items.push(
                Item::new(
                    "branch-current",
                    branch(l, owner).unwrap_or("No branch"),
                    "Current checkout",
                    |_, _| {},
                )
                .current(true),
            );
        }
    } else {
        items.push(
            Item::new(
                "checkout-current",
                "Current checkout",
                branch(l, owner).unwrap_or(project),
                |_, _| {},
            )
            .current(true),
        );
    }
    let root = root.to_owned();
    let enabled = vm.is_none_or(|v| l.app.project_is_open(&v.source.project));
    items.push(
        Item::new(
            "checkout-new",
            "New worktree…",
            if vm.is_some() {
                "Start in a worktree of the local source project"
            } else {
                "Choose a base branch and create a checkout"
            },
            move |s, _| crate::worktree::open_from(s, root.clone(), provider, None),
        )
        .enabled(enabled),
    );
    items
}
