use super::{Draft, Item};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
};
use caelum_core::application::HandoffSource;
use std::{collections::HashMap, rc::Rc};

pub(super) fn branch<'a>(l: &'a Live, draft: &Draft) -> Option<&'a str> {
    if let Some(vm) = draft.checkout(l).filter(|c| c.ssh_machine_id().is_none()) {
        return vm.branch();
    }
    let path = draft.project(l)?;
    let branch = crate::checkouts::branch_label(&l.app, path);
    if branch.is_some()
        || l.app
            .services
            .checkouts
            .get(path)
            .is_some_and(|c| c.git.is_some())
    {
        return branch;
    }
    l.app
        .services
        .worktrees(l.app.group_path(path))
        .and_then(|listing| listing.worktrees.iter().find(|t| t.project.path == path))
        .and_then(|tree| tree.branch.as_deref())
        .or_else(|| match draft {
            Draft::Session(i) => l.app.session_branch(&l.app.sessions[*i]),
            _ => None,
        })
}

fn navigate(s: &mut Workspace, draft: &Draft, path: &str) {
    let l = live_mut(s);
    match draft {
        Draft::Session(i) if l.app.sessions[*i].scope.project == path => {}
        Draft::Session(i) if l.retarget_draft(*i, path) => {}
        Draft::Session(_) if l.split.is_visible(l.window_width.get()) => {
            crate::split::choose_checkout(l, path);
        }
        _ => crate::checkouts::select(s, path),
    }
    live_mut(s).focus();
}

pub(super) fn projects(s: &Workspace, owner: &Draft) -> Vec<Item> {
    let l = live(s);
    let current = owner.project(l).map(|path| l.app.session_group(path));
    l.app
        .projects
        .iter()
        .filter(|p| l.app.group_path(&p.path) == p.path && l.app.checkout_available(&p.path))
        .map(|p| {
            let path = p.path.clone();
            let draft = owner.clone();
            let selected = current == Some(path.as_str());
            Item::new(
                format!("draft-project-{path}"),
                &p.name,
                &p.path,
                move |s, _| {
                    if !selected {
                        navigate(s, &draft, &path);
                    }
                },
            )
            .current(selected)
        })
        .collect()
}

