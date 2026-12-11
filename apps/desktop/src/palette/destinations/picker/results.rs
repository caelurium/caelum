use std::collections::{HashMap, HashSet};

use caelum_core::application::Workspace as Application;
use caelum_core::remote::Phase;

use crate::live::Live;
use crate::panels::Screen;

use super::super::switch;
use super::Picker;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Choice {
    General,
    Project(String),
    Local(String),
    Vm(String),
    Ssh(String),
}

impl Choice {
    pub(super) fn key(&self) -> String {
        match self {
            Self::General => "launch-general".to_owned(),
            Self::Project(path) | Self::Local(path) => crate::code_view::source_key(path, "launch"),
            Self::Vm(id) => format!("launch-vm-{id}"),
            Self::Ssh(id) => format!("launch-ssh-{id}"),
        }
    }
}

pub(super) struct Group {
    pub(super) project: String,
    pub(super) name: String,
    pub(super) duplicate_name: bool,
    pub(super) available: bool,
    pub(super) selected: bool,
    pub(super) parent_matches: bool,
    pub(super) expanded: bool,
    pub(super) disclosure: Option<String>,
    pub(super) current_child: Option<String>,
    pub(super) first_choice: usize,
    pub(super) children: Vec<Child>,
}

pub(super) struct Child {
    pub(super) name: String,
    pub(super) detail: String,
    pub(super) branch: Option<String>,
    pub(super) path: String,
    pub(super) vm: Option<String>,
    pub(super) available: bool,
    pub(super) selected: bool,
}

impl Child {
    pub(super) fn choice(&self) -> Choice {
        match &self.vm {
            Some(id) => Choice::Vm(id.clone()),
            None => Choice::Local(self.path.clone()),
        }
    }
}

pub(super) struct Results {
    pub(super) general: bool,
    pub(super) groups: Vec<Group>,
    pub(super) ssh: Vec<String>,
    pub(super) choices: Vec<Choice>,
}

impl Results {
    pub(super) fn new(l: &Live, picker: &Picker, query: &str) -> Self {
        let app = &l.app;
        let query = query.trim().to_lowercase();
        let matches = |value: &str| value.to_lowercase().contains(&query);
        let home = l.panels.screen == Screen::Home;
        let selected = crate::checkouts::displayed_checkout(l);
        let mut choices = Vec::new();
        let general = home && (query.is_empty() || "general".contains(&query));
        if general {
            choices.push(Choice::General);
        }
        let mut groups = Vec::new();
        let mut seen = HashSet::new();
        let roots: Vec<_> = app
            .projects
            .iter()
            .filter(|project| {
                app.group_path(&project.path) == project.path && seen.insert(&project.path)
            })
            .collect();
        let mut names = HashMap::new();
        for project in &roots {
            *names.entry(project.name.as_str()).or_insert(0) += 1;
        }
        for project in roots {
            let name_match = matches(&project.name);
            let project_match = name_match || matches(&project.path);
            let exact_project =
                project.name.to_lowercase() == query || project.path.to_lowercase() == query;
            let expanded = picker.expanded.contains(&project.path);
            let mut children = children(l, project, selected.as_deref(), &query, expanded);
            let current_child = children.iter().find(|child| child.selected).map(|child| {
                let kind = if child.vm.is_some() { "VM" } else { "worktree" };
                format!("Current {kind}: {}", child.name)
            });
            let child_matches = |child: &Child| {
                if name_match || exact_project {
                    return child.name.to_lowercase() == query
                        || child
                            .branch
                            .as_deref()
                            .is_some_and(|branch| branch.to_lowercase() == query);
                }
                matches(&child.name)
                    || child.branch.as_deref().is_some_and(matches)
                    || (!project_match && matches(&child.path))
            };
            // A project/path hit alone shouldn't pull in every descendant. A worktree
            // named "shell" still matches if the project's own directory contains "shell".
            let browse = project_match && (query.is_empty() || !children.iter().any(child_matches));
            let parent_match =
                browse || exact_project || checkout_branch(app, &project.path).is_some_and(matches);
            let disclosure = (browse && !children.is_empty()).then(|| {
                let vms = children.iter().filter(|child| child.vm.is_some()).count();
                let kind = if vms == 0 {
                    "Worktrees"
                } else if vms == children.len() {
                    "VMs"
                } else {
                    "Checkouts"
                };
                format!("{kind} {}", children.len())
            });
            if browse {
                if !expanded {
                    children.clear();
                }
            } else {
                children.retain(child_matches);
            }
            if !parent_match && children.is_empty() {
                continue;
            }
            let available = app.checkout_available(&project.path);
            let first_choice = choices.len();
            if available && parent_match {
                choices.push(Choice::Project(project.path.clone()));
            }
            choices.extend(
                children
                    .iter()
                    .filter(|child| child.available)
                    .map(Child::choice),
            );
            groups.push(Group {
                project: project.path.clone(),
                name: project.name.clone(),
                duplicate_name: names[project.name.as_str()] > 1,
                available,
                selected: selected.as_deref() == Some(project.path.as_str()),
                parent_matches: parent_match,
                expanded,
                disclosure,
                current_child,
                first_choice,
                children,
            });
        }
        let mut ssh = Vec::new();
        for (id, machine) in &app.remote.saved.ssh_machines {
            let destination = match machine.port {
                Some(port) => format!("{}:{port}", machine.destination),
                None => machine.destination.clone(),
            };
            let mut terms = format!("{} {destination} ssh", machine.name);
            for checkout in app
                .remote
                .saved
                .checkouts
                .values()
                .filter(|checkout| checkout.ssh_machine_id() == Some(id.as_str()))
            {
                terms.push_str(&format!(
                    " {} {} {}",
                    if checkout.opencode_runner {
                        "OpenCode"
                    } else {
                        "Codex"
                    },
                    checkout.source.repository,
                    checkout.branch().unwrap_or("")
                ));
            }
            if query.is_empty() || matches(&terms) {
                choices.push(Choice::Ssh(id.clone()));
                ssh.push(id.clone());
            }
        }
        Self {
            general,
            groups,
            ssh,
            choices,
        }
    }
}

