use super::*;
use crate::{
    live::live,
    split::{self, SplitOrientation},
    tests::{advance, click, design_runtime, element, fill, reveal},
};
use caelum_core::application::{
    Attachment, CodexPermissions, Command, Event, Reply, Scope, Task, TaskReply,
};
use rune::Runtime;

const ROOT: &str = "/home/dev/.caelum/checkouts/work-1234";

fn machine(rt: &mut Runtime<Workspace>) -> String {
    live_mut(&mut rt.state)
        .app
        .save_ssh_machine(None, "Workbench", "dev@workbench", None)
        .unwrap()
}

fn choose(rt: &mut Runtime<Workspace>, host: &str) {
    click(rt, "composer-target");
    click(rt, &format!("target-ssh-{host}"));
}

fn finish(rt: &mut Runtime<Workspace>, result: Result<String, String>) {
    rt.update(|s, _| {
        live_mut(s).remote.ssh_switch.as_mut().unwrap().request.0 = Some(result);
    });
    advance(rt, 0.2);
}

fn back(rt: &mut Runtime<Workspace>, project: &str) {
    click(rt, "composer-target");
    assert_eq!(
        element(rt, "target-local").description.as_deref(),
        Some(project)
    );
    click(rt, "target-local");
}

fn worktree() -> Runtime<Workspace> {
    let mut rt = design_runtime("", (1280., 900.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-worktree"));
    advance(&mut rt, 0.2);
    rt
}

fn submit_worktree(rt: &mut Runtime<Workspace>, owner: &str) -> u64 {
    click(rt, "composer-target");
    click(rt, "checkout-new");
    click(rt, "create-worktree");
    live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(id, c)| match c {
            Command::Task(Task::CreateWorktree { project, .. }) if project == owner => Some(id),
            _ => None,
        })
        .expect("worktree creation belongs to the SSH checkout")
}

fn created(rt: &mut Runtime<Workspace>, request: u64, path: &str) {
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::SshWorktree(path.into()))),
        ))
    });
    advance(rt, 0.2);
}

#[test]
fn home_opens_the_same_project_in_place_and_sends_only_to_the_chosen_machine() {
    let mut rt = design_runtime("home", (800., 620.));
    let host = machine(&mut rt);
    let l = live_mut(&mut rt.state);
    let path = l.app.projects[0].path.clone();
    l.app.home_select_project(path.clone());
    l.app.home_set_provider(Provider::OpenCode);
    l.app.home.draft.attachments.push(Attachment::new(
        "notes.md".into(),
        "context".into(),
        None,
        false,
    ));
    let before = l.app.sessions.len();
    fill(&mut rt, "home-draft", "Check this checkout");
    choose(&mut rt, &host);
    let l = live(&rt.state);
    assert_eq!(l.remote.ssh_switch.as_ref().unwrap().project, path);
    assert!(l.panels.overlay().is_none());
    click(&mut rt, "home-send");
    assert_eq!(live(&rt.state).app.sessions.len(), before);
    finish(&mut rt, Ok(ROOT.into()));
    let l = live(&rt.state);
    let checkout = l.app.ssh_checkout_at(&host, ROOT).unwrap();
    let project = project_key(&format!("{checkout}/opencode"));
    assert_eq!(l.app.home.draft.project.as_ref(), Some(&project));
    assert_eq!(l.app.home_provider(), Provider::OpenCode);
    assert_eq!(crate::panels::terminal_owner(l).as_ref(), Some(&project));
    assert_eq!(l.app.home.draft.attachments.len(), 1);
    assert_eq!(l.app.sessions.len(), before);
    back(&mut rt, &path);
    assert_eq!(live(&rt.state).app.home.draft.project.as_ref(), Some(&path));
    choose(&mut rt, &host);
    let l = live_mut(&mut rt.state);
    assert!(l.remote.ssh_switch.is_none());
    assert_eq!(l.app.home.draft.project.as_ref(), Some(&project));
    assert_eq!(l.home.editor.text, "Check this checkout");
    assert!(l.app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::Start(..) | Command::Send(..) | Command::Remote(_)
    )));
    click(&mut rt, "home-send");
    let l = live_mut(&mut rt.state);
    assert!(l.app.commands().iter().any(|(_, c)| matches!(c, Command::Start(scope, _) if scope.project == project && scope.provider == Provider::OpenCode)));
}

