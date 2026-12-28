use super::*;
use crate::application::commands::CodexCommand;

#[test]
fn compact_button_preserves_the_editor_and_slash_commands_never_become_user_messages() {
    let mut app = Workspace::default();
    let sc = scope(Provider::Codex, "/project");
    let i = app.new_session(sc.clone());
    app.refresh_choices_for(sc.clone());
    let commands = app.commands();
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Commands(owner) if owner == &sc)));
    assert!(!app.supports_compaction(i));
    assert!(!app.send(i, "/compact".into()));
    assert!(!app.send(i, "/review".into()));
    assert!(app.commands().is_empty());

    app.sessions[i].remote_id = Some("thread".into());
    app.sessions[i].draft = "Unsent".into();
    app.attach(
        i,
        Attachment::new("notes".into(), "text".into(), None, false),
    );
    assert!(app.supports_compaction(i));
    assert!(!app.send(i, "/compact".into()));
    assert!(app.compact_session(i));
    assert!(!app.compact_session(i));
    let commands = app.commands();
    let [(id, Command::RunCodexCommand(key, CodexCommand::Compact))] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert_eq!(key.id, "thread");
    app.apply(Event::Completed(*id, Ok(Reply::Done)));
    assert_eq!(app.sessions[i].draft, "Unsent");
    assert_eq!(app.sessions[i].attachments.len(), 1);
    app.sessions[i].attachments.clear();
    assert!(!app.send(i, "/compact this".into()));
    app.sessions[i].conversation.set_working(true);
    assert!(!app.compact_session(i));
    assert!(!app.send(i, "/review".into()));
    app.sessions[i].conversation.set_working(false);
    assert!(app.commands().is_empty());

    for (prompt, expected) in [
        ("/compact", CodexCommand::Compact),
        (
            "/review check tests",
            CodexCommand::Review("check tests".into()),
        ),
    ] {
        app.sessions[i].draft = prompt.into();
        assert!(app.send(i, prompt.into()));
        assert!(app.sessions[i].draft.is_empty());
        let commands = app.commands();
        let [(id, Command::RunCodexCommand(_, command))] = commands.as_slice() else {
            panic!("{commands:?}")
        };
        assert_eq!(command, &expected);
        app.apply(Event::Completed(*id, Err("unavailable".into())));
        assert!(!app.sessions[i].commanding());
        assert_eq!(app.sessions[i].failed_prompt.as_deref(), Some(prompt));
        assert!(app.sessions[i].conversation.entries.is_empty());
    }
}

#[test]
fn model_defaults_reach_creation_and_queued_turns_keep_their_own_tier_and_skills() {
    let mut app = Workspace::default();
    let sc = scope(Provider::Codex, "/project");
    let i = app.new_session(sc.clone());
    app.refresh_choices_for(sc.clone());
    let (id, _) = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Choices(_)))
        .unwrap();
    let models = json!({"models":[{"id":"m","name":"M","efforts":[],
        "serviceTiers":[{"id":"priority","name":"Fast","description":"Faster"}],
        "defaultServiceTier":"priority"}],"defaultModel":"m","agents":[]});
    app.apply(Event::Completed(
        id,
        Ok(Reply::Choices(serde_json::from_value(models).unwrap())),
    ));
    assert!(app.send(i, "go".into()));
    let (id, Command::Start(_, options)) = app.commands().pop().unwrap() else {
        panic!()
    };
    assert_eq!(options.service_tier.as_deref(), Some("priority"));
    app.sessions[i].options.service_tier = Some("default".into());
    app.set_permissions(i, CodexPermissions::AutoReview);
    let mut created = summary(sc.clone(), "thread");
    created.options = options;
    app.apply(Event::Completed(id, Ok(Reply::Session(created))));
    let (_, Command::Send(_, _, first, ..)) = app.commands().pop().unwrap() else {
        panic!()
    };
    assert_eq!(first.service_tier.as_deref(), Some("priority"));
    app.skills.insert(
        sc,
        Ok(vec![crate::opencode::Skill {
            id: "ship".into(),
            name: "Ship".into(),
            description: String::new(),
        }]),
    );
    assert!(app.send(i, "$ship $HOME $ship".into()));
    let snapshot = app.snapshot();
    let saved = &snapshot.sessions[i];
    assert_eq!(saved.options.service_tier.as_deref(), Some("default"));
    assert_eq!(
        saved.options.permissions,
        Some(CodexPermissions::AutoReview)
    );
    assert_eq!(saved.queue[0].options, saved.options);
    assert_eq!(saved.queue[0].skills, ["ship"]);
    let saved_options = serde_json::to_value(&saved.options).unwrap();
    assert_eq!(
        serde_json::from_value::<Options>(saved_options).unwrap(),
        saved.options
    );
    assert_eq!(
        serde_json::from_value::<Options>(json!({})).unwrap(),
        Options::default()
    );
}

