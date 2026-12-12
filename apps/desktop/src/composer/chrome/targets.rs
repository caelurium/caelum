use super::{Draft, Item};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
};
use caelum_core::application::HandoffSource;

pub(super) fn branch<'a>(l: &'a Live, draft: &Draft) -> Option<&'a str> {
    if let Some(vm) = draft.checkout(l).filter(|c| c.ssh_machine_id().is_none()) {
        return vm.branch();
    }
    let path = draft.project(l)?;
    let checkout = l.app.services.checkouts.get(path);
    if let Some(root) = draft.checkout(l).and_then(|c| c.root.as_ref())
        && let Some((branch, _)) =
            checkout.and_then(|c| c.ssh_worktrees.iter().find(|(_, p)| *p == root))
    {
        return Some(branch);
    }
    checkout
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
        Draft::Session(i) if l.app.sessions[*i].scope.project == path => {}
        Draft::Session(_) if l.split.is_visible(l.window_width.get()) => {
            crate::split::choose_checkout(l, path);
        }
        _ => crate::checkouts::select(s, path),
    }
    live_mut(s).focus();
}

pub(super) fn target(s: &Workspace, owner: &Draft) -> Vec<Item> {
    let l = live(s);
    let checkout = owner.checkout(l);
    let ssh = checkout.and_then(|c| c.ssh_machine_id());
    let local_source = match checkout {
        Some(c) if ssh.is_none() => Some(c.source.project.as_str()),
        Some(_) => owner
            .project(l)
            .and_then(|p| l.app.ssh_source(p))
            .filter(|source| l.app.checkout_available(source)),
        None => owner.project(l),
    };
    let personal = ssh.is_some();
    let local = local_source.map(str::to_owned);
    let draft = owner.clone();
    let mut items = vec![
        Item::new(
            "target-local",
            "Local machine",
            local_source.unwrap_or("General"),
            move |s, _| {
                if personal {
                    crate::remote::ssh_target::local(live_mut(s), &draft, local.as_deref());
                } else if let Some(p) = &local {
                    navigate(s, &draft, p);
                }
            },
        )
        .current(checkout.is_none())
        .enabled(
            checkout.is_none()
                || personal
                || local_source.is_some_and(|p| l.app.checkout_available(p)),
        ),
    ];
    for (id, machine) in &l.app.remote.saved.ssh_machines {
        let host = id.clone();
        let current = ssh == Some(id.as_str());
        let project = local_source
            .filter(|_| checkout.is_none() || personal)
            .map(str::to_owned);
        let draft = owner.clone();
        let address = machine.display_address();
        let detail = if !current
            && project.as_deref().is_some_and(|p| {
                owner.provider(l) != caelum_core::application::Provider::Antigravity
                    && l.app.ssh_target(id, p).is_none()
            }) {
            format!("Copy HEAD · {address}")
        } else {
            address
        };
        items.push(
            Item::new(
                format!("target-ssh-{id}"),
                &machine.name,
                detail,
                move |s, _| {
                    crate::remote::ssh_target::open(live_mut(s), &draft, &host, project.as_deref());
                },
            )
            .current(current),
        );
    }
    if let Some(vm) = checkout {
        let id = match owner {
            Draft::Boat(id, _) => Some(id.as_str()),
            _ => owner
                .project(l)
                .and_then(caelum_core::remote::native::checkout_id),
        };
        if let Some(id) = id.filter(|_| !personal || !matches!(owner, Draft::Home(_))) {
            if matches!(owner, Draft::Session(_)) {
                let machine = id.to_owned();
                items.push(Item::new(
                    "target-machine-conversations",
                    "Conversations…",
                    vm.title(),
                    move |s, tx| crate::commands::sessions::open_machine(s, machine.clone(), tx),
                ));
            }
            let id = id.to_owned();
            let (label, detail) = if ssh.is_some() {
                ("Connection details…", vm.title())
            } else {
                (vm.title(), "Remote VM · machine stats")
            };
            items.push(
                Item::new("target-machine-stats", label, detail, move |s, _| {
                    crate::remote::inspect_machine(live_mut(s), &id)
                })
                .current(ssh.is_none()),
            );
        }
    } else {
        let source = match owner {
            Draft::Home(_) => HandoffSource::HomeDraft,
            Draft::Session(i) => HandoffSource::Composer(*i),
            Draft::Boat(..) => return items,
        };
        let linked = source.session().and_then(|i| l.app.linked_vm(i)).is_some();
        let blocker = if linked {
            None
        } else {
            l.app.handoff_blocker(source)
        };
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
                move |s, _| crate::remote::handoff(s, source),
            )
            .enabled(blocker.is_none()),
        );
    }
    if !matches!(owner, Draft::Boat(..)) && owner.project(l).is_some() {
        items.extend(branches(s, owner));
    }
    items
}

