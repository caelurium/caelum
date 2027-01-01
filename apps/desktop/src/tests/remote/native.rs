use super::*;
use crate::live::{live, live_mut};
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn runner_session_and_next_draft_use_the_remote_opencode_lane() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
    advance(&mut rt, 0.2);
    click(&mut rt, "open-runner-lead");
    let i = live(&rt.state).app.selected.unwrap();
    rt.update(|s, _| live_mut(s).app.sessions[i].remote_id = Some("ses_example".into()));
    click(&mut rt, "new-session");
    let app = &live(&rt.state).app;
    let next = app.selected.unwrap();
    assert_ne!(i, next);
    assert_eq!(app.sessions[next].scope, app.sessions[i].scope);
    assert_eq!(
        app.sessions[next].scope.project,
        "boat://checkout/checkout-example/opencode"
    );
    assert_eq!(app.sessions[next].scope.provider, Provider::OpenCode);
}

#[test]
fn selecting_ready_opencode_vm_opens_opencode_session_directly() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
    advance(&mut rt, 0.2);
    rt.update(|s, _| crate::remote::select(s, "checkout-example"));
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, crate::panels::Screen::Conversation);
    let slot = l.app.selected.expect("opencode session opened");
    assert_eq!(
        l.app.sessions[slot].scope.project,
        "boat://checkout/checkout-example/opencode"
    );
    assert_eq!(l.app.sessions[slot].scope.provider, Provider::OpenCode);
}

#[test]
fn save_as_default_on_a_vm_keeps_its_model_effort_and_favorites_off_the_laptop_and_other_vms() {
    use caelum_core::application::{CodexPermissions, Options};
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.2);
    let slot = live(&rt.state).app.selected.unwrap();
    let scope = live(&rt.state).app.sessions[slot].scope.clone();
    let options = Options {
        model: Some("on-vm".into()),
        effort: Some("high".into()),
        ..Default::default()
    };
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let mut second = app.remote.saved.checkouts["checkout-example"].clone();
        if let caelum_core::remote::Phase::Ready { machine, .. } = &mut second.phase {
            machine.key.id = "vm-two".into();
        }
        app.remote
            .saved
            .checkouts
            .insert("other-checkout".into(), second);
        app.choices.insert(
            scope.clone(),
            serde_json::from_value(serde_json::json!({
                "models": [{"id": "on-vm", "name": "VM model", "efforts": []}],
                "agents": []
            }))
            .unwrap(),
        );
        app.sessions[slot].options = options.clone();
        app.sessions[slot].options.permissions = Some(CodexPermissions::FullAccess);
        app.options_changed(slot);
        app.toggle_favorite_model(&scope, "on-vm");
        app.set_focus_model(&scope, Some("vm-mini".into()));
    });
    let preferences = live(&rt.state).app.preferences.clone();
    click(&mut rt, "model-trigger");
    click(&mut rt, "save-provider-defaults");
    assert!(rt.find("provider-defaults-saved").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    click(&mut rt, "new-session");
    let app = &mut live_mut(&mut rt.state).app;
    let fresh = app.selected.unwrap();
    assert_ne!(fresh, slot);
    assert_eq!(app.sessions[fresh].options, options);
    assert_eq!(app.preferences.providers, preferences.providers);
    assert_eq!(
        app.preferences.default_provider,
        preferences.default_provider
    );
    let other = app
        .open_vm_session(
            "other-checkout",
            caelum_core::remote::native::SessionIntent::New,
        )
        .unwrap();
    assert_eq!(app.sessions[other].options, Options::default());
    assert!(app.favorite_models(&app.sessions[other].scope).is_none());
    assert_eq!(app.favorite_models(&scope).unwrap(), ["on-vm"]);
    assert_eq!(app.focus_model(&app.sessions[fresh].scope), Some("vm-mini"));
    assert!(app.focus_model(&app.sessions[other].scope).is_none());
    assert!(app.preferences.focus_models.is_empty());
    assert!(app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::Send(..) | Command::Start(..) | Command::Enqueue(..)
    )));
}

