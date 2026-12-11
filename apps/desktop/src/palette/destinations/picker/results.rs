use std::collections::{BTreeSet, HashMap};

use caelum_core::application::Workspace as Application;
use caelum_core::remote::Phase;

use crate::live::Live;
use crate::panels::Screen;

use super::super::switch;
use super::Picker;

const RECENT_LIMIT: usize = 2;

#[derive(Clone)]
pub(super) enum Choice {
    General,
    Project(String),
    Local(String),
    Vm(String),
}

impl Choice {
    pub(super) fn key(&self) -> String {
        match self {
            Self::General => "launch-general".to_owned(),
            Self::Project(path) | Self::Local(path) => crate::code_view::source_key(path, "launch"),
            Self::Vm(id) => format!("launch-vm-{id}"),
        }
    }
}

pub(super) struct Group {
    pub(super) project: String,
    pub(super) name: String,
    pub(super) detail: String,
    pub(super) available: bool,
    pub(super) selected: bool,
    pub(super) parent_matches: bool,
    pub(super) expanded: bool,
    pub(super) disclosable: bool,
    pub(super) children: Vec<Child>,
    pub(super) shown: Vec<usize>,
}

pub(super) struct Child {
    pub(super) name: String,
    pub(super) detail: String,
    pub(super) path: String,
    pub(super) vm: Option<String>,
    pub(super) available: bool,
    pub(super) selected: bool,
    last_activity: Option<u64>,
}

pub(super) struct Results {
    pub(super) general: bool,
    pub(super) groups: Vec<Group>,
    pub(super) choices: Vec<Choice>,
}

impl Results {
    pub(super) fn new(l: &Live, picker: &Picker, query: &str) -> Self {
        let app = &l.app;
        let query = query.trim().to_lowercase();
        let filtering = !query.is_empty();
        let matches = |value: &str| value.to_lowercase().contains(&query);
        let home = l.panels.screen == Screen::Home;
        let selected = crate::checkouts::displayed_checkout(l);
        let mut choices = Vec::new();
        let general = home && (query.is_empty() || "general".contains(&query));
        if general {
            choices.push(Choice::General);
        }
        let mut groups = Vec::new();
        let roots: Vec<_> = app
            .projects
            .iter()
            .filter(|project| app.group_path(&project.path) == project.path)
            .collect();
        let mut root_names: HashMap<&str, usize> = HashMap::new();
        for project in &roots {
            *root_names.entry(project.name.as_str()).or_default() += 1;
        }
        let recent = recent_activity(app);
        for project in roots {
            let duplicate = root_names
                .get(project.name.as_str())
                .is_some_and(|count| *count > 1);
            let detail = project_detail(app, project, duplicate);
            let project_match = !filtering || matches(&project.name) || matches(&project.path);
            let parent_match = project_match || matches(&detail);
            let all_children = children(l, project, selected.as_deref(), &recent);
            let children: Vec<_> = if project_match {
                all_children
            } else {
                all_children
                    .into_iter()
                    .filter(|child| {
                        matches(&format!("{} {} {}", child.name, child.detail, child.path))
                    })
                    .collect()
            };
            if filtering && !parent_match && children.is_empty() {
                continue;
            }
            let available = app.checkout_available(&project.path);
            if available && parent_match {
                choices.push(Choice::Project(project.path.clone()));
            }
            let expanded = filtering || picker.expanded.contains(&project.path);
            let shown: Vec<_> = if expanded {
                (0..children.len()).collect()
            } else {
                children
                    .iter()
                    .enumerate()
                    .filter(|(_, child)| child.last_activity.is_some())
                    .take(RECENT_LIMIT)
                    .map(|(index, _)| index)
                    .collect()
            };
            choices.extend(
                shown
                    .iter()
                    .map(|&index| &children[index])
                    .filter(|child| child.available)
                    .map(|child| match &child.vm {
                        Some(id) => Choice::Vm(id.clone()),
                        None => Choice::Local(child.path.clone()),
                    }),
            );
            let disclosable =
                !filtering && !children.is_empty() && (expanded || shown.len() < children.len());
            groups.push(Group {
                project: project.path.clone(),
                name: project.name.clone(),
                detail,
                available,
                selected: selected.as_deref() == Some(project.path.as_str()),
                parent_matches: parent_match,
                expanded,
                disclosable,
                children,
                shown,
            });
        }
        Self {
            general,
            groups,
            choices,
        }
    }
}

