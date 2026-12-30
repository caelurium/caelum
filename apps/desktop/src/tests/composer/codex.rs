use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{CodexPermissions, Command, Provider, commands::CodexCommand};

#[test]
fn fast_is_an_inline_model_option_and_saves_only_the_selected_models_tier() {
    for size in [(800., 620.), (1280., 900.)] {
        let mut rt = design_runtime("composer-codex", size);
        click(&mut rt, "model-trigger");
        let switch = element(&rt, "model-fast-mode");
        let save = element(&rt, "save-provider-defaults");
        assert!(switch.visible[2] >= switch.rect[2] - 1.);
        assert!(switch.rect[0] + switch.rect[2] <= save.rect[0]);
        click(&mut rt, "model-fast-mode");
        let app = &live(&rt.state).app;
        assert_eq!(
            app.sessions[0].options.service_tier.as_deref(),
            Some("priority")
        );
        assert_eq!(app.sessions[0].options.effort.as_deref(), Some("high"));
        assert!(app.sessions[1].options.service_tier.is_none());
        click(&mut rt, "save-provider-defaults");
        assert!(rt.find("provider-defaults-saved").is_some());
        let app = &live(&rt.state).app;
        assert_eq!(
            app.provider_options(&app.sessions[0].scope)
                .unwrap()
                .service_tier
                .as_deref(),
            Some("priority")
        );
        click(&mut rt, "model-fast-mode");
        assert_eq!(
            live(&rt.state).app.sessions[0]
                .options
                .service_tier
                .as_deref(),
            Some("default")
        );
        assert!(rt.find("save-provider-defaults").is_some());
        click(&mut rt, "model-fast-mode");
        click(&mut rt, "model-item-gpt-5.4-mini");
        advance(&mut rt, 0.2);
        assert!(
            live(&rt.state).app.sessions[0]
                .options
                .service_tier
                .is_none()
        );
        click(&mut rt, "model-trigger");
        assert!(rt.find("model-fast-mode").is_none());
    }
}

#[test]
fn home_can_override_a_fast_default_without_changing_existing_sessions() {
    let mut rt = design_runtime("home", (800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.home_set_provider(Provider::Codex);
        let scope = app.home_scope().unwrap();
        app.choices.insert(
            scope,
            serde_json::from_value(serde_json::json!({
                "models":[{"id":"fast-model","name":"Fast model","efforts":[],
                    "serviceTiers":[{"id":"fast","name":"Fast","description":"Increased usage"}],
                    "defaultServiceTier":"fast"}], "agents":[], "defaultModel":"fast-model"
            }))
            .unwrap(),
        );
    });
    click(&mut rt, "home-model-trigger");
    click(&mut rt, "model-fast-mode");
    assert_eq!(
        live(&rt.state).app.home_options().service_tier.as_deref(),
        Some("default")
    );
    key(&mut rt, Key::Escape, Mods::default());
    fill(&mut rt, "home-draft", "Plan");
    key(&mut rt, Key::Enter, Mods::default());
    let app = &mut live_mut(&mut rt.state).app;
    assert!(app.commands().iter().any(|(_, c)| matches!(c, Command::Start(scope, options)
        if scope.provider == Provider::Codex && options.service_tier.as_deref() == Some("default"))));
}

#[test]
fn guardian_uses_the_permission_menu_and_is_separate_from_auto_approval() {
    let mut rt = design_runtime("composer-codex", (800., 620.));
    click(&mut rt, "composer-add");
    click(&mut rt, "permissions-trigger");
    assert!(rt.find("permission-auto-workspace").is_some());
    click(&mut rt, "permission-auto-review");
    let app = &live(&rt.state).app;
    assert_eq!(
        app.sessions[0].options.permissions,
        Some(CodexPermissions::AutoReview)
    );
    assert_eq!(app.sessions[1].options.permissions, None);
}

#[test]
fn context_action_and_slash_completion_both_dispatch_native_compaction() {
    for slash in [false, true] {
        let mut rt = design_runtime("composer-codex", (800., 620.));
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            let session = &mut app.sessions[0];
            session.remote_id = Some("thread".into());
            session.conversation.apply(
                Provider::Codex,
                "thread/tokenUsage/updated",
                &serde_json::json!({
                    "tokenUsage":{"modelContextWindow":200000,"last":{"totalTokens":100000}}
                }),
            );
            app.provider_commands.insert(
                session.scope.clone(),
                vec![caelum_protocol::OpenCodeCommandInfo {
                    name: "compact".into(),
                    description: Some("Compact conversation context".into()),
                }],
            );
            app.commands();
        });
        if slash {
            fill(&mut rt, "live-draft-0", "/compac");
            rt.update(|s, _| {
                use caelum_core::application::{Reply, Task, TaskReply};
                let app = &mut live_mut(s).app;
                let (id, _) = app
                    .commands()
                    .into_iter()
                    .find(|(_, c)| matches!(c, Command::Task(Task::Templates { .. })))
                    .unwrap();
                app.apply(Event::Completed(
                    id,
                    Ok(Reply::Task(TaskReply::Templates(vec![]))),
                ));
            });
            assert_eq!(
                element(&rt, "completion-0").label.as_deref(),
                Some("/compact")
            );
            key(&mut rt, Key::Enter, Mods::default());
        } else {
            click(&mut rt, "context-usage");
            click(&mut rt, "context-action-compact");
        }
        let commands = live_mut(&mut rt.state).app.commands();
        assert!(commands.iter().any(|(_, c)| matches!(c, Command::RunCodexCommand(key, CodexCommand::Compact) if key.id == "thread")), "{commands:?}");
        assert!(!commands.iter().any(|(_, c)| matches!(c, Command::Send(..))));
    }
}

#[test]
fn native_model_description_lists_the_provider_once_alongside_the_brand() {
    let mut rt = design_runtime("composer-codex", (800., 620.));
    click(&mut rt, "model-trigger");
    assert!(rt.elements().iter().any(|e| {
        e.label.as_deref() == Some("GPT-6.3 Astra")
            && e.description.as_deref() == Some("Codex · OpenAI · Thinking")
    }));
}
