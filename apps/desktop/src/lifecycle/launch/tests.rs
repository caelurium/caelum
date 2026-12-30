use super::{Target, project_argument};

#[test]
fn project_links_and_relative_paths_reach_the_same_absolute_launch_contract() {
    let path = std::path::Path::new("/projects/café #1 & 2");
    let url = caelum_core::desktop::project_url(path).unwrap();
    assert!(
        matches!(project_argument(&url), Ok(Target::Project(p)) if p == path.to_str().unwrap())
    );
    assert!(
        matches!(project_argument("."), Ok(Target::Project(p)) if std::path::Path::new(&p).is_absolute())
    );
    assert!(project_argument("caelum://open?path=relative").is_err());
    assert!(project_argument("caelum://open?path=/a&run=command").is_err());
    assert!(project_argument("/a\0b").is_err());
}

#[test]
fn restarting_a_remote_conversation_leaves_project_open_to_the_snapshot() {
    for project in [
        "ssh://checkout/ssh-box/opencode",
        "boat://checkout/vm/opencode",
    ] {
        let mut state = project_argument(project).unwrap().workspace();
        let live = state.live.as_mut().unwrap();
        assert_eq!(live.panels.screen, crate::panels::Screen::Conversation);
        assert!(!live.app.opening_project());
    }
}

#[test]
fn update_restores_the_selected_ssh_draft_without_opening_a_local_project() {
    use caelum_core::application::{Event, Provider, Reply, Scope, Workspace};
    use caelum_core::remote::native::project_key;

    let mut saved = Workspace::default();
    let host = saved
        .save_ssh_machine(None, "Builder", "builder", None)
        .unwrap();
    let id = saved
        .register_ssh_checkout(&host, "/srv/project", Provider::OpenCode)
        .unwrap();
    let project = project_key(&format!("{id}/opencode"));
    let slot = saved.new_session(Scope {
        project: project.clone(),
        provider: Provider::OpenCode,
    });
    saved.sessions[slot].draft = "Resume here".into();

    let directory = tempfile::tempdir().unwrap();
    assert!(matches!(
        project_argument(&project),
        Ok(Target::RestoreSession)
    ));
    let mut live = Target::RestoreSession.workspace().live.unwrap();
    assert!(!live.app.opening_project());
    live.app
        .enable_store(directory.path().join("workspace.json"));
    let load = live.app.commands()[0].0;
    live.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(saved.snapshot())))),
    ));
    assert_eq!(live.panels.screen, crate::panels::Screen::Conversation);
    assert_eq!(live.app.active_project.as_deref(), Some(project.as_str()));
    assert_eq!(live.drafts[live.app.selected.unwrap()].text, "Resume here");
    assert!(live.app.projects.is_empty());
}
