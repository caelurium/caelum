use super::*;

fn chat() -> (Workspace, usize) {
    let mut app = Workspace::default();
    let index = app.new_general_session(Provider::OpenCode);
    app.sessions[index].remote_id = Some("ses_moved".into());
    app.sessions[index].draft = "Keep this draft".into();
    app.open_tabs.push(FeedSession::Local(index));
    (app, index)
}

fn project(path: &str) -> ProjectInfo {
    ProjectInfo {
        path: path.into(),
        name: path.into(),
    }
}

fn restore(saved: Snapshot) -> Workspace {
    let mut app = Workspace::default();
    app.enable_store("unused-relocation-test.json".into());
    let load = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(saved)))),
    ));
    app
}

#[test]
fn verified_move_promotes_the_same_thread_and_saves_it_as_a_project_session() {
    let (mut app, index) = chat();
    let local_id = app.sessions[index].local_id;
    let scratch = app.sessions[index].scope.project.clone();
    let rows = [FeedSession::Local(index)];
    let message = json!({"id":"msg_old", "type":"user", "text":"History"});
    app.sessions[index].conversation.history(
        Provider::OpenCode,
        std::slice::from_ref(&message),
        false,
    );
    app.projects.push(project("/repo"));
    move_event(&mut app, &scratch, "/repo");
    let (check, change) = move_check(&mut app, "/repo");
    assert_eq!(app.general_sidebar_sessions("", false), rows);
    assert_eq!(app.active_project, None);
    app.apply(Event::Completed(check, Ok(Reply::SessionMoved(change))));

    let destination = summary(scope(Provider::OpenCode, "/repo"), "ses_moved");
    let session = &app.sessions[index];
    assert!(!session.unbound);
    assert_eq!(session.local_id, local_id);
    assert_eq!(session.key().as_ref(), Some(&destination.key));
    assert_eq!(session.conversation.entries[0].text, "History");
    assert_eq!(session.draft, "Keep this draft");
    assert_eq!(app.selected, Some(index));
    assert_eq!(app.active_project.as_deref(), Some("/repo"));
    assert!(app.general_sidebar_sessions("", false).is_empty());
    assert_eq!(app.sidebar_sessions(Some("/repo"), "", false), rows);

    let dir = tempfile::tempdir().unwrap();
    let store = Store(dir.path().join("workspace.json"));
    store.save(&app.snapshot()).unwrap();
    let saved = store.load().unwrap().unwrap();
    assert!(!saved.sessions[index].unbound);
    assert!(saved.sessions[index].previous_threads.is_empty());
    assert!(!saved.sessions[index].needs_context);
    assert_eq!(saved.remembered["/repo"], index);
    assert_eq!(saved.remembered_checkouts["/repo"], index);
    assert!(!saved.remembered_checkouts.contains_key(&scratch));

    let mut restored = restore(saved);
    assert_eq!(restored.sessions.len(), 1);
    assert_eq!(restored.open_tabs, rows);
    assert_eq!(restored.selected, Some(index));
    assert_eq!(restored.active_project.as_deref(), Some("/repo"));
    assert!(!restored.sessions[index].unbound);
    assert_eq!(restored.sessions[index].local_id, local_id);
    assert_eq!(restored.sessions[index].draft, "Keep this draft");
    let (request, key) = refresh(&mut restored, index);
    assert_eq!(key, destination.key);
    let Reply::History(history) = page(vec![message], false) else {
        unreachable!()
    };
    restored.apply(Event::Completed(
        request,
        Ok(Reply::Resumed(destination, Box::new(history))),
    ));
    assert_eq!(
        restored.sessions[index].conversation.entries[0].text,
        "History"
    );
}

