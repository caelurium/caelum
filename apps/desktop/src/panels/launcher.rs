use rune::{El, col, row};
use rune_kit::{Kit, ScrollBar};

use crate::context::EditMenu;
use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::{Screen, scroll};

pub fn open_launcher(s: &mut Workspace) {
    let l = live_mut(s);
    l.refresh_installed_providers();
    let preferred = l
        .app
        .selected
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
    l.panels.set_overlay(Some(Screen::Launcher));
    l.commands.search.clear();
    l.commands.search.focused = true;
}

fn resolved_launch_provider(l: &crate::live::Live) -> caelum_core::application::Provider {
    let available = l.app.available_providers(None);
    if available.is_empty() || available.contains(&l.panels.launch_provider) {
        l.panels.launch_provider
    } else {
        available[0]
    }
}

pub(super) fn launcher(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let mut body = col().w_full().h_full().min_h(0.0).gap(12.0);
    let available = l.app.available_providers(None);
    let launch_provider = resolved_launch_provider(l);
    let home = crate::home::is_home(s);
    if !home && available.len() > 1 {
        let mut provider_tabs = ui::segmented_track(k);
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
    body = body.child(
        ui::field(
            &l.commands.search,
            "Find session destination",
            "Find a project, worktree or VM…",
            k,
        )
        .edit_menu("launch-search", |s| Some(&mut live_mut(s).commands.search)),
    );
    let query = l.commands.search.text.to_lowercase();
    let mut projects = col().w_full().gap(12.0);
    let selected = crate::checkouts::navigation_path(l);
    if home && "general".contains(&query) {
        projects = projects.child(
            ui::choice(
                "General",
                "Continue without a project",
                selected.is_none(),
                k,
            )
            .key("launch-general")
            .on_press(|s: &mut Workspace| crate::home::select_destination(live_mut(s), None)),
        );
    }
    for project in l
        .app
        .projects
        .iter()
        .filter(|p| l.app.group_path(&p.path) == p.path)
    {
        let matches_project = format!("{} {}", project.name, project.path)
            .to_lowercase()
            .contains(&query);
        let managed: Vec<_> = l.app.managed_worktrees(&project.path).collect();
        let saved_trees = l.app.projects.iter().filter(|p| {
            p.path != project.path
                && l.app.project_roots.get(&p.path) == Some(&project.path)
                && !managed.iter().any(|tree| tree.project.path == p.path)
        });
        let trees: Vec<_> = managed
            .iter()
            .copied()
            .map(|tree| (&tree.project, Some(tree)))
            .chain(saved_trees.map(|p| (p, None)))
            .filter(|(p, tree)| {
                matches_project
                    || format!(
                        "{} {} {}",
                        tree.map_or(p.path.as_str(), |t| t.path.as_str()),
                        tree.map_or(p.name.as_str(), crate::checkouts::name),
                        tree.and_then(|t| t.branch.as_deref()).unwrap_or_default()
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .collect();
        let vms = crate::remote::launcher_group(s, k, &project.path, &query, matches_project);
        if !matches_project && trees.is_empty() && vms.is_none() {
            continue;
        }
        let path = project.path.clone();
        let tree_project = path.clone();
        let manage_project = path.clone();
        let remote_project = crate::remote::launch_source_for(l, &path).to_owned();
        let mut group = col()
            .w_full()
            .gap(2.0)
            .role("group")
            .label(format!("Session destinations for {}", project.name))
            .key(crate::code_view::source_key(&path, "launch-group"))
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        ui::choice(
                            &project.name,
                            &format!("Project folder · {}", project.path),
                            selected == Some(&path),
                            k,
                        )
                        .disabled(!l.app.checkout_available(&project.path))
                        .on_press(move |s: &mut Workspace| launch(s, &path))
                        .h(50.0)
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
                                crate::checkouts::manage(s, manage_project.clone())
                            })
                            .build(k)
                            .key(crate::code_view::source_key(
                                &project.path,
                                "launch-manage-worktrees",
                            )),
                    ),
            );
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
                    .disabled(!l.app.checkout_available(&checkout.path))
                    .h(46.0)
                    .label(if home {
                        format!("Use {} / {name} for this draft", project.name)
                    } else {
                        format!("New session in {} / {name}", project.name)
                    })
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
        group = group.children(vms);
        if let Some(error) = crate::checkouts::error(&l.app, &project.path) {
            group = group.child(ui::caption(error, k).wrap().color(k.c.danger.fg).px(10.0));
        }
        projects = projects.child(group);
    }
    body.child(
        scroll(projects)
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
            .child(rune::el().grow(1.0))
            .child(crate::remote::create_button(k))
    })
}

fn launch(s: &mut Workspace, path: &str) {
    let l = live_mut(s);
    if l.panels.screen == Screen::Home {
        crate::home::select_destination(l, Some(path));
        return;
    }
    if !l.app.select_checkout(path) {
        return;
    }
    let provider = resolved_launch_provider(l);
    l.app.project_draft(caelum_core::application::Scope {
        project: path.into(),
        provider,
    });
    l.sync_editors();
    l.panels.set_overlay(None);
    l.panels.screen = Screen::Conversation;
    l.focus();
}
