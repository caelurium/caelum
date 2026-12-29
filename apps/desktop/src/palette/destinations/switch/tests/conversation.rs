use super::*;

#[test]
fn conversation_local_resumes_the_exact_checkout_only_when_it_has_no_thread() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    project(&mut l.app, "/root/tree", "Tree");
    project(&mut l.app, "/root/empty", "Empty");
    let existing = l.app.new_session(Scope {
        project: "/root/tree".into(),
        provider: Provider::Codex,
    });
    l.app.sessions[existing].draft = "Remembered worktree draft".into();
    let other = l.app.new_session(Scope {
        project: "/root".into(),
        provider: Provider::Codex,
    });
    l.app.select(other);
    l.panels.screen = Screen::Conversation;

    local(&mut s, "/root/tree");
    let l = live(&s);
    assert_eq!(l.app.selected, Some(existing));
    assert_eq!(l.app.sessions[existing].draft, "Remembered worktree draft");

    let before = l.app.sessions.len();
    local(&mut s, "/root/empty");
    let l = live(&s);
    assert_eq!(l.app.sessions.len(), before + 1);
    let created = l.app.selected.unwrap();
    assert_eq!(l.app.sessions[created].scope.project, "/root/empty");
    assert!(l.app.sessions[created].draft.is_empty());
}

#[test]
fn conversation_local_keeps_the_focused_split_draft_and_pane() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root/a", "A");
    project(&mut l.app, "/root/b", "B");
    let primary = l.app.new_session(Scope {
        project: "/root/a".into(),
        provider: Provider::Codex,
    });
    let secondary = l.app.new_session(Scope {
        project: "/root/b".into(),
        provider: Provider::Codex,
    });
    l.app.sessions[primary].draft = "Primary draft".into();
    l.app.sessions[secondary].draft = "Secondary draft".into();
    l.app.select(primary);
    l.panels.screen = Screen::Conversation;
    l.window_width.set(1280.0);
    l.split.deck = vec![crate::split::SecondaryPane::Session(secondary)];
    l.split.active = crate::split::ActivePane::Secondary;
    l.sync_editors();

    local(&mut s, "/root/b");
    let l = live(&s);
    assert_eq!(l.app.selected, Some(primary));
    assert_eq!(l.app.sessions.len(), 2);
    assert_eq!(l.app.sessions[primary].draft, "Primary draft");
    assert_eq!(l.app.sessions[secondary].draft, "Secondary draft");
    assert_eq!(l.split.active, crate::split::ActivePane::Secondary);
    assert_eq!(
        l.split.visible_secondary(),
        Some(&crate::split::SecondaryPane::Session(secondary))
    );
}

#[test]
fn conversation_vm_resumes_the_saved_thread_without_creating_a_session() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    let thread = saved_thread();
    l.app
        .remote
        .saved
        .checkouts
        .insert("checkout-example".into(), checkout("/root", thread.clone()));
    l.panels.screen = Screen::Conversation;
    let sessions = l.app.sessions.len();
    let selected = l.app.selected;

    vm(&mut s, "checkout-example");
    let l = live(&s);
    assert!(l.managed_thread());
    assert_eq!(
        l.app.remote.saved.selected.as_deref(),
        Some("checkout-example")
    );
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"].thread,
        thread
    );
    assert_eq!(l.app.sessions.len(), sessions);
    assert_eq!(l.app.selected, selected);
    assert_no_new_work(&mut s);
}

#[test]
fn conversation_vm_resumes_an_existing_native_thread_instead_of_the_boat_row() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    let id = "checkout-example";
    let native = l.app.new_session(Scope {
        project: native::project_key(id),
        provider: Provider::Codex,
    });
    l.app.sessions[native].draft = "Native draft".into();
    let unrelated = l.app.new_session(Scope {
        project: native::project_key(id),
        provider: Provider::Codex,
    });
    l.app.sessions[unrelated].scope.provider = Provider::OpenCode;
    l.app.sessions[unrelated].draft = "Other provider draft".into();
    let other = l.app.new_session(Scope {
        project: "/root".into(),
        provider: Provider::Codex,
    });
    l.app.select(other);
    l.app.remote.saved.checkouts.insert(
        id.into(),
        checkout(
            "/root",
            Thread::with_continuation(
                VmProvider::Codex,
                caelum_core::remote::Continuation {
                    id: "thread-example".into(),
                    title: "Saved VM thread".into(),
                    chat: Default::default(),
                    base: None,
                },
                "Parked VM draft".into(),
            ),
        ),
    );
    l.panels.screen = Screen::Conversation;
    let sessions = l.app.sessions.len();

    vm(&mut s, id);
    let l = live(&s);
    assert_eq!(l.app.selected, Some(native));
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.sessions[native].draft, "Native draft");
    assert_eq!(l.app.sessions[unrelated].draft, "Other provider draft");
    assert_eq!(l.app.sessions.len(), sessions);
    assert_no_new_work(&mut s);
}

