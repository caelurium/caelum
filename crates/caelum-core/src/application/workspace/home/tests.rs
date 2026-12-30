use super::*;
use crate::application::{Event, Snapshot};
use caelum_protocol::ProjectInfo;

fn workspace() -> Workspace {
    let mut app = Workspace::default();
    for path in ["/project", "/worktree"] {
        app.projects.push(ProjectInfo {
            name: path.into(),
            path: path.into(),
        });
    }
    app.new_session(Scope {
        project: "/project".into(),
        provider: Provider::Codex,
    });
    app.sessions[0].draft = "Existing conversation draft".into();
    app.home_select_project("/worktree".into());
    app.home_set_provider(Provider::OpenCode);
    app.home.draft.options.model = Some("home-model".into());
    app.home.draft.text = "Start something new".into();
    app.home.draft.attachments.push(Attachment::new(
        "notes.rs".into(),
        "Context".into(),
        None,
        false,
    ));
    app.commands();
    app
}

#[test]
fn home_codex_permissions_stay_with_the_selected_project() {
    use crate::application::CodexPermissions;
    let mut app = workspace();
    app.home_set_provider(Provider::Codex);
    app.set_home_permissions(CodexPermissions::FullAccess);
    assert_eq!(
        app.home_options().permissions,
        Some(CodexPermissions::FullAccess)
    );
    app.home_select_project("/project".into());
    assert_eq!(app.home_options().permissions, None);
    app.set_home_permissions(CodexPermissions::AutoWorkspace);
    let index = app.send_home().unwrap();
    assert_eq!(
        app.sessions[index].options.permissions,
        Some(CodexPermissions::AutoWorkspace)
    );
    assert_eq!(app.home_options().permissions, None);
}

#[test]
fn home_submission_owns_a_fresh_session_with_exact_scope_and_options() {
    let mut app = workspace();
    let index = app.send_home().unwrap();
    assert_eq!(index, 1);
    assert_eq!(app.selected, Some(index));
    assert_eq!(app.sessions[0].draft, "Existing conversation draft");
    assert_eq!(
        app.sessions[index].scope,
        Scope {
            project: "/worktree".into(),
            provider: Provider::OpenCode
        }
    );
    assert_eq!(
        app.sessions[index].options.model.as_deref(),
        Some("home-model")
    );
    assert!(app.home.draft.text.is_empty());
    assert!(app.home.draft.attachments.is_empty());
    assert!(app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Start(scope, _) if scope.project == "/worktree")));
    assert!(app.send_home().is_none());
    assert_eq!(app.sessions.len(), 2);
}

#[test]
fn first_prompt_resolves_only_skills_from_the_selected_checkout() {
    let mut app = workspace();
    let current = app.home_scope().unwrap();
    let other = Scope {
        project: "/project".into(),
        ..current.clone()
    };
    let skill = |id: &str| crate::opencode::Skill {
        id: id.into(),
        name: id.into(),
        description: String::new(),
    };
    app.load_skills(other.clone());
    app.home.draft.text = "Use $other $review".into();
    assert!(app.send_home().is_none());
    assert_eq!(app.home.draft.text, "Use $other $review");
    let mut reads = app.commands();
    reads.reverse();
    for (request, command) in reads {
        let Command::Skills(owner) = command else {
            continue;
        };
        let id = if owner == current { "review" } else { "other" };
        app.apply(Event::Completed(
            request,
            Ok(Reply::Skills(vec![skill(id)])),
        ));
    }
    let index = app.send_home().unwrap();
    assert_eq!(
        app.sessions[index].pending_prompt().unwrap().skills,
        ["review"]
    );
}