#[test]
fn first_send_keeps_its_vm_and_options_when_the_user_switches_back_to_a_boat_chat() {
    use caelum_core::application::{SessionKey, Summary};
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| {
        live_mut(s)
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap()
            .thread
            .provider = caelum_core::remote::VmProvider::Codex;
    });
    click(&mut rt, "new-session");
    let i = live(&rt.state).app.selected.unwrap();
    rt.update(|s, _| live_mut(s).app.set_effort(i, Some("high".into())));
    fill(
        &mut rt,
        &format!("live-draft-{i}"),
        "First explicit message",
    );
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| !matches!(
                c,
                Command::Start(..) | Command::Send(..) | Command::Remote(Operation::Prompt(..))
            ))
    );
    click(&mut rt, "send");
    let commands = live_mut(&mut rt.state).app.commands();
    let [(start, Command::Start(scope, options))] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert_eq!(scope.project, "boat://checkout/checkout-example");
    assert_eq!(scope.provider, Provider::Codex);
    assert_eq!(options.effort.as_deref(), Some("high"));
    let key = SessionKey {
        scope: scope.clone(),
        id: "ses_vm_first".into(),
    };
    let prior = "vm-session-checkout-example/checkout-example";
    reveal(&mut rt, prior);
    click(&mut rt, prior);
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            *start,
            Ok(Reply::Session(Summary {
                key: key.clone(),
                title: "Native session".into(),
                updated_at: None,
                working: false,
                parent_id: None,
                options: options.clone(),
            })),
        ))
    });
    let l = live_mut(&mut rt.state);
    assert!(l.managed_thread());
    assert_eq!(l.app.sessions[i].key(), Some(key.clone()));
    let sends = l
        .app
        .commands()
        .into_iter()
        .filter(|(_, c)| {
            matches!(
                c,
                Command::Send(..) | Command::Start(..) | Command::Remote(Operation::Prompt(..))
            )
        })
        .collect::<Vec<_>>();
    assert!(
        matches!(sends.as_slice(), [(_, Command::Send(k,text,opts, ..))] if k==&key && text=="First explicit message" && opts==options)
    );
}

#[test]
fn going_offline_preserves_the_editor_and_recovery_only_reads_the_native_session() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.1);
    let i = live(&rt.state).app.selected.unwrap();
    let key = live(&rt.state).app.sessions[i].key().unwrap();
    assert_eq!(key.scope.project, "boat://checkout/checkout-example");
    fill(
        &mut rt,
        &format!("live-draft-{i}"),
        "keep this offline draft",
    );
    rt.update(|s, _| {
        let l = live_mut(s);
        let events = l.app.native_connection_lost(&key.scope.project);
        l.apply_events(events);
        let id = "checkout-example";
        l.native.fixture(
            id,
            l.app.remote.saved.checkouts[id].native_target().unwrap(),
            true,
        );
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "send");
    assert!(rt.find("native-workspace-reconnect").is_some());
    click(&mut rt, &format!("live-draft-{i}"));
    super::key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.1);
    assert_eq!(live(&rt.state).drafts[i].text, "keep this offline draft");
    let app = &mut live_mut(&mut rt.state).app;
    app.native_connected(&key.scope.project);
    let requests = app.commands();
    assert!(
        requests
            .iter()
            .any(|(_, c)| matches!(c,Command::Resume(k) if k==&key))
    );
    assert!(!requests.iter().any(|(_, c)| matches!(
        c,
        Command::Send(..) | Command::Start(..) | Command::Enqueue(..) | Command::Remote(_)
    )));
    assert_eq!(app.sessions[i].key().as_ref(), Some(&key));
}