pub(super) fn branches(s: &Workspace, owner: &Draft) -> Vec<Item> {
    let l = live(s);
    let Some(project) = owner.project(l) else {
        return vec![];
    };
    let ssh = owner.checkout(l).and_then(|c| c.ssh_machine_id());
    let vm = owner.checkout(l).filter(|_| ssh.is_none());
    let root = l.app.worktree_project(project);
    let ready = ssh.is_none() || crate::remote::native::git_ready(l, project);
    let provider = owner.provider(l);
    let current_branch = branch(l, owner);
    let switching = l
        .app
        .services
        .busy(&caelum_core::application::Task::SwitchBranch {
            project: project.into(),
            branch: String::new(),
        });
    let mut items = Vec::new();
    if vm.is_none()
        && let Some(listing) = l.app.services.worktrees(root)
    {
        let mut shown_branches = Vec::new();
        let mut checked_out_elsewhere = Vec::new();
        for tree in &listing.worktrees {
            let path = tree.project.path.clone();
            let current = tree.project.path == project;
            let switchable = tree.available
                && tree.prunable.is_none()
                && l.app.projects.iter().any(|p| p.path == path);
            if !switchable && !current {
                if tree.available
                    && tree.prunable.is_none()
                    && let Some(branch) = tree.branch.as_deref()
                {
                    checked_out_elsewhere.push((branch, tree.path.as_str()));
                }
                continue;
            }
            if let Some(branch) = tree.branch.as_deref() {
                shown_branches.push(branch);
            }
            let owned = owner.clone();
            items.push(
                Item::new(
                    format!("branch-checkout-{path}"),
                    tree.branch.as_deref().unwrap_or("Detached HEAD"),
                    path.clone(),
                    move |s, _| navigate(s, &owned, &path),
                )
                .current(current)
                .enabled(switchable),
            );
        }
        for base in &listing.branches {
            if shown_branches.iter().any(|b| *b == base) {
                continue;
            }
            if let Some((_, other_path)) = checked_out_elsewhere.iter().find(|(b, _)| *b == base) {
                items.push(
                    Item::new(
                        format!("branch-external-{base}"),
                        base,
                        format!("Checked out in {other_path}"),
                        |_, _| {},
                    )
                    .enabled(false),
                );
                continue;
            }
            let is_current = current_branch == Some(base.as_str());
            let checkout = project.to_owned();
            let name = base.clone();
            if ssh.is_some()
                && let Some(path) = l
                    .app
                    .services
                    .checkouts
                    .get(project)
                    .and_then(|c| c.ssh_worktrees.get(base))
                    .cloned()
            {
                let owned = owner.clone();
                items.push(
                    Item::new(
                        format!("branch-checkout-{path}"),
                        base,
                        path.clone(),
                        move |s, _| {
                            if !is_current
                                && let Ok(scope) =
                                    live_mut(s).app.register_ssh_worktree(&checkout, &path)
                            {
                                navigate(s, &owned, &scope.project);
                            }
                        },
                    )
                    .current(is_current)
                    .enabled(!switching && ready),
                );
                continue;
            }
            items.push(
                Item::new(
                    format!("branch-switch-{name}"),
                    base,
                    if is_current {
                        "Current checkout"
                    } else {
                        "Switch branch"
                    },
                    move |s, _| {
                        if !is_current {
                            live_mut(s)
                                .app
                                .task(caelum_core::application::Task::SwitchBranch {
                                    project: checkout.clone(),
                                    branch: name.clone(),
                                });
                        }
                    },
                )
                .current(is_current)
                .enabled(!switching && ready),
            );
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
    let root = root.to_owned();
    let enabled = ready && vm.is_none_or(|v| l.app.project_is_open(&v.source.project));
    let create = Item::new(
        "checkout-new",
        "New worktree…",
        if ssh.is_some() {
            "Create on this SSH machine"
        } else if vm.is_some() {
            "Start in a worktree of the local source project"
        } else {
            "Choose a base branch"
        },
        move |s, _| crate::worktree::open_from(s, root.clone(), provider, None),
    )
    .enabled(enabled && !switching);
    if ssh.is_some() {
        items.insert(0, create);
    } else {
        items.push(create);
    }
    items
}