#[test]
fn a_chat_moving_to_a_linked_checkout_remembers_the_project_and_exact_worktree() {
    let repo = crate::worktrees::TestRepository::new();
    let tree = repo
        .client
        .create(&repo.repo, "feature", "main", "")
        .unwrap();
    let listing = repo.client.list(&repo.repo, "").unwrap().unwrap();
    let root = listing.project.path.clone();
    let path = tree.project.path;
    let (mut app, index) = chat();
    app.projects.push(listing.project.clone());
    app.task(Task::Worktrees {
        project: root.clone(),
        directory: String::new(),
    });
    let request = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        request,
        Ok(Reply::Task(TaskReply::Worktrees(Some(listing)))),
    ));
    move_event(&mut app, &path, &path);
    let (check, change) = move_check(&mut app, &path);
    app.apply(Event::Completed(check, Ok(Reply::SessionMoved(change))));

    assert_eq!(app.active_project.as_ref(), Some(&path));
    assert_eq!(app.sessions[index].scope.project, path);
    assert_eq!(
        FeedSession::Local(index).project_group(&app),
        Some(root.as_str())
    );
    let saved = app.snapshot();
    assert_eq!(saved.remembered[&root], index);
    assert_eq!(saved.remembered_checkouts[&path], index);
    assert!(!saved.remembered_checkouts.contains_key(&root));
}

#[test]
fn a_git_verified_worktree_does_not_inherit_the_scratch_directory_as_its_root() {
    let (mut app, index) = chat();
    app.projects.push(project("/repo"));
    app.project_roots.insert("/tree".into(), "/repo".into());
    let (request, from) = refresh(&mut app, index);
    moved(&mut app, request, from, "/tree");

    assert_eq!(app.group_path("/tree"), "/repo");
    assert!(app.checkout_available("/tree"));
    assert_eq!(
        app.sidebar_sessions(Some("/repo"), "", false),
        app.open_tabs
    );
    assert_eq!(app.snapshot().remembered["/repo"], index);
}

#[test]
fn a_verified_move_between_scratch_directories_stays_in_chats() {
    let (mut app, index) = chat();
    let other = app.new_background_general_draft(Provider::OpenCode);
    let path = app.sessions[other].scope.project.clone();
    app.projects.push(project(&path));
    move_event(&mut app, &path, &path);
    let (request, change) = move_check(&mut app, &path);
    app.apply(Event::Completed(request, Ok(Reply::SessionMoved(change))));

    assert_eq!(app.sessions[index].scope.project, path);
    assert!(app.sessions[index].unbound);
    assert!(app.active_project.is_none());
    assert_eq!(app.general_sidebar_sessions("", false), app.open_tabs);
    assert!(app.snapshot().remembered_checkouts.is_empty());
}

#[test]
fn a_failed_check_and_superseded_verification_leave_the_chat_in_scratch() {
    let (mut app, index) = chat();
    let original = app.snapshot();
    app.projects.extend([project("/first"), project("/second")]);
    let (stale, from) = refresh(&mut app, index);
    move_event(&mut app, "/first", "/first");
    let (first, change) = move_check(&mut app, "/first");
    move_event(&mut app, "/second", "/second");
    let (second, _) = move_check(&mut app, "/second");
    app.apply(Event::Completed(first, Ok(Reply::SessionMoved(change))));
    app.apply(Event::Completed(second, Err("verification failed".into())));
    moved(&mut app, stale, from, "/first");

    assert_eq!(app.snapshot().sessions, original.sessions);
    assert_eq!(app.open_tabs, original.open_tabs);
    assert_eq!(app.active_project, None);
    assert_eq!(app.general_sidebar_sessions("", false), app.open_tabs);
    assert!(app.snapshot().remembered_checkouts.is_empty());
}