#[test]
fn saved_speed_is_resolved_against_the_checkout_model_before_starting() {
    let sc = scope(Provider::Codex, "/project");
    let mut app = Workspace::default();
    app.choices.insert(
        sc.clone(),
        serde_json::from_value(json!({
            "models":[
                {"id":"m","name":"M","efforts":[],"serviceTiers":[{"id":"priority","name":"Fast"}]},
                {"id":"standard","name":"Standard","efforts":[]}
            ],
            "defaultModel":"m", "agents":[]
        }))
        .unwrap(),
    );
    for (model, tier, expected) in [
        ("m", "fast", Some("priority")),
        ("m", "default", Some("default")),
        ("standard", "priority", None),
    ] {
        app.edit_provider_options(&sc, |o| {
            o.model = Some(model.into());
            o.service_tier = Some(tier.into());
        });
        let index = app.new_session(sc.clone());
        assert!(app.send(index, "go".into()));
        let (_, Command::Start(_, options)) = app.commands().pop().unwrap() else {
            panic!()
        };
        assert_eq!(options.service_tier.as_deref(), expected);
    }
}

#[test]
fn resume_restores_the_tier_and_reviewer_without_overwriting_pending_edits() {
    for edited in [false, true] {
        let mut app = Workspace::default();
        let mut session = summary(scope(Provider::Codex, "/project"), "saved");
        session.options.permissions = Some(CodexPermissions::AutoReview);
        session.options.service_tier = Some("priority".into());
        let i = app.new_session(session.key.scope.clone());
        app.sessions[i].remote_id = Some(session.key.id.clone());
        app.refresh(i);
        let (id, Command::Resume(_)) = app.commands().pop().unwrap() else {
            panic!()
        };
        if edited {
            app.set_permissions(i, CodexPermissions::Ask);
            app.sessions[i].options.service_tier = Some("default".into());
        }
        let expected = if edited {
            app.sessions[i].options.clone()
        } else {
            session.options.clone()
        };
        app.apply(Event::Completed(id, Ok(Reply::Session(session))));
        let (id, Command::History(..)) = app.commands().pop().unwrap() else {
            panic!()
        };
        app.apply(Event::Completed(id, Ok(page(vec![], false))));
        assert_eq!(app.sessions[i].options, expected);
    }
}

#[test]
fn resume_after_switching_models_or_sandboxing_extra_projects_keeps_local_choices() {
    let mut app = Workspace::default();
    let mut remote = summary(scope(Provider::Codex, "/project"), "saved");
    remote.options.model = Some("old".into());
    remote.options.service_tier = Some("priority".into());
    remote.options.permissions = Some(CodexPermissions::AutoWorkspace);
    let i = app.new_session(remote.key.scope.clone());
    app.sessions[i].remote_id = Some(remote.key.id.clone());
    app.sessions[i].options.model = Some("new".into());
    app.sessions[i].projects = Some(vec![]);
    app.refresh(i);
    let (request, Command::Resume(_)) = app.commands().pop().unwrap() else {
        panic!()
    };
    app.options_changed(i);
    app.apply(Event::Completed(request, Ok(Reply::Session(remote))));
    let options = &app.sessions[i].options;
    assert_eq!(options.model.as_deref(), Some("new"));
    assert!(options.service_tier.is_none());
    assert!(options.permissions.is_none());
}