#[test]
fn a_split_draft_keeps_its_editor_and_the_other_pane_on_a_round_trip() {
    let mut rt = design_runtime("", (1280., 900.));
    let host = machine(&mut rt);
    let l = live_mut(&mut rt.state);
    let primary = l.app.selected.unwrap();
    let project = l.app.projects[0].path.clone();
    let draft = l.app.new_session(Scope {
        project: project.clone(),
        provider: Provider::Codex,
    });
    l.app.sessions[draft].attachments.push(Attachment::new(
        "note".into(),
        "data".into(),
        None,
        false,
    ));
    l.app.select(primary);
    l.sync_editors();
    rt.update(|s, _| split::open_session(s, draft, SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    fill(&mut rt, &format!("live-draft-{draft}"), "Run the build");
    choose(&mut rt, &host);
    finish(&mut rt, Ok(ROOT.into()));
    let l = live(&rt.state);
    let id = l.app.ssh_checkout_at(&host, ROOT).unwrap();
    let remote = project_key(id);
    assert_eq!(l.app.selected, Some(primary));
    assert_eq!(split::composer_target(l), Some(draft));
    assert_eq!(l.app.sessions[draft].scope.project, remote);
    assert_eq!(l.app.active_project.as_ref(), Some(&remote));
    assert_eq!(crate::panels::terminal_owner(l), Some(remote.clone()));
    assert_eq!(l.app.session_group(&remote), l.app.group_path(&project));
    assert!(
        l.app
            .session_feed(Some(&project), "workbench", false)
            .contains(&draft)
    );
    assert_eq!(l.drafts[draft].text, "Run the build");
    back(&mut rt, &project);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(primary));
    assert_eq!(l.app.sessions[draft].scope.project, project);
    assert_eq!(l.app.sessions[draft].attachments.len(), 1);
    assert_eq!(l.drafts[draft].text, "Run the build");
    assert_eq!(l.app.active_project.as_ref(), Some(&project));
}

#[test]
fn choosing_a_folder_after_preparation_fails_keeps_the_requesting_split_and_draft() {
    let mut rt = design_runtime("", (1280., 900.));
    let host = machine(&mut rt);
    let l = live_mut(&mut rt.state);
    let primary = l.app.selected.unwrap();
    let path = l.app.projects[0].path.clone();
    l.app.set_installed_providers(vec![Provider::Codex]);
    let draft = l.app.new_session(Scope {
        project: path.clone(),
        provider: Provider::Codex,
    });
    l.app.select(primary);
    l.sync_editors();
    rt.update(|s, _| split::open_session(s, draft, SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    fill(&mut rt, &format!("live-draft-{draft}"), "Keep this message");
    choose(&mut rt, &host);
    finish(&mut rt, Err("The repository is shallow.".into()));
    click(&mut rt, "ssh-harness-opencode");
    fill(&mut rt, "ssh-checkout-path", "/srv/existing");
    click(&mut rt, "ssh-open-checkout");
    let l = live(&rt.state);
    let id = l.app.ssh_target(&host, &path).unwrap();
    let remote = project_key(&format!("{id}/opencode"));
    assert!(l.panels.overlay().is_none());
    assert_eq!(l.app.selected, Some(primary));
    assert_eq!(split::composer_target(l), Some(draft));
    assert_eq!(l.app.sessions[draft].scope.project, remote);
    assert_eq!(l.app.sessions[draft].scope.provider, Provider::OpenCode);
    assert_eq!(l.drafts[draft].text, "Keep this message");
    back(&mut rt, &path);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(primary));
    assert_eq!(l.app.sessions[draft].scope.project, path);
    assert_eq!(l.app.sessions[draft].scope.provider, Provider::Codex);
    assert_eq!(l.drafts[draft].text, "Keep this message");
}

#[test]
fn returning_to_local_with_a_closed_source_keeps_the_primary_pane() {
    let mut rt = worktree();
    let l = live_mut(&mut rt.state);
    let primary = l.app.selected.unwrap();
    let scope = l.app.sessions[primary].scope.clone();
    let source = l.app.ssh_source(&scope.project).unwrap().to_owned();
    let secondary = l.app.new_session(scope);
    l.app.select(primary);
    l.app.close_project(&source);
    l.sync_editors();
    rt.update(|s, _| split::open_session(s, secondary, SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    back(&mut rt, "No project");
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(primary));
    let active = split::composer_target(l).unwrap();
    assert_ne!(active, primary);
    assert!(l.app.sessions[active].unbound);
    assert!(crate::panels::terminal_owner(l).is_none());
}

#[test]
fn switching_machines_keeps_the_focused_thread_even_with_a_saved_destination_chat() {
    let mut rt = design_runtime("composer-empty", (800., 620.));
    let host = machine(&mut rt);
    let l = live_mut(&mut rt.state);
    let local = l.app.selected.unwrap();
    l.app.sessions[local].scope.provider = Provider::Codex;
    l.app.sessions[local].remote_id = Some("local-thread".into());
    let path = l.app.sessions[local].scope.project.clone();
    let id = l
        .app
        .register_ssh_target(&host, "/srv/existing", Provider::OpenCode, &path)
        .unwrap();
    let project = project_key(&format!("{id}/opencode"));
    let saved = l.app.new_session(Scope {
        project,
        provider: Provider::OpenCode,
    });
    l.app.sessions[saved].remote_id = Some("remote-thread".into());
    l.app.sessions[saved].draft = "remote draft".into();
    l.app.select(local);
    let count = l.app.sessions.len();
    advance(&mut rt, 0.2);
    fill(&mut rt, &format!("live-draft-{local}"), "local draft");
    choose(&mut rt, &host);
    let l = live(&rt.state);
    assert!(l.remote.ssh_switch.is_none());
    assert!(l.panels.overlay().is_none());
    assert_eq!(l.app.selected, Some(local));
    assert_eq!(l.app.sessions[local].scope.project, project_key(&id));
    assert_eq!(l.app.sessions[local].scope.provider, Provider::Codex);
    assert_eq!(l.drafts[local].text, "local draft");
    assert_eq!(
        l.app.sessions[saved].remote_id.as_deref(),
        Some("remote-thread")
    );
    assert_eq!(l.drafts[saved].text, "remote draft");
    live_mut(&mut rt.state)
        .app
        .set_permissions(local, CodexPermissions::FullAccess);
    back(&mut rt, &path);
    let l = live(&rt.state);
    assert_eq!(l.app.sessions.len(), count);
    assert_eq!(l.app.selected, Some(local));
    assert_eq!(l.app.sessions[local].scope.project, path);
    assert_ne!(
        l.app.sessions[local].options.permissions,
        Some(CodexPermissions::FullAccess)
    );
    assert_eq!(l.drafts[local].text, "local draft");
}

#[test]
fn cancelling_or_changing_destination_discards_a_late_switch_and_failure_keeps_the_project() {
    let mut rt = design_runtime("home", (800., 620.));
    let host = machine(&mut rt);
    let l = live_mut(&mut rt.state);
    let path = l.app.projects[0].path.clone();
    l.app.home_select_project(path.clone());
    choose(&mut rt, &host);
    click(&mut rt, "composer-target");
    assert!(live(&rt.state).remote.ssh_switch.is_none());
    choose(&mut rt, &host);
    live_mut(&mut rt.state).app.home_select_general();
    finish(&mut rt, Ok(ROOT.into()));
    assert!(live(&rt.state).app.ssh_checkout_at(&host, ROOT).is_none());
    live_mut(&mut rt.state)
        .app
        .home_select_project(path.clone());
    choose(&mut rt, &host);
    live_mut(&mut rt.state).app.projects.clear();
    finish(&mut rt, Err("The selected project is unavailable.".into()));
    let l = live(&rt.state);
    assert_eq!(l.app.home.draft.project.as_ref(), Some(&path));
    assert_eq!(l.remote.ssh_picker.source.as_ref().unwrap().path, path);
    assert!(rt.find("ssh-create-error").is_some());
    assert!(rt.find("ssh-browse").is_some());
}

#[test]
fn home_ssh_branches_and_worktrees_follow_the_opencode_lane() {
    let mut rt = design_runtime("home", (800., 620.));
    let host = machine(&mut rt);
    let l = live_mut(&mut rt.state);
    let path = l.app.projects[0].path.clone();
    l.app.home_select_project(path.clone());
    l.app.home_set_provider(Provider::OpenCode);
    fill(&mut rt, "home-draft", "Run a build here");
    choose(&mut rt, &host);
    finish(&mut rt, Ok(ROOT.into()));
    let l = live_mut(&mut rt.state);
    let owner = l.app.home_scope().unwrap().project;
    let parent = l.app.ssh_target(&host, &path).unwrap().to_owned();
    let target = l
        .app
        .native_checkout(&owner)
        .unwrap()
        .native_target()
        .unwrap();
    l.native
        .fixture(&format!("{parent}/opencode"), target, false);
    let request = l
        .app
        .commands()
        .into_iter()
        .find_map(|(id, c)| match c {
            Command::Task(Task::Worktrees { project, .. }) if project == owner => Some(id),
            _ => None,
        })
        .expect("list branches on the selected provider lane");
    let listing = caelum_protocol::GitWorktrees {
        project: caelum_protocol::ProjectInfo {
            name: "work".into(),
            path: owner.clone(),
        },
        storage_directory: "/home/dev/.caelum/worktrees/work".into(),
        branches: vec!["main".into(), "develop".into()],
        default_base: "main".into(),
        suggested_branch: None,
        worktrees: vec![],
    };
    l.apply(Event::Completed(
        request,
        Ok(Reply::Task(TaskReply::SshBranches {
            listing,
            checked_out: [("main".into(), ROOT.into())].into(),
        })),
    ));
    advance(&mut rt, 0.2);
    click(&mut rt, "composer-target");
    click(&mut rt, "branch-switch-develop");
    let l = live_mut(&mut rt.state);
    let request = l
        .app
        .commands()
        .into_iter()
        .find_map(|(id, c)| match c {
            Command::Task(Task::SwitchBranch { project, branch })
                if project == owner && branch == "develop" =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("switch the remote branch");
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            request,
            Err("Changes would be overwritten".into()),
        ))
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("composer-branch-error").is_some());
    click(&mut rt, "composer-target");
    click(&mut rt, "checkout-new");
    fill(&mut rt, "worktree-branch", "work/example");
    click(&mut rt, "create-worktree");
    let l = live_mut(&mut rt.state);
    let request = l
        .app
        .commands()
        .into_iter()
        .find_map(|(id, c)| match c {
            Command::Task(Task::CreateWorktree {
                project,
                branch,
                base,
                ..
            }) if project == owner && branch == "work/example" && base == "main" => Some(id),
            _ => None,
        })
        .expect("create on SSH");
    let child = "/home/dev/.caelum/worktrees/work/work-example";
    created(&mut rt, request, child);
    let l = live_mut(&mut rt.state);
    let scope = l.app.home_scope().unwrap();
    assert_eq!(scope.provider, Provider::OpenCode);
    assert_ne!(scope.project, owner);
    assert_eq!(l.app.checkout_directory(&scope.project), child);
    assert_eq!(l.app.ssh_source(&scope.project), Some(path.as_str()));
    assert_eq!(l.app.ssh_target(&host, &path), Some(parent.as_str()));
    assert_eq!(l.home.editor.text, "Run a build here");
    assert!(l.app.projects.iter().all(|p| p.path != child));
    assert!(l.app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::Open(_) | Command::Remote(_) | Command::Start(..)
    )));
    back(&mut rt, &path);
}

