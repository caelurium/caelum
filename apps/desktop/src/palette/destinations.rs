use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row};
use rune_kit::{Kit, ScrollBar};

use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};
use crate::{checkouts::checkout_query, ui::picker::matches_terms};

use super::{Mode, State};
use crate::live::Live;
use crate::panels::Screen;
use caelum_protocol::{GitWorktree, ProjectInfo};

pub(super) mod picker;
mod switch;

pub(crate) use picker::{overlay as picker_overlay, shown as picker_shown, toggle_projects};
pub(super) use switch::local as select_checkout;

pub fn open_launcher(s: &mut Workspace) {
    open(live_mut(s));
}

pub(crate) fn open(l: &mut Live) {
    if l.panels.screen == Screen::Home {
        picker::open_picker(l, Some("home-destination-trigger".into()));
        return;
    }
    l.refresh_installed_providers();
    let preferred = crate::split::composer_target(l)
        .map(|i| &l.app.sessions[i].scope)
        .filter(|scope| caelum_core::remote::native::checkout_id(&scope.project).is_none())
        .map(|scope| scope.provider)
        .unwrap_or_else(|| l.app.default_provider_for(None));
    let available = l.app.available_providers(None);
    l.panels.launch_provider = if available.is_empty() || available.contains(&preferred) {
        preferred
    } else {
        available[0]
    };
    l.panels.open_palette(State::new(Mode::NewSession));
    remember_first(l);
}

pub(crate) fn shown(l: &Live) -> bool {
    l.panels.palette().is_some_and(State::shows_destinations)
}

fn resolved_launch_provider(l: &crate::live::Live) -> caelum_core::application::Provider {
    let available = l.app.available_providers(None);
    if available.is_empty() || available.contains(&l.panels.launch_provider) {
        l.panels.launch_provider
    } else {
        available[0]
    }
}

fn search(state: &State, k: &Kit) -> El {
    let (label, placeholder) = if matches!(state.mode, Mode::Projects(_)) {
        ("Find a project, worktree or VM", "Search…")
    } else {
        (
            "Find session destination",
            "Find a project, worktree or machine…",
        )
    };
    ui::picker::filter(
        ui::picker::input(&state.query, label, placeholder, k)
            .autofocus()
            .on_input_key(on_key),
        "launch-search",
        &state.query,
        |s| Some(&mut live_mut(s).panels.palette_mut()?.query),
        |s, tx| {
            if let Some(state) = live_mut(s).panels.palette_mut()
                && let Mode::Projects(picker) = &mut state.mode
            {
                picker.reset_for_search();
            }
            remember_first(live_mut(s));
            let matched = live(s)
                .panels
                .palette()
                .is_some_and(|p| p.destination.is_some());
            if super::clone::detect(s, tx, matched) {
                return;
            }
            tx.scroll_to_instant("launcher-projects-scroll", 0., 0.);
        },
        k,
    )
}