#[test]
fn conversation_vm_uses_the_remembered_same_provider_thread() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    let id = "checkout-example";
    let older = l.app.new_session(Scope {
        project: native::project_key(id),
        provider: Provider::Codex,
    });
    l.app.sessions[older].draft = "Remembered thread".into();
    let other = l.app.new_session(Scope {
        project: "/root".into(),
        provider: Provider::Codex,
    });
    let newer = l.app.new_session(Scope {
        project: native::project_key(id),
        provider: Provider::Codex,
    });
    l.app.sessions[newer].draft = "Newest thread".into();
    l.app.select(older);
    l.app.select(other);
    l.app
        .remote
        .saved
        .checkouts
        .insert(id.into(), checkout("/root", saved_thread()));
    l.panels.screen = Screen::Conversation;

    vm(&mut s, id);
    let l = live(&s);
    assert_eq!(l.app.selected, Some(older));
    assert_eq!(l.app.sessions[older].draft, "Remembered thread");
    assert_eq!(l.app.sessions[newer].draft, "Newest thread");
    assert_no_new_work(&mut s);
}

#[test]
fn conversation_vm_keeps_a_native_thread_in_its_existing_split_pane() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    let id = "checkout-example";
    let native = l.app.new_session(Scope {
        project: native::project_key(id),
        provider: Provider::Codex,
    });
    l.app.sessions[native].draft = "Split native draft".into();
    let primary = l.app.new_session(Scope {
        project: "/root".into(),
        provider: Provider::Codex,
    });
    l.app.sessions[primary].draft = "Primary draft".into();
    l.app.select(primary);
    l.app
        .remote
        .saved
        .checkouts
        .insert(id.into(), checkout("/root", saved_thread()));
    l.panels.screen = Screen::Conversation;
    l.window_width.set(1280.0);
    l.sync_editors();
    crate::split::open_session(&mut s, native, crate::split::SplitOrientation::Vertical);

    vm(&mut s, id);
    let l = live(&s);
    assert_eq!(l.app.selected, Some(primary));
    assert_eq!(l.split.active, crate::split::ActivePane::Secondary);
    assert_eq!(
        l.split.visible_secondary(),
        Some(&crate::split::SecondaryPane::Session(native))
    );
    assert_eq!(l.app.sessions[primary].draft, "Primary draft");
    assert_eq!(l.app.sessions[native].draft, "Split native draft");
    assert_no_new_work(&mut s);
}

#[test]
fn conversation_vm_does_not_borrow_an_unrelated_providers_native_session() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    let id = "checkout-example";
    let unrelated = l.app.new_session(Scope {
        project: native::project_key(id),
        provider: Provider::Codex,
    });
    l.app.sessions[unrelated].scope.provider = Provider::OpenCode;
    l.app.sessions[unrelated].draft = "Other provider draft".into();
    let thread = saved_thread();
    l.app
        .remote
        .saved
        .checkouts
        .insert(id.into(), checkout("/root", thread.clone()));
    l.panels.screen = Screen::Conversation;
    let sessions = l.app.sessions.len();

    vm(&mut s, id);
    let l = live(&s);
    assert!(l.managed_thread());
    assert_eq!(l.app.remote.saved.selected.as_deref(), Some(id));
    assert_eq!(
        l.app.remote.saved.checkouts[id].thread, thread,
        "the saved Codex Boat thread stays the conversation"
    );
    assert_eq!(l.app.sessions.len(), sessions);
    assert_eq!(
        l.app.sessions[unrelated].draft, "Other provider draft",
        "an unrelated provider session is not resumed or replaced"
    );
    assert_no_new_work(&mut s);
}