#[test]
fn a_new_ssh_worktree_opens_in_the_primary_pane_and_keeps_the_parent_draft() {
    let mut rt = worktree();
    let l = live(&rt.state);
    let original = l.app.selected.unwrap();
    let parent = l.app.sessions[original].scope.project.clone();
    let draft = l.drafts[original].text.clone();
    let request = submit_worktree(&mut rt, &parent);
    created(&mut rt, request, ROOT);
    let l = live(&rt.state);
    let selected = l.app.selected.unwrap();
    let child = &l.app.sessions[selected].scope;
    assert_ne!(selected, original);
    assert_eq!(l.app.active_project.as_ref(), Some(&child.project));
    assert_eq!(l.app.checkout_directory(&child.project), ROOT);
    assert_eq!(l.app.ssh_source(&child.project), l.app.ssh_source(&parent));
    assert_eq!(l.drafts[original].text, draft);
    assert_eq!(l.app.sessions[original].scope.project, parent);
    assert_eq!(
        crate::panels::terminal_owner(l).as_ref(),
        Some(&child.project)
    );
    assert!(l.panels.overlay().is_none());
}

#[test]
fn palette_creates_on_the_host_without_starting_local_worktree_management() {
    let mut rt = worktree();
    let l = live_mut(&mut rt.state);
    let owner = l.app.active_project.clone().unwrap();
    let _ = l.app.commands();
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "new worktree");
    click(&mut rt, "palette-item-0");
    let l = live_mut(&mut rt.state);
    assert_eq!(l.panels.worktree().unwrap().project, owner);
    assert!(l.app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::Task(Task::WorktreeLifecycle { .. }) | Command::Open(_) | Command::Remote(_)
    )));
    assert!(rt.find("create-worktree").is_some());
}