pub(super) fn view(s: &Workspace, k: &Kit, state: &State) -> El {
    let l = live(s);
    let mut body = col().w_full().min_h(0.0).shrink().gap(12.0);
    let available = l.app.available_providers(None);
    let launch_provider = resolved_launch_provider(l);
    if available.len() > 1 {
        let mut provider_tabs = ui::segmented_track();
        for provider in available {
            provider_tabs = provider_tabs.child(
                ui::segment(ui::provider_name(provider), launch_provider == provider, k)
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).panels.launch_provider = provider
                    })
                    .key(format!("launch-provider-{}", provider.as_str())),
            );
        }
        let providers = row()
            .center_y()
            .gap(10.0)
            .child(ui::caption("Local sessions", k))
            .child(provider_tabs);
        body = body.child(providers);
    }
    body = body.child(search(state, k)).child(ui::divider(k));
    let results = Results::new(l, &state.query.text);
    let active = focused_index(state, &results.choices).map(|i| &results.choices[i]);
    let machines = crate::remote::launcher_ssh_group(
        k,
        results.choices.iter().filter_map(Choice::ssh),
        active.and_then(Choice::ssh).map(|(id, _)| id),
    );
    let mut projects = col().w_full().gap(12.0);
    let selected = crate::checkouts::navigation_path(l);
    // Hold the centred dialog steady as the list narrows, including zero results.
    let height = rune::memo::window_layout("launcher-projects-scroll")
        .filter(|_| !state.query.text.is_empty())
        .map(|rect| rect[3]);
    let focused_vm = active.and_then(|choice| match choice {
        Choice::Vm(id) => Some(id.as_str()),
        _ => None,
    });
    if results.groups.is_empty() && results.workspaces.is_empty() && machines.is_none() {
        projects = projects.child(
            col()
                .w_full()
                .h(height.unwrap_or(48.))
                .center()
                .child(ui::caption("No matching destinations", k))
                .key("launcher-empty")
                .role("status")
                .label("No matching destinations"),
        );
    }
    for Group {
        project,
        matched_branch,
        trees,
        vms,
    } in results.groups
    {
        let path = project.path.clone();
        let tree_project = path.clone();
        let manage_project = path.clone();
        let remote_project = crate::remote::launch_source_for(l, &path).to_owned();
        let project_row = crate::context::project(
            row()
                .w_full()
                .gap(4.0)
                .pr(6.0)
                .radius(6.0)
                .fill(focus_fill(
                    matches!(active, Some(Choice::Project(p)) if p == &project.path),
                    k,
                ))
                .center_y()
                .child(
                    ui::choice(
                        &project.name,
                        &format!(
                            "{} · {}",
                            matched_branch.unwrap_or("Project folder"),
                            project.path
                        ),
                        selected == Some(&path),
                        k,
                    )
                    .disabled(!l.app.checkout_available(&project.path))
                    .fill(rune::Color::TRANSPARENT)
                    .on_press(move |s: &mut Workspace| launch(s, &path))
                    .h(48.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .key(crate::code_view::source_key(&project.path, "launch")),
                )
                .child(
                    quiet_button(&ui::SERVER, "Run on remote machine…")
                        .on_press(move |s: &mut Workspace| {
                            crate::remote::open(s, Some(remote_project.clone()))
                        })
                        .build(k)
                        .key(crate::code_view::source_key(&project.path, "launch-remote")),
                )
                .child(
                    quiet_button(&ui::BRANCH, "Create worktree for this project")
                        .on_press(move |s: &mut Workspace| {
                            crate::worktree::open(
                                s,
                                tree_project.clone(),
                                resolved_launch_provider(live(s)),
                            )
                        })
                        .build(k)
                        .label(format!("Create worktree for {}", project.name))
                        .key(crate::code_view::source_key(
                            &project.path,
                            "launch-worktree",
                        )),
                )
                .child(
                    quiet_button(&ui::MORE, "Manage this project's worktrees")
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).panels.set_overlay(None);
                            crate::checkouts::manage(s, manage_project.clone())
                        })
                        .build(k)
                        .key(crate::code_view::source_key(
                            &project.path,
                            "launch-manage-worktrees",
                        )),
                ),
            project.path.clone(),
            crate::code_view::source_key(&project.path, "launch"),
        );
        let mut group = col()
            .w_full()
            .gap(2.0)
            .role("group")
            .label(format!("Session destinations for {}", project.name))
            .key(crate::code_view::source_key(&project.path, "launch-group"))
            .child(project_row);
        if !trees.is_empty() {
            let mut children = col()
                .w_full()
                .pl(24.0)
                .gap(2.0)
                .child(ui::caption("Worktrees", k).px(10.0).py(3.0));
            for (checkout, tree) in trees {
                let path = checkout.path.clone();
                let name = tree.map_or(checkout.name.as_str(), |tree| {
                    crate::checkouts::display_name(&l.app, tree)
                });
                let detail = branch(&l.app, &checkout.path, tree).unwrap_or(&checkout.path);
                let key = crate::code_view::source_key(&checkout.path, "launch");
                let choice = ui::choice(name, detail, selected == Some(&path), k)
                    .fill(focus_fill(
                        matches!(active, Some(Choice::Local(p)) if p == &checkout.path),
                        k,
                    ))
                    .disabled(!l.app.checkout_available(&checkout.path))
                    .h(48.0)
                    .label(format!("New session in {} / {name}", project.name))
                    .help(&checkout.path)
                    .on_press(move |s: &mut Workspace| launch(s, &path))
                    .key(&key);
                children = children.child(if let Some(tree) = tree {
                    crate::context::worktree(choice, project.path.clone(), tree.path.clone(), key)
                } else {
                    choice
                });
            }
            group = group.child(children);
        }
        group = group.children(crate::remote::launcher_group(
            k,
            &project.path,
            vms,
            focused_vm,
        ));
        if let Some(error) = crate::checkouts::error(&l.app, &project.path) {
            group = group.child(ui::caption(error, k).wrap().color(k.c.danger.fg).px(10.0));
        }
        projects = projects.child(group);
    }
    projects = projects.children(crate::remote::launcher_group(
        k,
        "boat://workspaces",
        results.workspaces,
        focused_vm,
    ));
    let viewport = col().w_full().shrink().min_h(0.).max_h(300.);
    let viewport = if let Some(height) = height {
        viewport.h(height)
    } else {
        viewport
    };
    body.child(
        viewport
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(projects.children(machines))
            .key("launcher-projects-scroll")
            .scroll_bar(k),
    )
    .child(ui::divider(k))
    .child({
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                Button::new("Open folder…")
                    .on_press_tx(crate::live::open_project)
                    .build(k)
                    .key("launch-open-folder"),
            )
            .child(
                ui::caption("↑↓ Navigate · ↵ Open · Esc Close", k)
                    .key("launcher-hints")
                    .align(rune::Align::Center)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(crate::remote::create_button(k))
    })
}

