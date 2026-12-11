use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row};
use rune_kit::{Kit, ScrollBar};

use crate::context::EditMenu;
use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::{Mode, State};
use crate::live::Live;
use crate::panels::Screen;
use caelum_protocol::{GitWorktree, ProjectInfo};

pub(super) mod picker;
mod switch;

pub(crate) use picker::{overlay as picker_overlay, shown as picker_shown, toggle_projects};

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

fn search_field(state: &State, label: &str, k: &Kit) -> El {
    ui::field(&state.query, label, "Find a project, worktree or VM…", k)
        .edit_menu_changed(
            "launch-search",
            |s| Some(&mut live_mut(s).panels.palette_mut()?.query),
            |s, tx| {
                if let Some(state) = live_mut(s).panels.palette_mut() {
                    state.active = 0;
                    if let Mode::Projects(picker) = &mut state.mode {
                        picker.reset_for_search();
                    }
                }
                tx.scroll_to_instant("launcher-projects-scroll", 0., 0.);
            },
        )
        .on_input_key(on_key)
}

pub(super) fn view(s: &Workspace, k: &Kit, state: &State) -> El {
    let l = live(s);
    let mut body = col().w_full().min_h(0.0).gap(12.0);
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
    body = body.child(search_field(state, "Find session destination", k));
    let results = Results::new(l, &state.query.text);
    let active = results.choices.get(state.active);
    let active_ssh = active.and_then(|choice| match choice {
        Choice::Ssh(id) => Some(*id),
        _ => None,
    });
    let mut projects = col().w_full().gap(12.0);
    let selected = crate::checkouts::navigation_path(l);
    if results.groups.is_empty() && results.ssh.is_empty() {
        projects = projects.child(
            ui::empty(
                "No matching destinations",
                "Try another name or open a folder.",
                k,
            )
            .key("launcher-empty")
            .role("status")
            .label("No matching destinations"),
        );
    }
    for Group {
        project,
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
                .fill(focus_fill(active == Some(&Choice::Local(&project.path)), k))
                .center_y()
                .child(
                    ui::choice(
                        &project.name,
                        &format!("Project folder · {}", project.path),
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
                            crate::remote::open(s, remote_project.clone())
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
                let name = tree.map_or(checkout.name.as_str(), crate::checkouts::name);
                let detail = tree.map_or(checkout.path.as_str(), |t| {
                    t.branch.as_deref().unwrap_or("Detached HEAD")
                });
                let key = crate::code_view::source_key(&checkout.path, "launch");
                let choice = ui::choice(name, detail, selected == Some(&path), k)
                    .fill(focus_fill(
                        active == Some(&Choice::Local(&checkout.path)),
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
            active.and_then(|choice| match choice {
                Choice::Vm(id) => Some(*id),
                _ => None,
            }),
        ));
        if let Some(error) = crate::checkouts::error(&l.app, &project.path) {
            group = group.child(ui::caption(error, k).wrap().color(k.c.danger.fg).px(10.0));
        }
        projects = projects.child(group);
    }
    if let Some(machines) = crate::remote::launcher_group(
        k,
        "",
        results.ssh.iter().map(|id| (*id).to_owned()).collect(),
        active_ssh,
    ) {
        projects = projects.child(machines);
    }
    body.child(
        col()
            .w_full()
            .shrink()
            .min_h(0.0)
            .max_h(300.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(projects)
            .key("launcher-projects-scroll")
            .scroll_bar(k),
    )
    .child(ui::divider(k))
    .child({
        row()
            .w_full()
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
    ) || !l.app.select_checkout(path)
    {
        return;
    }
    let provider = resolved_launch_provider(l);
    l.app.project_draft(caelum_core::application::Scope {
        project: path.into(),
        provider,
    });
    l.sync_editors();
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.panels.screen = Screen::Conversation;
    l.focus();
}

#[derive(PartialEq)]
enum Choice<'a> {
    Local(&'a str),
    Vm(&'a str),
    Ssh(&'a str),
}

struct Group<'a> {
    project: &'a ProjectInfo,
    trees: Vec<(&'a ProjectInfo, Option<&'a GitWorktree>)>,
    vms: Vec<String>,
}

struct Results<'a> {
    groups: Vec<Group<'a>>,
    ssh: Vec<&'a str>,
    choices: Vec<Choice<'a>>,
}

impl<'a> Results<'a> {
    fn new(l: &'a Live, query: &str) -> Self {
        let query = query.trim().to_lowercase();
        let matches = |s: String| s.to_lowercase().contains(&query);
        let mut choices = Vec::new();
        let mut groups = Vec::new();
        for project in l
            .app
            .projects
            .iter()
            .filter(|p| l.app.group_path(&p.path) == p.path)
        {
            let parent = matches(format!("{} {}", project.name, project.path));
            if parent && l.app.checkout_available(&project.path) {
                choices.push(Choice::Local(&project.path));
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
                    parent
                        || matches(format!(
                            "{} {} {}",
                            p.path,
                            t.map_or(p.name.as_str(), crate::checkouts::name),
                            t.and_then(|t| t.branch.as_deref()).unwrap_or_default()
                        ))
                })
                .collect();
            choices.extend(
                trees
                    .iter()
                    .filter(|(p, _)| l.app.checkout_available(&p.path))
                    .map(|(p, _)| Choice::Local(&p.path)),
            );
            let mut vms = Vec::new();
            for (id, checkout) in &l.app.remote.saved.checkouts {
                if checkout.ssh_machine_id().is_some() {
                    continue;
                }
                if let caelum_core::remote::Phase::Ready { machine, branch } = &checkout.phase
                    && l.app.group_path(&checkout.source.project) == project.path
                    && (parent
                        || matches(format!(
                            "{} {branch} {}",
                            machine.name, checkout.source.repository
                        )))
                {
                    if !matches!(
                        l.app.remote.jobs.get(id),
                        Some(caelum_core::remote::Job::Deleting(_))
                    ) {
                        choices.push(Choice::Vm(id));
                    }
                    vms.push(id.clone());
                }
            }
            if parent || !trees.is_empty() || !vms.is_empty() {
                groups.push(Group {
                    project,
                    trees,
                    vms,
                });
            }
        }
        let mut ssh = Vec::new();
        for (id, machine) in &l.app.remote.saved.ssh_machines {
            let destination = match machine.port {
                Some(port) => format!("{}:{port}", machine.destination),
                None => machine.destination.clone(),
            };
            let mut terms = format!("{} {destination} ssh", machine.name);
            for checkout in l
                .app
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
            if query.is_empty() || matches(terms) {
                choices.push(Choice::Ssh(id));
                ssh.push(id.as_str());
            }
        }
        Self {
            choices,
            groups,
            ssh,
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
    let results = Results::new(l, &state.query.text);
    let count = results.choices.len();
    if count == 0 {
        return matches!(ev.key, Key::Enter | Key::Up | Key::Down);
    }
    let current = state.active.min(count - 1);
    let next = match ev.key {
        Key::Down => (current + 1) % count,
        Key::Up => (current + count - 1) % count,
        Key::Enter => {
            if !tx.key_repeat() {
                match &results.choices[current] {
                    Choice::Local(path) => {
                        let path = (*path).to_owned();
                        launch(s, &path);
                    }
                    Choice::Vm(id) => {
                        let id = (*id).to_owned();
                        crate::remote::new_session(s, &id);
                    }
                    Choice::Ssh(id) => {
                        let id = (*id).to_owned();
                        crate::remote::open_ssh_machine(s, &id);
                    }
                }
            }
            return true;
        }
        _ => return false,
    };
    let key = match &results.choices[next] {
        Choice::Local(path) => crate::code_view::source_key(path, "launch"),
        Choice::Vm(id) => format!("launch-vm-row-{id}"),
        Choice::Ssh(id) => format!("launch-ssh-{id}"),
    };
    live_mut(s).panels.palette_mut().unwrap().active = next;
    tx.focus("launch-search", false);
    tx.scroll_center_in_instant("launcher-projects-scroll", key);
    true
}