#[test]
fn saved_opencode_vm_draft_opens_a_separate_codex_session_without_submitting() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "native-connected");
        let l = live_mut(s);
        let i = l.app.selected.unwrap();
        l.app.sessions[i].scope.provider = Provider::OpenCode;
        l.app.sessions[i].remote_id = Some("ses_old".into());
        l.app.sessions[i].options.model = Some("earlier/model".into());
    });
    advance(&mut rt, 0.2);
    let i = live(&rt.state).app.selected.unwrap();
    let old = live(&rt.state).app.sessions[i].key();
    fill(&mut rt, &format!("live-draft-{i}"), "/stats");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).drafts[i].text, "/stats");
    assert!(live(&rt.state).panels.overlay().is_none());
    click(&mut rt, "native-new-codex");
    let l = live_mut(&mut rt.state);
    let fresh = l.app.selected.unwrap();
    assert_ne!(fresh, i);
    assert_eq!(l.app.sessions[i].key(), old);
    assert_eq!(
        l.app.sessions[i].options.model.as_deref(),
        Some("earlier/model")
    );
    assert_eq!(l.drafts[i].text, "/stats");
    assert_eq!(l.app.sessions[fresh].scope.provider, Provider::Codex);
    assert!(l.drafts[fresh].text.is_empty() && l.app.sessions[fresh].key().is_none());
    assert!(!l.app.commands().iter().any(|(_, c)| matches!(
        c,
        Command::Start(..)
            | Command::Send(..)
            | Command::Enqueue(..)
            | Command::Task(caelum_core::application::Task::Stats { .. })
    )));
}

#[test]
fn active_native_turns_renew_each_vm_at_its_saved_lifetime() {
    use caelum_core::remote::{Lifetime, Operation, Phase};

    let mut rt = design_runtime("", (800., 620.));
    let deadline = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 30;
    rt.update(|s, _| {
        crate::remote::scene(s, "native-connected");
        let l = live_mut(s);
        l.fixture = false;
        let checkout = l
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        checkout.lifetime = Lifetime::EightHours;
        let Phase::Ready { machine, .. } = &mut checkout.phase else {
            panic!()
        };
        machine.auto_stop_unix = Some(deadline);
        let mut idle = checkout.clone();
        let Phase::Ready { machine, .. } = &mut idle.phase else {
            panic!()
        };
        machine.key.id = "idle-vm".into();
        machine.auto_stop_unix = Some(deadline);
        idle.lifetime = Lifetime::Day;
        l.app
            .remote
            .saved
            .checkouts
            .insert("idle-checkout".into(), idle);
        let session = l.app.selected.unwrap();
        l.app.sessions[session].conversation.set_working(true);
    });
    advance(&mut rt, 0.2);

    let commands = live_mut(&mut rt.state).app.commands();
    assert!(commands.iter().any(|(_, command)| matches!(
        command,
        Command::Remote(Operation::Lifetime(machine, Lifetime::EightHours))
            if machine.id == "vm-example"
    )));
    assert!(commands.iter().any(|(_, command)| matches!(
        command,
        Command::Remote(Operation::Prepare(target, _, None))
            if target.machine.id == "idle-vm"
    )));
}

#[test]
fn remote_provider_settings_use_the_selected_vm_without_mutating_laptop_defaults() {
    use caelum_core::application::{CodexPermissions, Scope};
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-model-draft"));
    advance(&mut rt, 0.2);
    choose_workspace_action(&mut rt, "Settings…");
    click(&mut rt, "settings-providers");
    let preferences = live(&rt.state).app.preferences.clone();
    assert!(rt.find("settings-provider-codex").is_some());
    assert!(rt.find("default-provider-trigger").is_none());
    assert_eq!(
        element(&rt, "settings-provider-location").text.as_deref(),
        Some("Remote (VM) · dev-01 · /home/user/project")
    );
    let scope = Scope {
        project: caelum_core::remote::native::project_key("checkout-example"),
        provider: Provider::Codex,
    };
    for preset in [CodexPermissions::AutoReview, CodexPermissions::FullAccess] {
        click(&mut rt, "Default remote permissions-trigger");
        let key = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting && e.role == "option" && e.label.as_deref() == Some(preset.label())
            })
            .unwrap()
            .key
            .unwrap();
        click(&mut rt, &key);
        assert_eq!(
            live(&rt.state)
                .app
                .provider_options(&scope)
                .and_then(|o| o.permissions),
            Some(preset)
        );
    }
    click(&mut rt, "settings-provider-codex");
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.preferences, preferences);
    assert!(
        app.commands()
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(Operation::Prompt(..))))
    );
}