fn launch(s: &mut Workspace, path: &str) {
    let l = live_mut(s);
    if !matches!(
        l.panels.palette(),
        Some(State {
            mode: Mode::NewSession,
            ..
        })
    ) || !l.app.checkout_available(path)
    {
        return;
    }
    let provider = resolved_launch_provider(l);
    let index = l.app.new_background_draft(caelum_core::application::Scope {
        project: path.into(),
        provider,
    });
    l.sync_editors();
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    crate::split::choose_session(l, index);
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Choice {
    AllProjects,
    General,
    NoProject,
    Project(String),
    Local(String),
    Vm(String),
    Ssh(String, Option<String>),
}

impl Choice {
    fn ssh(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::Ssh(id, folder) => Some((id, folder.as_deref())),
            _ => None,
        }
    }

    fn key(&self) -> String {
        match self {
            Self::AllProjects => "launch-all-projects".to_owned(),
            Self::General | Self::NoProject => "launch-general".to_owned(),
            Self::Project(path) | Self::Local(path) => crate::code_view::source_key(path, "launch"),
            Self::Vm(id) => format!("launch-vm-{id}"),
            Self::Ssh(id, _) => format!("launch-ssh-{id}"),
        }
    }
}

fn machines(l: &Live, query: &str) -> impl Iterator<Item = Choice> {
    crate::remote::matching_ssh_machines(l, query)
        .map(|hit| Choice::Ssh(hit.id.to_owned(), hit.checkout.map(str::to_owned)))
}

// Remember the highlighted result even before the first arrow press. A host
// or checkout refresh must not silently change where Enter will open a draft.
fn remember_first(l: &mut Live) {
    let Some(state) = l.panels.palette() else {
        return;
    };
    let first = match &state.mode {
        Mode::Projects(picker) => picker.first_choice(l, &state.query.text),
        Mode::NewSession => Results::new(l, &state.query.text)
            .choices
            .into_iter()
            .next(),
        _ => return,
    };
    l.panels.palette_mut().unwrap().destination = first;
}

fn focused_index(state: &State, choices: &[Choice]) -> Option<usize> {
    match &state.destination {
        Some(choice) => choices.iter().position(|c| c == choice),
        None => (!choices.is_empty()).then_some(0),
    }
}

pub(super) fn branch<'a>(
    app: &'a caelum_core::application::Workspace,
    path: &str,
    tree: Option<&'a GitWorktree>,
) -> Option<&'a str> {
    match tree {
        Some(t) => Some(crate::checkouts::worktree_branch(app, t)),
        None => crate::checkouts::branch_label(app, path),
    }
}

struct Group<'a> {
    project: &'a ProjectInfo,
    matched_branch: Option<&'a str>,
    trees: Vec<(&'a ProjectInfo, Option<&'a GitWorktree>)>,
    vms: Vec<String>,
}

struct Results<'a> {
    groups: Vec<Group<'a>>,
    workspaces: Vec<String>,
    choices: Vec<Choice>,
}

fn matching_vms(
    l: &Live,
    project: Option<&str>,
    terms: &str,
    choices: &mut Vec<Choice>,
) -> Vec<String> {
    let mut vms = Vec::new();
    for (id, checkout) in &l.app.remote.saved.checkouts {
        if checkout.is_personal(id) {
            continue;
        }
        let group =
            (!checkout.source.is_workspace()).then(|| l.app.group_path(&checkout.source.project));
        if let caelum_core::remote::Phase::Ready { machine, branch } = &checkout.phase
            && group == project
            && matches_terms(terms, &[&machine.name, branch, &checkout.source.repository])
        {
            if !matches!(
                l.app.remote.jobs.get(id),
                Some(caelum_core::remote::Job::Deleting(_))
            ) {
                choices.push(Choice::Vm(id.clone()));
            }
            vms.push(id.clone());
        }
    }
    vms
}