fn children(
    l: &Live,
    project: &caelum_protocol::ProjectInfo,
    selected: Option<&str>,
    recent: &HashMap<String, u64>,
) -> Vec<Child> {
    let app = &l.app;
    let mut locals = Vec::new();
    let mut seen = BTreeSet::new();
    for tree in app.managed_worktrees(&project.path) {
        let path = tree.project.path.clone();
        if !seen.insert(path.clone()) {
            continue;
        }
        locals.push(Child {
            name: crate::checkouts::name(tree).to_owned(),
            detail: tree
                .branch
                .clone()
                .unwrap_or_else(|| "Detached HEAD".into()),
            selected: selected == Some(path.as_str()),
            available: app.checkout_available(&path),
            last_activity: recent.get(&path).copied(),
            path,
            vm: None,
        });
    }
    for saved in app.projects.iter().filter(|saved| {
        saved.path != project.path && app.project_roots.get(&saved.path) == Some(&project.path)
    }) {
        if !seen.insert(saved.path.clone()) {
            continue;
        }
        let branch = app
            .services
            .checkouts
            .get(&saved.path)
            .and_then(|checkout| checkout.git.as_ref())
            .and_then(|git| git.branch.clone());
        locals.push(Child {
            name: crate::checkouts::project_name(app, &saved.path).to_owned(),
            detail: branch.unwrap_or_else(|| short_parent(&saved.path)),
            selected: selected == Some(saved.path.as_str()),
            available: app.checkout_available(&saved.path),
            last_activity: recent.get(&saved.path).copied(),
            path: saved.path.clone(),
            vm: None,
        });
    }
    disambiguate(&mut locals);
    let mut vms = Vec::new();
    for (id, checkout) in &app.remote.saved.checkouts {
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
        let key = caelum_core::remote::native::project_key(id);
        vms.push(Child {
            name: machine.name.clone(),
            detail,
            path: checkout.source.project.clone(),
            vm: Some(id.clone()),
            available: blocker.is_none(),
            selected,
            last_activity: checkout.thread.last_activity.max(recent.get(&key).copied()),
        });
    }
    disambiguate_vms(&mut vms);
    locals.extend(vms);
    locals.sort_by(|a, b| {
        b.last_activity
            .cmp(&a.last_activity)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.vm.cmp(&b.vm))
    });
    locals
}

fn recent_activity(app: &Application) -> HashMap<String, u64> {
    let mut recent: HashMap<String, u64> = HashMap::new();
    for session in app
        .sessions
        .iter()
        .filter(|session| !session.unbound && !session.archived() && !session.forgotten())
    {
        let value = session.last_activity.unwrap_or_default();
        let path = &session.scope.project;
        let owner = caelum_core::remote::native::checkout_id(path)
            .map_or_else(|| path.clone(), caelum_core::remote::native::project_key);
        recent
            .entry(owner)
            .and_modify(|existing| *existing = (*existing).max(value))
            .or_insert(value);
    }
    recent
}

fn disambiguate(children: &mut [Child]) {
    let mut names: HashMap<String, usize> = HashMap::new();
    for child in children.iter() {
        *names.entry(child.name.clone()).or_default() += 1;
    }
    for child in children.iter_mut() {
        if names.get(&child.name).is_some_and(|count| *count > 1) {
            child.detail = format!("{} · {}", child.detail, short_parent(&child.path));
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

fn project_detail(
    app: &Application,
    project: &caelum_protocol::ProjectInfo,
    duplicate: bool,
) -> String {
    let branch = app
        .services
        .checkouts
        .get(&project.path)
        .and_then(|checkout| checkout.git.as_ref())
        .and_then(|git| git.branch.as_deref());
    match (branch, duplicate) {
        (Some(branch), true) => format!("{branch} · {}", short_parent(&project.path)),
        (Some(branch), false) => branch.to_owned(),
        (None, true) => short_parent(&project.path),
        (None, false) => String::new(),
    }
}

fn short_parent(path: &str) -> String {
    let mut parts = path.rsplit('/');
    let _ = parts.next();
    parts
        .next()
        .filter(|parent| !parent.is_empty())
        .map_or_else(|| path.to_owned(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_checkout_is_selectable_by_its_displayed_branch() {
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
        let results = Results::new(l, &Picker::new(l, None), "RELEASE/ALDER");
        assert_eq!(results.choices.len(), 1);
        assert!(matches!(results.choices.first(), Some(Choice::Project(path)) if path == root));
    }

    #[test]
    fn a_recent_managed_vm_ranks_among_local_worktree_shortcuts() {
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "sidebar-worktrees-projects");
        crate::remote::scene(&mut state, "remote-working");
        let l = crate::live::live_mut(&mut state);
        l.app.active_project = Some("/projects/rune".into());
        for session in &mut l.app.sessions {
            session.last_activity = Some(1);
        }
        let mut picker = Picker::new(l, None);
        assert!(picker.expanded.contains("/projects/caelum"));
        picker.expanded.clear();
        let results = Results::new(l, &picker, "");
        assert!(results.groups.iter().all(|group| !group.selected));
        let group = results
            .groups
            .iter()
            .find(|group| group.project == "/projects/caelum")
            .unwrap();
        assert!(!group.expanded);
        assert_eq!(group.shown.len(), RECENT_LIMIT);
        assert_eq!(
            group.children[group.shown[0]].vm.as_deref(),
            Some("checkout-example")
        );
        assert!(group.children[group.shown[0]].selected);
    }
}
