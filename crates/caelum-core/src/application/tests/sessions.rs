use super::*;
use caelum_protocol::ProviderChoices;

#[test]
fn new_thread_preserves_populated_drafts_and_claims_only_unused_slots() {
    let mut app = Workspace::default();
    let scope = scope(Provider::Codex, "/project");
    let displayed = app.new_session(scope.clone());
    let named = app.new_session(scope.clone());
    let typed = app.new_session(scope.clone());
    let spare = app.new_session(scope.clone());
    let indented = app.new_session(scope.clone());
    app.sessions[displayed].draft = "Keep my draft".into();
    app.sessions[named].title = "Review the provider adapters".into();
    app.sessions[typed].draft = "Someone else's unsent work".into();
    app.sessions[indented].draft = "\n    ".into();

    app.select(displayed);
    assert_eq!(app.new_thread(scope.clone(), Some(displayed)), spare);
    assert_eq!(app.sessions[displayed].draft, "Keep my draft");
    assert_eq!(app.new_thread(scope.clone(), Some(spare)), spare);

    app.sessions[displayed].remote_id = Some("displayed-thread".into());
    app.select(displayed);
    assert_eq!(app.new_thread(scope.clone(), Some(displayed)), spare);
    assert_eq!(app.sessions[named].title, "Review the provider adapters");
    assert_eq!(app.sessions[typed].draft, "Someone else's unsent work");

    app.sessions[spare].remote_id = Some("spare-thread".into());
    app.select(displayed);
    let fresh = app.new_thread(scope.clone(), Some(displayed));
    assert_eq!(fresh, app.sessions.len() - 1);
    assert_ne!(fresh, named);
    assert_ne!(fresh, typed);
    assert_ne!(fresh, indented);
    assert_eq!(app.sessions[indented].draft, "\n    ");
}

#[test]
fn new_thread_keeps_a_split_displayed_draft_without_selecting_it() {
    let mut app = Workspace::default();
    let scope = scope(Provider::Codex, "/project");
    let primary = app.new_session(scope.clone());
    let secondary = app.new_session(scope.clone());
    app.sessions[primary].draft = "Hidden primary work".into();
    app.sessions[secondary].draft = "Focused secondary work".into();
    app.select(primary);

    let fresh = app.new_thread(scope.clone(), Some(secondary));
    assert_ne!(fresh, secondary);
    assert!(app.sessions[fresh].draft.is_empty());
    assert_eq!(app.selected, Some(primary));
    assert_eq!(app.sessions[primary].draft, "Hidden primary work");
    assert_eq!(app.sessions[secondary].draft, "Focused secondary work");
}

#[test]
fn refresh_open_sessions_refreshes_every_open_active_session_only() {
    let mut app = Workspace::default();
    app.projects.extend([
        ProjectInfo {
            path: "/a".into(),
            name: "a".into(),
        },
        ProjectInfo {
            path: "/b".into(),
            name: "b".into(),
        },
    ]);
    let first = app.new_session(scope(Provider::Codex, "/a"));
    app.sessions[first].remote_id = Some("first".into());
    let second = app.new_session(scope(Provider::OpenCode, "/a"));
    app.sessions[second].remote_id = Some("second".into());
    let other_project = app.new_session(scope(Provider::Codex, "/b"));
    app.sessions[other_project].remote_id = Some("other-project".into());
    let archived = app.new_session(scope(Provider::Codex, "/a"));
    app.sessions[archived].remote_id = Some("archived".into());
    app.sessions[archived].archive_fixture(ArchiveFixture::Stable(true));
    let closed_project = app.new_session(scope(Provider::Codex, "/closed"));
    app.sessions[closed_project].remote_id = Some("closed-project".into());

    app.refresh_open_sessions();

    let mut resumed: Vec<_> = app
        .commands()
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Resume(key) => Some(key.id),
            _ => None,
        })
        .collect();
    resumed.sort();
    assert_eq!(resumed, ["first", "other-project", "second"]);
    assert!(app.sessions[first].loading());
    assert!(app.sessions[second].loading());
    assert!(app.sessions[other_project].loading());
    assert!(!app.sessions[archived].loading());
    assert!(!app.sessions[closed_project].loading());
}