#[test]
fn vm_codex_permissions_picker_updates_session_defaults_and_commands() {
    use caelum_core::application::CodexPermissions;
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.2);
    let slot = live(&rt.state).app.selected.unwrap();
    click(&mut rt, "composer-add");
    assert!(rt.find("permissions-trigger").is_some());
    assert!(rt.find("session-vm-permissions").is_none());

    click(&mut rt, "permissions-trigger");
    click(&mut rt, "permission-full-access");
    assert!(rt.find("session-vm-permissions").is_some());
    assert_eq!(
        live(&rt.state).app.sessions[slot].options.permissions,
        Some(CodexPermissions::FullAccess)
    );
    assert_eq!(
        live(&rt.state)
            .app
            .provider_options(&live(&rt.state).app.sessions[slot].scope)
            .and_then(|o| o.permissions),
        Some(CodexPermissions::FullAccess)
    );

    click(&mut rt, "new-session");
    let fresh = live(&rt.state).app.selected.unwrap();
    assert_ne!(fresh, slot);
    assert_eq!(
        live(&rt.state).app.sessions[fresh].options.permissions,
        Some(CodexPermissions::FullAccess)
    );

    fill(
        &mut rt,
        &format!("live-draft-{fresh}"),
        "Run build without asking",
    );
    let _ = live_mut(&mut rt.state).app.commands();
    click(&mut rt, "send");
    let commands = live_mut(&mut rt.state).app.commands();
    let [(_, Command::Start(_, options))] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert_eq!(options.permissions, Some(CodexPermissions::FullAccess));
}

#[test]
fn vm_codex_auto_approve_button_approves_current_and_subsequent_turn_requests() {
    use caelum_core::application::{CodexPermissions, Event};
    use caelum_protocol::{ApprovalDecision, ApprovalPrompt};

    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.2);
    let slot = live(&rt.state).app.selected.unwrap();
    let project = live(&rt.state).app.sessions[slot].scope.project.clone();
    let session_id = live(&rt.state).app.sessions[slot]
        .remote_id
        .clone()
        .expect("connected native VM session has remote_id");

    let first = ApprovalPrompt {
        provider: "codex".into(),
        project_path: project.clone(),
        session_id: Some(session_id.clone()),
        request_id: "vm-req-1".into(),
        attempt: "vm-attempt-1".into(),
        summary: "Codex requests approval to run a command".into(),
        description: "Command: cargo build".into(),
        repeatable: None,
        supports_allow_always: false,
    };
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let _ = app.commands();
        app.apply(Event::Approvals(vec![first.clone()]));
    });
    advance(&mut rt, 0.2);

    assert!(rt.find("auto-approve-vm-vm-req-1").is_some());
    assert!(rt.find("allow-similar-vm-req-1").is_none());

    click(&mut rt, "auto-approve-vm-vm-req-1");
    advance(&mut rt, 0.2);

    assert_eq!(
        live(&rt.state).app.sessions[slot].options.permissions,
        Some(CodexPermissions::AutoWorkspace)
    );
    assert!(rt.find("session-vm-permissions").is_some());
    let commands = live_mut(&mut rt.state).app.commands();
    assert!(
        commands.iter().any(|(_, c)| matches!(
            c,
            Command::Approve(p, ApprovalDecision::AllowOnce) if p.request_id == "vm-req-1"
        )),
        "expected immediate approval for pending VM request, got {commands:?}"
    );

    let second = ApprovalPrompt {
        request_id: "vm-req-2".into(),
        attempt: "vm-attempt-2".into(),
        description: "Command: rm -rf target/tmp".into(),
        ..first
    };
    rt.update(|s, _| {
        live_mut(s)
            .app
            .apply(Event::Approvals(vec![second.clone()]));
    });
    let commands = live_mut(&mut rt.state).app.commands();
    assert!(
        commands.iter().any(|(_, c)| matches!(
            c,
            Command::Approve(p, ApprovalDecision::AllowOnce) if p.request_id == "vm-req-2"
        )),
        "expected automatic approval for subsequent in-flight VM request, got {commands:?}"
    );

    click(&mut rt, "session-vm-permissions");
    advance(&mut rt, 0.1);
    assert!(rt.find("permission-full-access").is_some());
}
