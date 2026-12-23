use std::collections::{HashMap, HashSet};

use caelum_core::application::Workspace as Application;
use caelum_core::remote::Phase;

use crate::live::Live;
use crate::panels::Screen;

use super::super::{Choice, branch, checkout_query, matches_terms, switch};
use super::Picker;

pub(super) struct Group {
    pub(super) project: String,
    pub(super) name: String,
    pub(super) duplicate_name: bool,
    pub(super) available: bool,
    pub(super) selected: bool,
    pub(super) parent_matches: bool,
    pub(super) expanded: bool,
    pub(super) disclosure: Option<(usize, &'static str)>,
    pub(super) current_child: Option<String>,
    pub(super) matched_branch: Option<String>,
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

    pub(super) fn description(&self) -> String {
        if self.detail.is_empty() {
            self.path.clone()
        } else if self.detail.ends_with(&self.path) {
            self.detail.clone()
        } else {
            format!("{} · {}", self.detail, self.path)
        }
    }
}

pub(super) struct Results {
    pub(super) groups: Vec<Group>,
    pub(super) choices: Vec<Choice>,
}

impl Results {
    pub(super) fn new(l: &Live, picker: &Picker, query: &str) -> Self {
        let app = &l.app;
        let query = query.trim().to_lowercase();
        let home = l.panels.screen == Screen::Home;
        let chats = picker.sidebar() && l.showing_chats();
        let selected = if chats {
            None
        } else {
            crate::checkouts::displayed_checkout(l)
        };
        let mut choices = Vec::new();
        if chats
            && !app.projects.is_empty()
            && app.preferences.session_scope == caelum_core::application::SessionScope::AllProjects
            && matches_terms(&query, &["All projects"])
        {
            choices.push(Choice::AllProjects);
        }
        if picker.sidebar() {
            if matches_terms(&query, &["General chats"]) {
                choices.push(Choice::General);
            }
        } else if home && "no project".contains(&query) {
            choices.push(Choice::NoProject);
        }
        let mut groups = Vec::new();
        let mut seen = HashSet::new();
        let mut roots: Vec<_> = app
            .projects
            .iter()
            .filter(|project| {
                app.group_path(&project.path) == project.path && seen.insert(&project.path)
            })
            .collect();
        if home && query.is_empty() {
            let mut activity = HashMap::new();
            for session in &app.sessions {
                if !session.unbound
                    && let Some(at) = session.last_activity
                {
                    let time = activity
                        .entry(app.group_path(&session.scope.project))
                        .or_insert(0);
                    *time = (*time).max(at);
                }
            }
            roots.sort_by_key(|p| std::cmp::Reverse(activity.get(p.path.as_str())));
        }
        let mut names = HashMap::new();
        for project in &roots {
            *names.entry(project.name.as_str()).or_insert(0) += 1;
        }
        for project in roots {
            let name_match = matches_terms(&query, &[&project.name]);
            let terms = checkout_query(&query, project);
            let project_match = terms.is_empty();
            let exact_project =
                project.name.to_lowercase() == query || project.path.to_lowercase() == query;
            let expanded = picker.expanded.contains(&project.path);
            let mut children = children(
                l,
                project,
                selected.as_deref(),
                if project_match { &query } else { &terms },
                expanded,
            );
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
                let branch = child.branch.as_deref().unwrap_or("");
                if project_match {
                    matches_terms(&query, &[&child.name, branch])
                } else {
                    matches_terms(&terms, &[&child.name, branch, &child.path])
                }
            };
            // A project/path hit alone shouldn't pull in every descendant. A worktree
            // named "shell" still matches if the project's own directory contains "shell".
            let browse = project_match && (query.is_empty() || !children.iter().any(child_matches));
            let matched_branch = crate::checkouts::branch_label(app, &project.path)
                .filter(|branch| !project_match && matches_terms(&terms, &[branch]));
            let parent_match = browse || exact_project || matched_branch.is_some();
            let disclosure = (browse && !children.is_empty()).then(|| {
                let vms = children.iter().filter(|child| child.vm.is_some()).count();
                let kind = if vms == 0 {
                    "worktree"
                } else if vms == children.len() {
                    "VM"
                } else {
                    "checkout"
                };
                (children.len(), kind)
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
                selected: selected.as_deref().is_some_and(|path| {
                    path == project.path
                        || app
                            .ssh_source(path)
                            .is_some_and(|source| app.group_path(source) == project.path)
                }),
                parent_matches: parent_match,
                expanded,
                disclosure,
                current_child,
                matched_branch: matched_branch.map(str::to_owned),
                children,
            });
        }
        Self { groups, choices }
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
    }) {
        let tree = listing.and_then(|listing| {
            listing
                .worktrees
                .iter()
                .find(|tree| tree.project.path == saved.path)
        });
        if !app.checkout_available(&saved.path) {
            continue;
        }
        let branch = branch(app, &saved.path, tree);
        // Only read session activity for rows the user is browsing or searching.
        let detail = if expanded || !query.is_empty() {
            worktree_detail(app, &project.path, tree, branch, query)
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
    branch: Option<&str>,
    query: &str,
) -> String {
    let matched = branch.filter(|branch| {
        let name = branch.to_lowercase();
        query.split_whitespace().any(|word| name.contains(word))
    });
    let Some(tree) = tree else {
        return matched.unwrap_or("Saved checkout").to_owned();
    };
    let status = matched
        .map(str::to_owned)
        .or_else(|| crate::checkouts::activity(app, tree));
    let finished = crate::checkouts::lifecycle::lifecycle(app, project, &tree.path)
        .filter(|state| state.branch == tree.branch)
        .and_then(crate::checkouts::lifecycle::finished_status);
    match (finished, status) {
        (Some(pr), Some(status)) => format!("{pr} · {status}"),
        (pr, status) => pr.or(status).unwrap_or_default(),
    }
}

fn disambiguate(children: &mut [Child]) {
    let mut names: HashMap<String, usize> = HashMap::new();
    for child in children.iter() {
        *names.entry(child.name.clone()).or_default() += 1;
    }
    for child in children.iter_mut() {
        if names.get(&child.name).is_some_and(|count| *count > 1) {
            child.detail = child.description();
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