#[test]
fn refresh_open_sessions_reloads_catalogues_for_each_open_scope_once() {
    let mut app = Workspace::default();
    for path in ["/a", "/b", "/archived", "/forgotten"] {
        app.projects.push(ProjectInfo {
            path: path.into(),
            name: path.into(),
        });
    }
    app.project_roots.insert("/linked".into(), "/b".into());
    let first = app.new_session(scope(Provider::Codex, "/a"));
    app.sessions[first].remote_id = Some("first".into());
    let duplicate = app.new_session(scope(Provider::Codex, "/a"));
    app.sessions[duplicate].remote_id = Some("duplicate".into());
    let busy = app.new_session(scope(Provider::OpenCode, "/b"));
    app.sessions[busy].remote_id = Some("busy".into());
    assert!(app.send(busy, "Start turn".into()));
    app.new_session(scope(Provider::Codex, "/b"));
    app.new_session(scope(Provider::OpenCode, "/linked"));
    let archived = app.new_session(scope(Provider::OpenCode, "/archived"));
    app.sessions[archived].archive_fixture(ArchiveFixture::Stable(true));
    let forgotten = app.new_session(scope(Provider::OpenCode, "/forgotten"));
    app.sessions[forgotten].archive_fixture(ArchiveFixture::Forgotten);
    app.new_session(scope(Provider::OpenCode, "/closed"));
    app.select(first);
    app.sessions[first].draft = "Keep this draft".into();
    app.sessions[first].options.model = Some("saved-model".into());
    app.choices.insert(
        app.sessions[first].scope.clone(),
        ProviderChoices {
            models: vec![],
            agents: vec![],
            subagents: vec![],
            default_model: None,
        },
    );

    app.refresh_choices_for(scope(Provider::Codex, "/a"));
    app.refresh_project();
    app.refresh_open_sessions();
    app.refresh_open_sessions();

    let mut catalogues: Vec<_> = app
        .commands()
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Choices(scope) => Some((scope.project, scope.provider.as_str())),
            _ => None,
        })
        .collect();
    catalogues.sort();
    assert_eq!(
        catalogues,
        [
            ("/a".into(), "antigravity"),
            ("/a".into(), "codex"),
            ("/a".into(), "opencode"),
            ("/b".into(), "codex"),
            ("/b".into(), "opencode"),
            ("/linked".into(), "opencode"),
        ]
    );
    assert_eq!(app.selected, Some(first));
    assert_eq!(app.sessions[first].draft, "Keep this draft");
    assert_eq!(
        app.sessions[first].options.model.as_deref(),
        Some("saved-model")
    );
}

#[test]
fn agent_updates_during_discovery_coalesce_for_the_owning_checkout() {
    let mut app = Workspace::default();
    let owner = scope(Provider::OpenCode, "/worktree");
    let update = |path: &str| {
        Event::OpenCode(OpenCodeEvent {
            project_path: path.into(),
            event_type: "agent.updated".into(),
            data: json!({}),
            id: None,
            created: None,
            location: None,
        })
    };
    let catalogue = ProviderChoices {
        models: vec![],
        agents: vec![],
        subagents: vec![],
        default_model: None,
    };
    app.choices
        .insert(scope(Provider::Codex, "/other"), catalogue.clone());
    app.refresh_choices_for(owner.clone());
    let first = app
        .commands()
        .into_iter()
        .find_map(|(id, command)| {
            matches!(command, Command::Choices(s) if s == owner).then_some(id)
        })
        .unwrap();
    app.apply(update("/other"));
    app.apply(update("/worktree"));
    app.apply(update("/worktree"));
    assert!(app.commands().is_empty());
    app.apply(Event::Completed(
        first,
        Ok(Reply::Choices(catalogue.clone())),
    ));
    let commands = app.commands();
    let [(next, Command::Choices(target))] = commands.as_slice() else {
        panic!("expected one follow-up agent catalogue");
    };
    assert_eq!(target, &owner);
    app.apply(Event::Completed(*next, Ok(Reply::Choices(catalogue))));
    assert!(app.commands().is_empty());
}

#[test]
fn provider_exit_does_not_strand_unsent_drafts_in_the_same_checkout() {
    let mut app = Workspace::default();
    let sc = scope(Provider::Codex, "/a");
    let running = started(&mut app, sc.clone(), "thread");
    let draft = app.new_session(sc.clone());
    app.sessions[draft].draft = "first turn".into();
    app.apply(codex("/a", "thread", "codex/processExited", json!({})));

    assert!(app.sessions[running].disconnected);
    assert_eq!(app.sessions[draft].draft, "first turn");
    assert!(app.send(draft, "first turn".into()));
    assert!(app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Start(owner, _) if owner == &sc)));
}