fn children(
    l: &Live,
    project: &caelum_protocol::ProjectInfo,
    selected: Option<&str>,
    query: &str,
    expanded: bool,
) -> Vec<Child> {
    let app = &l.app;
    let mut locals = Vec::new();
    let listing = app.services.worktrees(&project.path);
    let mut seen = HashSet::new();
    for saved in app.projects.iter().filter(|saved| {
        saved.path != project.path
            && app.project_roots.get(&saved.path) == Some(&project.path)
            && seen.insert(&saved.path)
            && app.checkout_available(&saved.path)
    }) {
        let tree = listing.and_then(|listing| {
            listing
                .worktrees
                .iter()
                .find(|tree| tree.project.path == saved.path)
        });
        let branch = tree.map_or_else(
            || checkout_branch(app, &saved.path),
            |tree| tree.branch.as_deref(),
        );
        // Only read session activity for rows the user is browsing or searching.
        let detail = if expanded || !query.is_empty() {
            worktree_detail(app, &project.path, tree, query)
        } else {
            String::new()
        };
        locals.push(Child {
            name: tree
                .map_or(saved.name.as_str(), crate::checkouts::name)
                .to_owned(),
            detail,
            branch: branch.map(str::to_owned),
            selected: selected == Some(saved.path.as_str()),
            available: true,
            path: saved.path.clone(),
            vm: None,
        });
    }
    disambiguate(&mut locals);
    let mut vms = Vec::new();
    for (id, checkout) in &app.remote.saved.checkouts {
        if checkout.ssh_machine_id().is_some() {
            continue;
        }
        let Phase::Ready { machine, branch } = &checkout.phase else {
            continue;
        };
        if app.group_path(&checkout.source.project) != project.path
            || matches!(
                app.remote.jobs.get(id),
                Some(caelum_core::remote::Job::Deleting(_))
            )
        {
            continue;
        }
        let blocker = (l.panels.screen == Screen::Home)
            .then(|| switch::vm_blocker(app, id))
            .flatten();
        let detail = blocker.map_or_else(
            || {
                if l.panels.screen == Screen::Home {
                    format!("Continue draft on VM… · {branch}")
                } else {
                    format!("VM · {branch}")
                }
            },
            str::to_owned,
        );
        let selected = selected
            .and_then(caelum_core::remote::native::checkout_id)
            .is_some_and(|selected| selected == id);
        vms.push(Child {
            name: machine.name.clone(),
            detail,
            branch: Some(branch.clone()),
            path: checkout.source.project.clone(),
            vm: Some(id.clone()),
            available: blocker.is_none(),
            selected,
        });
    }
    disambiguate_vms(&mut vms);
    locals.extend(vms);
    locals.sort_by(|a, b| {
        a.vm.is_some()
            .cmp(&b.vm.is_some())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.vm.cmp(&b.vm))
    });
    locals
}

fn worktree_detail(
    app: &Application,
    project: &str,
    tree: Option<&caelum_protocol::GitWorktree>,
    query: &str,
) -> String {
    let Some(tree) = tree else {
        return "Saved checkout".to_owned();
    };
    let branch_hit = tree
        .branch
        .as_deref()
        .filter(|branch| !query.is_empty() && branch.to_lowercase().contains(query));
    let status = branch_hit.map_or_else(|| crate::checkouts::status(app, tree), str::to_owned);
    match crate::checkouts::lifecycle::lifecycle(app, project, &tree.path)
        .filter(|state| state.branch == tree.branch)
        .and_then(crate::checkouts::lifecycle::finished_status)
    {
        Some(pr) => format!("{pr} · {status}"),
        None => status,
    }
}