#[test]
fn a_late_ssh_worktree_result_never_replaces_newer_navigation() {
    let mut rt = worktree();
    let l = live(&rt.state);
    let parent = l.app.active_project.clone().unwrap();
    let count = l.app.sessions.len();
    let request = submit_worktree(&mut rt, &parent);
    rt.update(|s, _| live_mut(s).app.select(0));
    created(&mut rt, request, ROOT);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.app.sessions.len(), count);
    assert_eq!(
        l.app.active_project.as_ref(),
        Some(&l.app.sessions[0].scope.project)
    );
    assert!(
        !l.app
            .remote
            .saved
            .checkouts
            .values()
            .any(|c| c.root.as_deref() == Some(ROOT))
    );
}

#[test]
fn a_linked_ssh_worktree_opens_in_its_split_without_moving_the_original_draft() {
    let mut rt = worktree();
    let l = live_mut(&mut rt.state);
    let initial = l.app.selected.unwrap();
    let owner = l.app.sessions[initial].scope.project.clone();
    let path = l.app.ssh_source(&owner).unwrap().to_owned();
    let original = l.drafts[initial].text.clone();
    l.app.select(0);
    rt.update(|s, _| split::open_session(s, initial, SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    let request = submit_worktree(&mut rt, &owner);
    created(&mut rt, request, ROOT);
    let l = live(&rt.state);
    let active = split::composer_target(l).unwrap();
    assert_eq!(l.app.selected, Some(0));
    assert_ne!(active, initial);
    assert_eq!(
        l.app
            .checkout_directory(&l.app.sessions[active].scope.project),
        ROOT
    );
    assert_eq!(
        l.app.active_project.as_ref(),
        Some(&l.app.sessions[active].scope.project)
    );
    assert_eq!(l.drafts[initial].text, original);
    assert_eq!(l.app.sessions[initial].scope.project, owner);
    assert_eq!(l.app.session_group(&owner), path);
    assert!(l.panels.overlay().is_none());
}

#[test]
fn ssh_provider_choices_change_the_connection_for_the_same_checkout() {
    let mut rt = worktree();
    let l = live_mut(&mut rt.state);
    let original = l.app.selected.unwrap();
    let codex = l.app.sessions[original].scope.project.clone();
    let runner = format!("{codex}/opencode");
    let draft = l.drafts[original].text.clone();
    l.app.set_installed_providers(vec![Provider::Codex]);
    let _ = l.app.commands();
    click(&mut rt, "model-trigger");
    assert!(rt.find("model-tab-antigravity").is_none());
    click(&mut rt, "model-tab-opencode");
    click(&mut rt, "option0");
    let l = live_mut(&mut rt.state);
    assert_eq!(l.app.selected, Some(original));
    assert_eq!(l.app.sessions[original].scope.project, runner);
    assert_eq!(l.app.active_project.as_ref(), Some(&runner));
    assert_eq!(crate::panels::terminal_owner(l).as_ref(), Some(&runner));
    assert_eq!(l.drafts[original].text, draft);
    assert!(l.app.native_checkout(&runner).unwrap().opencode_runner);
    assert!(l.app.commands().into_iter().any(|(_, c)| matches!(c, Command::Choices(scope) if scope.project == runner && scope.provider == Provider::OpenCode)));
    click(&mut rt, "send");
    let l = live_mut(&mut rt.state);
    assert!(l.app.commands().into_iter().any(|(_, c)| matches!(c, Command::Start(scope, _) if scope.project == runner && scope.provider == Provider::OpenCode)));
    rt.update(|s, _| {
        crate::home::open(s);
        live_mut(s).app.home_select_project(runner.clone());
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "home-draft", "Keep this on the box");
    click(&mut rt, "home-model-trigger");
    click(&mut rt, "model-tab-codex");
    click(&mut rt, "option0");
    let l = live(&rt.state);
    assert_eq!(
        l.app.home_scope().unwrap(),
        Scope {
            project: codex,
            provider: Provider::Codex
        }
    );
    assert_eq!(l.home.editor.text, "Keep this on the box");
}

#[test]
fn existing_remote_siblings_reopen_without_switching_git_or_registering_a_local_folder() {
    let mut rt = worktree();
    let l = live_mut(&mut rt.state);
    let parent = l.app.active_project.clone().unwrap();
    let source = l.app.ssh_source(&parent).unwrap().to_owned();
    let sibling = l.app.register_ssh_worktree(&parent, ROOT).unwrap();
    let initial = l.app.selected.unwrap();
    let saved = l.app.new_session(sibling.clone());
    l.app.sessions[saved].draft = "Sibling draft".into();
    l.app.select(initial);
    l.app
        .services
        .checkouts
        .get_mut(&parent)
        .unwrap()
        .ssh_worktrees
        .insert("fix/navigation".into(), ROOT.into());
    let _ = l.app.commands();
    click(&mut rt, "composer-target");
    let key = format!("branch-checkout-{ROOT}");
    reveal(&mut rt, &key);
    click(&mut rt, &key);
    let l = live_mut(&mut rt.state);
    assert_eq!(l.app.selected, Some(saved));
    assert_eq!(l.drafts[saved].text, "Sibling draft");
    assert_eq!(l.app.session_group(&sibling.project), source);
    assert!(l.app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::Open(_) | Command::Remote(_) | Command::Task(Task::SwitchBranch { .. })
    )));
    assert!(l.app.projects.iter().all(|p| p.path != ROOT));
}

#[test]
fn cancelling_a_submitted_ssh_worktree_keeps_the_original_conversation() {
    let mut rt = worktree();
    let l = live(&rt.state);
    let parent = l.app.active_project.clone().unwrap();
    let selected = l.app.selected;
    let count = l.app.sessions.len();
    let request = submit_worktree(&mut rt, &parent);
    click(&mut rt, "cancel-worktree");
    created(&mut rt, request, ROOT);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, selected);
    assert_eq!(l.app.active_project.as_ref(), Some(&parent));
    assert_eq!(l.app.sessions.len(), count);
    assert!(l.panels.overlay().is_none());
}