#[test]
fn disconnect_preserves_queues_and_drafts_while_another_checkout_streams() {
    let mut app = Workspace::default();
    let a = started(&mut app, scope(Provider::Codex, "/a"), "same");
    let b = started(&mut app, scope(Provider::Codex, "/b"), "same");
    for i in [a, b] {
        for n in 1..=2 {
            assert!(app.send(i, format!("queued-{i}-{n}")));
        }
        app.sessions[i].draft = format!("draft-{i}");
    }
    app.apply(codex("/a", "same", "codex/processExited", json!({})));
    let commands = app.commands();
    let [(request, Command::Resume(owner))] = commands.as_slice() else {
        panic!("only the interrupted checkout should reconnect")
    };
    assert_eq!(owner.scope.project, "/a");
    app.apply(codex(
        "/b",
        "same",
        "item/agentMessage/delta",
        json!({"itemId":"reply","delta":"still streaming"}),
    ));
    app.apply(Event::Completed(*request, Err("offline".into())));
    assert!(app.commands().is_empty());
    assert!(app.sessions[b].working());
    for i in [a, b] {
        let session = &app.sessions[i];
        assert_eq!(session.draft, format!("draft-{i}"));
        assert_eq!(session.queue.len(), 2);
        assert_eq!(session.queue[0].text, format!("queued-{i}-1"));
        assert_eq!(session.queue[1].text, format!("queued-{i}-2"));
        assert_eq!(
            session
                .conversation
                .entries
                .iter()
                .any(|e| e.text == "still streaming"),
            i == b
        );
    }
}

#[test]
fn disconnect_recovery_is_bounded_and_resuming_restored_queues_loads_history_first() {
    let mut app = Workspace::default();
    let index = started(&mut app, scope(Provider::Codex, "/a"), "s");
    app.send(index, "queued".into());
    app.apply(codex("/a", "s", "codex/processExited", json!({})));
    let (resume, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(resume, Err("still offline".into())));
    app.apply(codex("/a", "s", "codex/processExited", json!({})));
    assert!(app.commands().is_empty());
    app.resume_queue(index);
    assert!(matches!(
        app.commands().as_slice(),
        [(_, Command::Resume(_))]
    ));
    assert_eq!(app.sessions[index].queue.len(), 1);
}

#[test]
fn discovery_during_creation_adopts_the_stable_local_session_once() {
    let mut workspace = Workspace::default();
    let origin = scope(Provider::Codex, "/a");
    let index = workspace.new_session(origin.clone());
    workspace.refresh_project();
    let list = workspace.commands().into_iter().find(|(_, command)| matches!(command, Command::List(scope) if scope.provider == Provider::Codex)).unwrap().0;
    workspace.send(index, "Hello".into());
    let create = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(
        list,
        Ok(Reply::Sessions(vec![summary(origin.clone(), "created")])),
    ));
    assert_eq!(workspace.sessions.len(), 1);
    workspace.apply(Event::Completed(
        create,
        Ok(Reply::Session(summary(origin, "created"))),
    ));
    assert_eq!(workspace.sessions.len(), 1);
    assert_eq!(
        workspace.sessions[index].remote_id.as_deref(),
        Some("created")
    );
    assert!(workspace.sessions[index].working());
}

#[test]
fn bulk_discovery_coalesces_active_and_archived_reads_independently() {
    let mut app = Workspace::default();
    let scopes = || ["/a", "/b", "/a"].into_iter().flat_map(Scope::for_project);
    app.discover_session_lists(scopes());
    let requests = app.commands();
    assert_eq!(requests.len(), 2 * 2 * Provider::ALL.len());
    // Complete opposite halves of two scopes, leaving all other requests pending.
    let active = scope(Provider::Codex, "/a");
    let archived = scope(Provider::OpenCode, "/b");
    for (id, command) in requests {
        if matches!(command, Command::List(ref s) if *s == active)
            || matches!(command, Command::ListArchived(ref s) if *s == archived)
        {
            app.apply(Event::Completed(id, Ok(Reply::Sessions(vec![]))));
        }
    }
    app.discover_session_lists(scopes());
    let next = app.commands();
    assert_eq!(next.len(), 2);
    assert!(matches!(&next[0].1, Command::List(s) if *s == active));
    assert!(matches!(&next[1].1, Command::ListArchived(s) if *s == archived));
}

#[test]
fn provider_session_discovery_includes_archived_history() {
    let mut workspace = Workspace::default();
    let scope = scope(Provider::OpenCode, "/a");
    workspace.discover_sessions(scope.clone());
    let commands = workspace.commands();
    let active = commands
        .iter()
        .find(|(_, command)| matches!(command, Command::List(current) if current == &scope))
        .unwrap()
        .0;
    let archived = commands
        .iter()
        .find(|(_, command)| matches!(command, Command::ListArchived(current) if current == &scope))
        .unwrap()
        .0;

    workspace.apply(Event::Completed(
        active,
        Ok(Reply::Sessions(vec![summary(scope.clone(), "active")])),
    ));
    workspace.apply(Event::Completed(
        archived,
        Ok(Reply::Sessions(vec![summary(scope, "archived")])),
    ));

    assert_eq!(workspace.sessions.len(), 2);
    assert!(!workspace.sessions[0].archived());
    assert!(workspace.sessions[1].archived());
}