fn disambiguate(children: &mut [Child]) {
    let mut names: HashMap<String, usize> = HashMap::new();
    for child in children.iter() {
        *names.entry(child.name.clone()).or_default() += 1;
    }
    for child in children.iter_mut() {
        if names.get(&child.name).is_some_and(|count| *count > 1) && child.detail != child.path {
            child.detail = format!("{} · {}", child.detail, child.path);
        }
    }
}

fn disambiguate_vms(children: &mut [Child]) {
    let mut names: HashMap<String, usize> = HashMap::new();
    for child in children.iter() {
        *names.entry(child.name.clone()).or_default() += 1;
    }
    for child in children.iter_mut() {
        if names.get(&child.name).is_some_and(|count| *count > 1)
            && let Some(id) = &child.vm
        {
            let short: String = id.chars().take(6).collect();
            child.detail = format!("{} · {short}", child.detail);
        }
    }
}

fn checkout_branch<'a>(app: &'a Application, path: &str) -> Option<&'a str> {
    app.services
        .checkouts
        .get(path)
        .and_then(|checkout| checkout.git.as_ref())
        .and_then(|git| git.branch.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_checkout_is_selectable_by_its_branch() {
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "sidebar-worktrees-projects");
        let l = crate::live::live_mut(&mut state);
        let root = "/projects/caelum";
        let git = l
            .app
            .services
            .checkouts
            .get_mut(root)
            .unwrap()
            .git
            .as_mut()
            .unwrap();
        git.branch = Some("release/alder".into());
        let results = Results::new(l, &Picker::default(), "RELEASE/ALDER");
        assert_eq!(results.choices.len(), 1);
        assert!(matches!(results.choices.first(), Some(Choice::Project(path)) if path == root));
    }

    #[test]
    fn overlapping_project_and_worktree_names_stay_discoverable_without_duplicate_rows() {
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "sidebar-worktrees-projects");
        let l = crate::live::live_mut(&mut state);
        let project = l
            .app
            .projects
            .iter_mut()
            .find(|project| project.path == "/projects/caelum")
            .unwrap();
        project.name = "caelum-native-tools".into();
        let child = l
            .app
            .projects
            .iter()
            .find(|project| project.path == "/projects/caelum-native")
            .unwrap()
            .clone();
        l.app.projects.push(child);
        let results = Results::new(l, &Picker::default(), "cael");
        assert!(
            matches!(&results.choices[..], [Choice::Project(path)] if path == "/projects/caelum")
        );
        let results = Results::new(l, &Picker::default(), "CAELUM-NATIVE");
        assert!(
            matches!(&results.choices[..], [Choice::Local(path)] if path == "/projects/caelum-native")
        );
    }

    #[test]
    fn the_current_vm_is_only_shown_inside_its_project() {
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "sidebar-worktrees-projects");
        crate::remote::scene(&mut state, "remote-working");
        let l = crate::live::live_mut(&mut state);
        let mut picker = Picker::default();
        let results = Results::new(l, &picker, "");
        assert!(results.groups.iter().all(|group| !group.selected));
        assert!(results.groups.iter().all(|group| group.children.is_empty()));
        picker.expanded.insert("/projects/caelum".into());
        let results = Results::new(l, &picker, "");
        let group = results
            .groups
            .iter()
            .find(|group| group.project == "/projects/caelum")
            .unwrap();
        assert!(
            group
                .children
                .iter()
                .any(|child| child.selected && child.vm.as_deref() == Some("checkout-example"))
        );
    }

    #[test]
    fn missing_and_prunable_worktrees_are_not_destinations() {
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "sidebar-worktrees-projects");
        let l = crate::live::live_mut(&mut state);
        let root = "/projects/caelum";
        let listing = l
            .app
            .services
            .checkouts
            .get_mut(root)
            .unwrap()
            .worktrees
            .as_mut()
            .unwrap();
        for tree in &mut listing.worktrees {
            match tree.path.as_str() {
                "/projects/caelum-native" => tree.available = false,
                "/projects/caelum-providers" => tree.prunable = Some("directory removed".into()),
                _ => (),
            }
        }
        let mut picker = Picker::default();
        picker.expanded.insert(root.into());
        let results = Results::new(l, &picker, "");
        let group = results
            .groups
            .iter()
            .find(|group| group.project == root)
            .unwrap();
        assert!(group.disclosure.is_none() && group.children.is_empty());
        for query in ["native-workspace", "caelum-providers"] {
            assert!(Results::new(l, &picker, query).choices.is_empty());
        }
    }
}