#[test]
fn offline_ssh_target_keeps_local_return_available_and_blocks_remote_mutations() {
    let mut rt = worktree();
    let l = live_mut(&mut rt.state);
    let parent = l.app.active_project.clone().unwrap();
    let source = l.app.ssh_source(&parent).unwrap().to_owned();
    let target = l
        .app
        .native_checkout(&parent)
        .unwrap()
        .native_target()
        .unwrap();
    let id = caelum_core::remote::native::checkout_id(&parent).unwrap();
    let _ = l.app.commands();
    rt.update(|s, _| live_mut(s).native.fixture(id, target, true));
    advance(&mut rt, 0.2);
    assert!(rt.find("native-workspace-reconnect").is_some());
    click(&mut rt, "send");
    click(&mut rt, "composer-target");
    click(&mut rt, "checkout-new");
    assert_eq!(live(&rt.state).panels.overlay(), None);
    if rt.find("target-local").is_none() {
        click(&mut rt, "composer-target");
    }
    click(&mut rt, "target-local");
    let l = live_mut(&mut rt.state);
    assert_eq!(l.app.active_project.as_ref(), Some(&source));
    assert!(l.app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::Start(..)
            | Command::Send(..)
            | Command::Remote(_)
            | Command::Task(Task::CreateWorktree { .. })
    )));
}