#[test]
fn missing_target_or_invalid_submission_keeps_home_and_existing_session() {
    let mut app = workspace();
    let draft = app.home.draft.clone();
    app.projects.clear();
    assert!(app.send_home().is_none());
    assert_eq!(app.home.draft, draft);
    assert_eq!(app.sessions.len(), 1);
    app.projects.push(ProjectInfo {
        name: "Worktree".into(),
        path: "/worktree".into(),
    });
    app.home.draft.text = "/unknown".into();
    assert!(app.send_home().is_none());
    assert_eq!(app.sessions.len(), 1);
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.home.draft.text, "/unknown");
    assert_eq!(app.home.draft.attachments, draft.attachments);
}

#[test]
fn project_opening_is_scoped_and_never_creates_or_selects_a_session() {
    let mut app = workspace();
    app.home_open_project("/old".into());
    let first = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    app.home_open_project("/new".into());
    let second = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    app.apply(Event::Completed(
        second,
        Ok(Reply::Project(ProjectInfo {
            name: "New".into(),
            path: "/new".into(),
        })),
    ));
    app.apply(Event::Completed(
        first,
        Ok(Reply::Project(ProjectInfo {
            name: "Old".into(),
            path: "/old".into(),
        })),
    ));
    assert_eq!(app.home.draft.project.as_deref(), Some("/new"));
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.sessions.len(), 1);
    assert_eq!(app.home.draft.text, "Start something new");
    assert!(!app.home.opening());
}

#[test]
fn preview_selections_keep_their_ranges_and_respect_pending_attachment_slots() {
    let mut app = workspace();
    let selection = |line| {
        Attachment::new(
            "src/lib.rs".into(),
            "return;".into(),
            Some((line, line)),
            false,
        )
    };
    app.home_attach_file("pending.rs".into());
    for line in 1..=14 {
        app.home.attach(selection(line));
    }
    app.home.attach(selection(3));
    assert_eq!(app.home.draft.attachments.len(), 15);
    assert!(app.home.error.is_none());
    app.home.attach(selection(20));
    assert!(app.home.error.is_some());
    assert_eq!(app.home.draft.attachments.len(), 15);
    assert_eq!(app.home.attaching, 1);
}

#[test]
fn stale_attachment_does_not_change_a_new_target_or_its_pending_count() {
    let mut app = workspace();
    app.home_attach_image("Old.png".into(), vec![]);
    let first = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::EncodeImage { .. })))
        .unwrap()
        .0;
    assert!(app.send_home().is_none());
    app.home_select_project("/project".into());
    app.home_attach_image("New.png".into(), vec![]);
    let second = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::EncodeImage { .. })))
        .unwrap()
        .0;
    app.apply(Event::Completed(
        first,
        Ok(Reply::Task(TaskReply::Image("old-data".into()))),
    ));
    assert_eq!(app.home.attaching, 1);
    let image = "new-data".repeat(20_000);
    app.apply(Event::Completed(
        second,
        Ok(Reply::Task(TaskReply::Image(image.clone()))),
    ));
    assert_eq!(app.home.attaching, 0);
    assert_eq!(app.home.draft.attachments.last().unwrap().content, image);
    assert!(!app
        .home
        .draft
        .attachments
        .iter()
        .any(|a| a.content == "old-data"));
}

#[test]
fn home_round_trips_and_older_snapshots_default_to_an_empty_home() {
    let app = workspace();
    let snapshot = app.snapshot();
    let json = serde_json::to_value(&snapshot).unwrap();
    let restored: Snapshot = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(restored.home, app.home.draft);
    let mut old = json;
    old.as_object_mut().unwrap().remove("home");
    assert_eq!(
        serde_json::from_value::<Snapshot>(old).unwrap().home,
        HomeDraft::default()
    );
    let mut fresh = Workspace::default();
    fresh.enable_store("/unused-in-home-test".into());
    let id = fresh.commands()[0].0;
    fresh.apply(Event::Completed(
        id,
        Ok(Reply::Snapshot(Some(Box::new(restored)))),
    ));
    assert_eq!(fresh.home.draft, snapshot.home);
}