#[test]
fn restore_repairs_old_project_and_worktree_chats_but_not_scratch_or_unrelated_threads() {
    let (mut app, index) = chat();
    let scratch = app.sessions[index].scope.project.clone();
    // Even an explicitly opened scratch folder is still a chat location.
    app.projects.extend([project(&scratch), project("/repo")]);
    app.project_roots.insert("/linked".into(), "/repo".into());
    let mut legacy = |provider, path: &str, id: Option<&str>| {
        let i = app.new_background_session(scope(provider, path));
        app.sessions[i].remote_id = id.map(str::to_owned);
        app.sessions[i].unbound = true;
        i
    };
    let root = legacy(Provider::OpenCode, "/repo", Some("ses_root"));
    let linked = legacy(Provider::OpenCode, "/linked", Some("ses_linked"));
    let unknown = legacy(Provider::OpenCode, "/repo/unknown", Some("ses_unknown"));
    let codex = legacy(Provider::Codex, "/repo", Some("other"));
    let draft = legacy(Provider::OpenCode, "/repo", None);
    app.select(linked);
    let original = app.sessions[linked].key();
    let mut restored = restore(app.snapshot());

    assert_eq!(restored.selected, Some(linked));
    assert_eq!(restored.active_project.as_deref(), Some("/linked"));
    assert_eq!(restored.sessions[linked].key(), original);
    assert_eq!(restored.snapshot().remembered["/repo"], linked);
    let saved = restored
        .commands()
        .into_iter()
        .find_map(|(_, c)| match c {
            Command::Save(_, snapshot) => Some(snapshot),
            _ => None,
        })
        .expect("persist the correction");
    assert!(!saved.sessions[root].unbound);
    assert!(!saved.sessions[linked].unbound);
    assert_eq!(saved.remembered_checkouts["/repo"], root);
    assert!(!saved.remembered_checkouts.contains_key(&scratch));
    for i in [index, unknown, codex, draft] {
        assert!(saved.sessions[i].unbound);
    }
    let mut again = restore((*saved).clone());
    again.select(index);
    let (request, key) = refresh(&mut again, index);
    assert_eq!(key.scope.project, scratch);
    again.apply(Event::Completed(
        request,
        Ok(Reply::Session(summary(key.scope, &key.id))),
    ));
    assert!(again.sessions[index].unbound);
    assert!(again.active_project.is_none());
    assert!(again
        .general_sidebar_sessions("", false)
        .contains(&FeedSession::Local(index)));
}

#[test]
fn refresh_reconciles_a_project_recognised_after_restore_without_stealing_selection() {
    let (mut app, index) = chat();
    app.sessions[index].scope.project = "/later".into();
    let other = app.new_general_session(Provider::OpenCode);
    let mut restored = restore(app.snapshot());
    assert!(restored.sessions[index].unbound);
    restored.projects.push(project("/later"));
    let (request, key) = refresh(&mut restored, index);
    restored.apply(Event::Completed(
        request,
        Ok(Reply::Session(summary(key.scope, &key.id))),
    ));
    assert!(!restored.sessions[index].unbound);
    assert_eq!(restored.snapshot().remembered_checkouts["/later"], index);
    assert_eq!(restored.selected, Some(other));
    assert!(restored.active_project.is_none());
}

#[test]
fn discovery_can_repair_the_current_owner_but_cannot_promote_a_pending_move() {
    let (mut app, index) = chat();
    app.sessions[index].scope.project = "/repo".into();
    app.projects.extend([project("/repo"), project("/other")]);
    let owner = app.sessions[index].scope.clone();
    let (stale, _) = refresh(&mut app, index);
    let list = discover_session_list(&mut app, &owner, false);
    move_event(&mut app, "/repo", "/other");
    let (check, _) = move_check(&mut app, "/other");
    let listed = || Ok(Reply::Sessions(vec![summary(owner.clone(), "ses_moved")]));
    app.apply(Event::Completed(list, listed()));
    assert!(app.sessions[index].unbound);
    app.apply(Event::Completed(check, Err("not at destination".into())));
    app.apply(Event::Completed(
        stale,
        Ok(Reply::Session(summary(owner.clone(), "ses_moved"))),
    ));
    assert!(app.sessions[index].unbound);

    let list = discover_session_list(&mut app, &owner, false);
    app.apply(Event::Completed(list, listed()));
    assert!(!app.sessions[index].unbound);
    assert_eq!(app.active_project.as_deref(), Some("/repo"));
    assert_eq!(app.selected, Some(index));
}