impl<'a> Results<'a> {
    fn new(l: &'a Live, query: &str) -> Self {
        let query = query.trim().to_lowercase();
        let mut choices = Vec::new();
        let mut groups = Vec::new();
        for project in l
            .app
            .projects
            .iter()
            .filter(|p| l.app.group_path(&p.path) == p.path)
        {
            let terms = checkout_query(&query, project);
            let matched_branch = crate::checkouts::branch_label(&l.app, &project.path)
                .filter(|branch| !terms.is_empty() && matches_terms(&terms, &[branch]));
            let main = terms.is_empty() || matched_branch.is_some();
            if main && l.app.checkout_available(&project.path) {
                choices.push(Choice::Project(project.path.clone()));
            }
            let managed: Vec<_> = l.app.managed_worktrees(&project.path).collect();
            let saved = l.app.projects.iter().filter(|p| {
                p.path != project.path
                    && l.app.project_roots.get(&p.path) == Some(&project.path)
                    && !managed.iter().any(|tree| tree.project.path == p.path)
            });
            let trees: Vec<_> = managed
                .iter()
                .copied()
                .map(|t| (&t.project, Some(t)))
                .chain(saved.map(|p| (p, None)))
                .filter(|(p, t)| {
                    matches_terms(
                        &terms,
                        &[
                            &p.path,
                            t.map_or(p.name.as_str(), crate::checkouts::name),
                            branch(&l.app, &p.path, *t).unwrap_or_default(),
                        ],
                    )
                })
                .collect();
            choices.extend(
                trees
                    .iter()
                    .filter(|(p, _)| l.app.checkout_available(&p.path))
                    .map(|(p, _)| Choice::Local(p.path.clone())),
            );
            let vms = matching_vms(l, Some(&project.path), &terms, &mut choices);
            if main || !trees.is_empty() || !vms.is_empty() {
                groups.push(Group {
                    project,
                    matched_branch,
                    trees,
                    vms,
                });
            }
        }
        let workspaces = matching_vms(l, None, &query, &mut choices);
        choices.extend(machines(l, &query));
        Self {
            choices,
            groups,
            workspaces,
        }
    }
}

pub(super) fn focus_fill(focused: bool, k: &Kit) -> rune::Color {
    if focused {
        k.c.hover
    } else {
        rune::Color::TRANSPARENT
    }
}

pub(super) fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live(s);
    let Some(state) = l.panels.palette() else {
        return false;
    };
    if matches!(state.mode, Mode::Projects(_)) {
        return picker::on_key(s, ev, tx);
    }
    if ev.key == Key::Enter && tx.focused().is_some_and(|key| key != "launch-search") {
        return false;
    }
    if !matches!(ev.key, Key::Enter | Key::Up | Key::Down) {
        return false;
    }
    let choices = Results::new(l, &state.query.text).choices;
    navigate(s, ev, tx, &choices, |s, choice| match choice {
        Choice::Local(path) | Choice::Project(path) => launch(s, path),
        Choice::Vm(id) => crate::remote::new_session(s, id),
        Choice::Ssh(id, folder) => crate::remote::show_ssh_match(s, id, folder.as_deref()),
        Choice::General | Choice::NoProject | Choice::AllProjects => {
            unreachable!("Only available in the project picker")
        }
    })
}

fn navigate(
    s: &mut Workspace,
    ev: &KeyEvent,
    tx: &mut Tx,
    choices: &[Choice],
    activate: fn(&mut Workspace, &Choice),
) -> bool {
    let state = live(s).panels.palette().unwrap();
    let count = choices.len();
    if count == 0 {
        return true;
    }
    let current = focused_index(state, choices);
    let next = match ev.key {
        Key::Down => current.map_or(0, |i| (i + 1) % count),
        Key::Up => (current.unwrap_or(0) + count - 1) % count,
        Key::Enter => {
            if !tx.key_repeat()
                && let Some(i) = current
            {
                activate(s, &choices[i]);
            }
            return true;
        }
        _ => return false,
    };
    let key = match &choices[next] {
        Choice::Vm(id) if matches!(state.mode, Mode::NewSession) => format!("launch-vm-row-{id}"),
        other => other.key(),
    };
    live_mut(s).panels.palette_mut().unwrap().destination = Some(choices[next].clone());
    tx.focus("launch-search", false);
    tx.scroll_center_in_instant("launcher-projects-scroll", key);
    true
}