#[test]
fn home_send_during_load_preserves_the_launch_draft_and_saved_workspace() {
    let saved = workspace().snapshot();
    let mut app = Workspace::default();
    app.enable_store("/unused-in-home-test".into());
    let (load, Command::Load(_)) = app.commands().pop().unwrap() else {
        panic!("expected startup load");
    };
    app.home.draft.text = "Typing during launch".into();
    assert_eq!(app.send_home(), None);
    assert!(app.sessions.is_empty());
    assert!(app.commands().is_empty());

    app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(saved.clone())))),
    ));
    assert_eq!(app.home.draft.text, "Typing during launch");
    let next = app
        .commands()
        .into_iter()
        .find_map(|(_, command)| match command {
            Command::Save(_, snapshot) => Some(snapshot),
            _ => None,
        })
        .expect("save the launch draft");
    assert_eq!(next.home, app.home.draft);
    assert_eq!(next.projects, saved.projects);
    assert_eq!(next.open_tabs, saved.open_tabs);
    assert_eq!(next.sessions.len(), 1);
    assert_eq!(next.sessions[0].local_id, saved.sessions[0].local_id);
    assert_eq!(next.sessions[0].draft, saved.sessions[0].draft);
}

#[test]
fn returning_home_invalidates_an_older_project_navigation() {
    let mut app = workspace();
    app.open_project("/late".into());
    let id = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    app.leave_conversation();
    app.apply(Event::Completed(
        id,
        Ok(Reply::Project(ProjectInfo {
            name: "Late".into(),
            path: "/late".into(),
        })),
    ));
    assert_eq!(app.selected, None);
    assert_eq!(app.sessions.len(), 1);
}

#[test]
fn home_defaults_to_general_chat_and_attaches_to_project_later() {
    let mut app = Workspace::default();
    app.projects.push(ProjectInfo {
        name: "Repo".into(),
        path: "/repo".into(),
    });
    assert!(app.home.draft.project.is_none());
    assert!(app.home_project_available());
    app.home.draft.text = "Brainstorm an idea".into();

    // Sending from Home without a project creates an unbound General session in a scratch dir.
    let index = app.send_home().expect("expected General session");
    assert!(app.sessions[index].unbound);
    assert!(app.active_project.is_none());
    assert!(std::path::Path::new(&app.sessions[index].scope.project).is_dir());
    assert!(app.sidebar_sessions(None, "", false).is_empty());
    assert!(app.sidebar_sessions(Some("/repo"), "", false).is_empty());
    assert_eq!(
        app.general_sidebar_sessions("", false),
        [crate::application::FeedSession::Local(index)]
    );
    app.preferences.session_scope = crate::application::SessionScope::CurrentProject;
    assert!(app.sidebar_sessions(None, "", false).is_empty());
    assert!(app
        .dashboard_sessions("", false)
        .contains(&crate::application::FeedSession::Local(index)));

    // Complete the initial Start command so the thread is idle, then attach it to /repo.
    let start_id = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Start(_, _)))
        .expect("expected Start command")
        .0;
    let scope = app.sessions[index].scope.clone();
    app.apply(Event::Completed(
        start_id,
        Ok(Reply::Session(crate::application::Summary {
            key: crate::application::SessionKey {
                scope,
                id: "general-thread-1".into(),
            },
            title: "Brainstorm an idea".into(),
            updated_at: None,
            working: false,
            parent_id: None,
            options: Default::default(),
        })),
    ));
    let send_id = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Send(..)))
        .expect("expected Send command")
        .0;
    app.apply(Event::Completed(send_id, Ok(Reply::Done)));
    app.sessions[index].conversation.set_working(false);
    assert!(app.can_attach_to_project(index));
    assert!(app.attach_to_project(index, "/repo".into()));

    let session = &app.sessions[index];
    assert!(!session.unbound);
    assert_eq!(session.scope.project, "/repo");
    assert!(session.remote_id.is_none());
    assert_eq!(session.provider_switch.threads.len(), 1);
    assert!(session.provider_switch.needs_context);
}