pub(super) fn machines(s: &Workspace, owner: &Draft) -> Vec<Item> {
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
            local_source.unwrap_or("No project"),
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
    for (id, machine) in crate::remote::ssh_machines(l) {
        let host = id.clone();
        let current = ssh == Some(id.as_str());
        let project = local_source
            .filter(|_| checkout.is_none() || personal)
            .map(str::to_owned);
        let draft = owner.clone();
        let address = machine.display_address();
        let prepare = !current
            && project.as_deref().is_some_and(|p| {
                owner.provider(l) != caelum_core::application::Provider::Antigravity
                    && l.app.ssh_target(id, p).is_none()
            });
        let compact = address == machine.name;
        let detail = if prepare && compact {
            "Clone repo".into()
        } else if prepare {
            format!("Clone repo · {address}")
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
            .current(current)
            .compact(compact && !prepare),
        );
    }
    if let Some(vm) = checkout {
        let id = match owner {
            Draft::Boat(id, _) => Some(id.as_str()),
            _ => owner
                .project(l)
                .and_then(caelum_core::remote::native::checkout_id),
        };
        if let Some(id) = id {
            if matches!(owner, Draft::Session(_)) {
                let machine = id.to_owned();
                items.push(
                    Item::new(
                        "target-machine-conversations",
                        "Conversations…",
                        vm.title(),
                        move |s, tx| {
                            crate::commands::sessions::open_machine(s, machine.clone(), tx)
                        },
                    )
                    .compact(true),
                );
            }
            let id = id.to_owned();
            let (label, detail) = if ssh.is_some() {
                ("Machine stats…", vm.title())
            } else {
                (vm.title(), "Remote VM · machine stats")
            };
            items.push(
                Item::new("target-machine-stats", label, detail, move |s, _| {
                    crate::remote::inspect_machine(live_mut(s), &id)
                })
                .current(ssh.is_none())
                .compact(ssh.is_some()),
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
            .enabled(blocker.is_none())
            .compact(blocker.is_none()),
        );
    }
    items
}

pub(super) fn worktrees_and_branches(s: &Workspace, owner: &Draft) -> (Vec<Item>, Vec<Item>) {
    let l = live(s);
    if matches!(owner, Draft::Boat(..)) {
        return (vec![], vec![]);
    }
    let Some(project) = owner.project(l) else {
        return (vec![], vec![]);
    };
    let checkout = owner.checkout(l);
    let ssh = checkout.and_then(|c| c.ssh_machine_id());
    let vm = checkout.filter(|_| ssh.is_none());
    let root = l.app.worktree_project(project);
    let ready = ssh.is_none() || crate::remote::native::git_ready(l, project);
    let provider = owner.provider(l);
    let current_branch = branch(l, owner);
    let switching = l.app.services.busy(&super::switch_task(project));
    let creating = l
        .app
        .services
        .busy(&caelum_core::application::Task::CreateWorktree {
            project: root.into(),
            branch: String::new(),
            base: String::new(),
            directory: String::new(),
        });
    let mut worktrees = Vec::new();
    let mut branches = Vec::new();
    let mut quick_create = None;
    if vm.is_none()
        && let Some(listing) = l.app.services.worktrees(root)
    {
        if ssh.is_none() && !listing.default_base.is_empty() {
            let base = listing.default_base.clone();
            let suggested = caelum_core::worktrees::suggested_branch(listing);
            let root_owned = root.to_owned();
            let owned = owner.clone();
            quick_create = Some(
                Item::new(
                    "checkout-quick-new",
                    "New worktree",
                    format!("{suggested} from {base}"),
                    move |s, _| {
                        let l = live_mut(s);
                        let destination = match &owned {
                            Draft::Home(_) => caelum_core::application::WorktreeDestination::Home(
                                l.app.home.generation(),
                            ),
                            Draft::Session(i) if l.app.sessions[*i].composer_draft() => {
                                caelum_core::application::WorktreeDestination::Draft(*i)
                            }
                            Draft::Session(i) if Some(*i) != l.app.selected => {
                                caelum_core::application::WorktreeDestination::Background(provider)
                            }
                            Draft::Session(_) => {
                                caelum_core::application::WorktreeDestination::Session(provider)
                            }
                            Draft::Boat(..) => return,
                        };
                        let task = caelum_core::application::Task::CreateWorktree {
                            project: root_owned.clone(),
                            branch: suggested.clone(),
                            base: base.clone(),
                            directory: l.app.preferences.worktree_directory.clone(),
                        };
                        l.app.create_worktree(task, destination);
                    },
                )
                .compact(true)
                .enabled(ready && !switching && !creating),
            );
        }
        // A displayed worktree takes precedence over an external checkout.
        let mut checked_out = HashMap::with_capacity(listing.worktrees.len());
        for tree in &listing.worktrees {
            let path = &tree.project.path;
            let current = path == project;
            let switchable =
                tree.available && tree.prunable.is_none() && l.app.checkout_available(path);
            if !switchable && !current {
                if tree.available
                    && tree.prunable.is_none()
                    && let Some(branch) = tree.branch.as_deref()
                {
                    checked_out
                        .entry(branch)
                        .or_insert(Some(tree.path.as_str()));
                }
                continue;
            }
            let branch = if current {
                current_branch
            } else {
                tree.branch.as_deref()
            };
            if let Some(branch) = branch {
                checked_out.insert(branch, None);
            }
            let owned = owner.clone();
            let display = crate::checkouts::display_name(&l.app, tree);
            let title = if display != crate::checkouts::name(tree) || tree.label.is_some() {
                match branch {
                    Some(b) if b != display => format!("{display} · {b}"),
                    _ => display.to_owned(),
                }
            } else {
                branch.unwrap_or("Detached HEAD").to_owned()
            };
            let destination = path.clone();
            worktrees.push(
                Item::new(
                    format!("branch-checkout-{path}"),
                    title,
                    path,
                    move |s, _| navigate(s, &owned, &destination),
                )
                .current(current)
                .enabled(switchable),
            );
        }
        let ssh_root = checkout.and_then(|c| c.root.as_ref());
        let ssh_worktrees = l
            .app
            .services
            .checkouts
            .get(project)
            .map(|c| &c.ssh_worktrees);
        let path: Rc<str> = project.into();
        branches.reserve(listing.branches.len());
        for base in &listing.branches {
            if let Some(other) = checked_out.get(base.as_str()) {
                let Some(other_path) = other else { continue };
                branches.push(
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
            let checkout = path.clone();
            if ssh.is_some()
                && let Some(path) = if is_current {
                    ssh_root
                } else {
                    // A late worktree listing can still map the previous branch to this root.
                    ssh_worktrees
                        .and_then(|trees| trees.get(base))
                        .filter(|path| Some(*path) != ssh_root)
                }
            {
                let owned = owner.clone();
                let path = path.clone();
                worktrees.push(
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
            let name = base.clone();
            branches.push(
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
                                    project: checkout.to_string(),
                                    branch: name.clone(),
                                });
                        }
                    },
                )
                .current(is_current)
                .compact(true)
                .enabled(!switching && ready),
            );
        }
    }
    if (worktrees.is_empty() && branches.is_empty())
        || (ssh.is_some()
            && current_branch.is_some()
            && !worktrees.iter().chain(&branches).any(|i| i.selected))
    {
        worktrees.push(
            Item::new(
                "branch-current",
                current_branch.unwrap_or("No branch"),
                "Current checkout",
                |_, _| {},
            )
            .current(true)
            .compact(true),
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
            "Choose a base branch or name"
        },
        move |s, _| crate::worktree::open_from(s, root.clone(), provider, None),
    )
    .compact(vm.is_none())
    .enabled(enabled && !switching);
    // Keep creation actions in reach right below the current worktree.
    if let Some(current) = worktrees.iter().position(|item| item.selected) {
        worktrees[..=current].rotate_right(1);
    }
    let insert_at = usize::from(worktrees.first().is_some_and(|i| i.selected));
    worktrees.insert(insert_at, create);
    if let Some(quick) = quick_create {
        worktrees.insert(insert_at, quick);
    }
    (worktrees, branches)
}
