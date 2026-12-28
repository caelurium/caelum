use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Provider, Scope};

#[test]
fn antigravity_modes_use_the_advertised_names_and_send_the_selected_id() {
    use caelum_core::application::Command;
    let mut rt = design_runtime("antigravity-composer", (800., 620.));
    click(&mut rt, "agent-trigger");
    assert_eq!(
        element(&rt, "agent-popover").label.as_deref(),
        Some("Choose mode")
    );
    for label in ["Default", "Accept edits", "Auto", "Plan"] {
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some(label) && !e.text_cut)
        );
    }
    click(&mut rt, "agent-choice-plan");
    assert_eq!(
        live(&rt.state).app.sessions[0].options.agent.as_deref(),
        Some("plan")
    );
    fill(&mut rt, "live-draft-0", "Inspect the router");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, command)| matches!(
        command, Command::Send(_, _, options, ..) if options.agent.as_deref() == Some("plan")
    )));
}

fn reasoning_catalogue(l: &mut crate::live::Live, project: &str, provider: Provider) {
    l.app.choices.insert(Scope { project: project.into(), provider }, serde_json::from_value(serde_json::json!({
        "models":[{"id":"sample/reasoner","name":"Sample reasoner","efforts":[
            {"id":"quick","name":"Quick"},{"id":"deep","name":"Deep"}],"defaultEffort":"quick"}],
        "agents":[{"id":"build","name":"Build"},{"id":"review","name":"Review changes"}], "defaultModel":"sample/reasoner"
    })).unwrap());
}

#[test]
fn model_and_effort_share_a_trigger_and_provider_levels_fit_in_the_picker() {
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    assert!(rt.find("agent-trigger").is_none());
    assert!(rt.find("effort-trigger").is_none());
    click(&mut rt, "model-trigger");
    assert!(element(&rt, "model-search").focused);
    let rail = element(&rt, "model-providers").rect;
    let list = element(&rt, "model-scroll").rect;
    let effort = element(&rt, "effort-content").rect;
    assert!(rail[0] >= 0. && rail[0] + rail[2] <= list[0]);
    assert!(list[0] + list[2] <= effort[0] && effort[0] + effort[2] <= 800.);
    let ids = ["low", "medium", "high", "xhigh", "max", "ultra", "personal"];
    for id in ids {
        let stop = element(&rt, &format!("effort-stop-{id}"));
        let label = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.path.starts_with(&stop.path) && e.text.is_some())
            .unwrap();
        assert!(
            !label.text_cut && label.visible[2] >= label.rect[2] - 1.,
            "{id}"
        );
        assert_eq!(stop.item_selected, id == "max");
    }
    click(&mut rt, "effort-stop-high");
    assert!(element(&rt, "live-draft-0").focused);
    assert_eq!(
        live(&rt.state).app.sessions[0].options.effort.as_deref(),
        Some("high")
    );
    click(&mut rt, "model-trigger");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.sessions[0].options.effort.as_deref(),
        Some("high")
    );
}

#[test]
fn codex_reasoning_sorts_known_efforts_and_keeps_custom_ids_in_provider_order() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let session = &mut app.sessions[0];
        assert_eq!(session.scope.provider, Provider::Codex);
        session.options.model = Some("reasoner".into());
        session.options.effort = Some("persistent".into());
        let efforts = [
            "super_deep-thought",
            "persistent",
            "max",
            "off",
            "ultra",
            "xhigh",
            "auto",
            "low",
        ]
        .map(|id| serde_json::json!({"id": id, "name": id}));
        app.choices.insert(
            session.scope.clone(),
            serde_json::from_value(serde_json::json!({
                "models": [{"id":"reasoner", "name":"Reasoner", "efforts": efforts}],
                "agents": []
            }))
            .unwrap(),
        );
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "model-trigger");
    let mut y = element(&rt, "effort-reset").rect[1];
    for (id, label) in [
        ("low", "Low"),
        ("xhigh", "Extra high"),
        ("max", "Maximum"),
        ("ultra", "Ultra"),
        ("persistent", "Persistent"),
        ("super_deep-thought", "Super Deep Thought"),
        ("off", "Off"),
        ("auto", "Auto"),
    ] {
        let stop = element(&rt, &format!("effort-stop-{id}"));
        assert_eq!(stop.label.as_deref(), Some(label));
        assert_eq!(stop.item_selected, id == "persistent");
        assert!(stop.rect[1] > y, "{id}");
        y = stop.rect[1];
    }
    reveal(&mut rt, "effort-stop-super_deep-thought");
    click(&mut rt, "effort-stop-super_deep-thought");
    assert_eq!(
        live(&rt.state).app.sessions[0].options.effort.as_deref(),
        Some("super_deep-thought")
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("· Super Deep Thought"))
    );
}

#[test]
fn streaming_locks_other_providers_but_keeps_current_reasoning_available() {
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    rt.update(|s, _| live_mut(s).app.sessions[0].remote_id = Some("stream".into()));
    click(&mut rt, "model-trigger");
    assert!(element(&rt, "model-tab-codex").focusable);
    rt.update(|s, tx| {
        let l = live_mut(s);
        let before = l.stream_snapshot();
        l.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: l.app.sessions[0].scope.project.clone(),
            event_type: "session.text.delta".into(),
            data: serde_json::json!({
                "sessionID": "stream", "assistantMessageID": "reply",
                "delta": "Another streamed line.\n".repeat(10)
            }),
            id: None,
            created: None,
            location: None,
        }));
        assert!(l.finish_stream_poll(&before, tx));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("stop").is_some());
    assert!(!element(&rt, "model-tab-codex").focusable);
    assert!(element(&rt, "model-tab-opencode").focusable);
    click(&mut rt, "effort-stop-xhigh");
    assert_eq!(
        live(&rt.state).app.sessions[0].options.effort.as_deref(),
        Some("xhigh")
    );
    assert_eq!(rt.scroll_at_bottom("live-transcript-0"), Some(true));
    rt.update(|s, _| live_mut(s).app.sessions[0].conversation.set_working(false));
    click(&mut rt, "model-trigger");
    assert!(element(&rt, "model-tab-codex").focusable);
}

#[test]
fn long_effort_lists_keep_provider_labels_and_keyboard_selection_visible() {
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let choices = app.choices.get_mut(&app.sessions[0].scope).unwrap();
        choices.models[0]
            .efforts
            .extend((1..=8).map(|i| caelum_protocol::ProviderChoice {
                id: format!("custom-{i}"),
                name: format!("Custom reasoning profile {i}"),
            }));
    });
    click(&mut rt, "model-trigger");
    key(&mut rt, Key::Right, Mods::default());
    assert!(element(&rt, "effort-stop-max").focused);
    key(&mut rt, Key::Down, Mods::default());
    assert!(element(&rt, "effort-stop-ultra").focused);
    key(&mut rt, Key::End, Mods::default());
    advance(&mut rt, 0.4);
    let last = element(&rt, "effort-stop-custom-8");
    assert!(
        last.focused && last.visible[3] >= last.rect[3] - 1.,
        "{last:?}"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Custom reasoning profile 8") && !e.text_cut)
    );
    key(&mut rt, Key::Up, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "live-draft-0").focused);
    assert_eq!(
        live(&rt.state).app.sessions[0].options.effort.as_deref(),
        Some("custom-7")
    );
    click(&mut rt, "model-trigger");
    key(&mut rt, Key::Right, Mods::default());
    advance(&mut rt, 0.3);
    let current = element(&rt, "effort-stop-custom-7");
    assert!(current.item_selected && current.focused && current.visible[3] >= 31.);
    key(&mut rt, Key::Home, Mods::default());
    advance(&mut rt, 0.3);
    let reset = element(&rt, "effort-reset");
    assert!(reset.focused && reset.visible[3] >= 31.);
    click(&mut rt, "effort-reset");
    assert_eq!(
        live(&rt.state).app.sessions[0].options.effort.as_deref(),
        Some("")
    );
}

#[test]
fn home_tabs_and_effort_keep_native_selection_and_undo() {
    let mut rt = design_runtime("home", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        let p = l.app.home.draft.project.clone().unwrap();
        reasoning_catalogue(l, &p, Provider::OpenCode);
    });
    fill(&mut rt, "home-draft", "A café idea");
    rt.update(|s, _| live_mut(s).home.editor.set_selection(2, 7));
    click(&mut rt, "home-model-trigger");
    key(
        &mut rt,
        Key::Right,
        Mods {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(live(&rt.state).app.home_provider(), Provider::Codex);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Sample reasoner") && !e.exiting)
    );
    key(&mut rt, Key::Escape, Mods::default());
    assert!(element(&rt, "home-draft").focused);
    assert!(rt.find("agent-trigger").is_none());
    click(&mut rt, "home-model-trigger");
    click(&mut rt, "model-tab-opencode");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).app.home_provider(), Provider::OpenCode);
    click(&mut rt, "agent-trigger");
    click(&mut rt, "agent-choice-review");
    assert_eq!(
        live(&rt.state).app.home_options().agent.as_deref(),
        Some("review")
    );
    assert!(live(&rt.state).app.sessions[0].options.agent.is_none());
    click(&mut rt, "home-model-trigger");
    click(&mut rt, "model-tab-opencode");
    fill(&mut rt, "model-search", "reasoner");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).app.home_provider(), Provider::OpenCode);
    click(&mut rt, "home-model-trigger");
    assert!(rt.find("effort-stop-deep").is_some());
    assert!(rt.find("effort-stop-medium").is_none());
    click(&mut rt, "effort-stop-deep");
    assert_eq!(
        live(&rt.state).app.home_options().effort.as_deref(),
        Some("deep")
    );
    let editor = &live(&rt.state).home.editor;
    assert_eq!((editor.anchor, editor.focus), (2, 7));
    assert!(element(&rt, "home-draft").focused);
    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(live(&rt.state).home.editor.text, "");
}

#[test]
fn a_secondary_pane_can_change_provider_and_effort_without_selecting_the_primary() {
    let mut rt = live_runtime_size((1280., 900.));
    rt.update(|s, _| {
        let l = live_mut(s);
        let project = l.app.sessions[1].scope.project.clone();
        reasoning_catalogue(l, &project, Provider::Antigravity);
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    let primary = live(&rt.state).app.sessions[0].options.clone();
    fill(&mut rt, "live-draft-1", "Secondary draft");
    click(&mut rt, "model-trigger");
    click(&mut rt, "model-tab-antigravity");
    fill(&mut rt, "model-search", "reasoner");
    click(&mut rt, "effort-stop-deep");
    advance(&mut rt, 0.3);
    assert!(element(&rt, "live-draft-1").focused);
    assert_eq!(
        live(&rt.state).app.sessions[1].options.model.as_deref(),
        Some("sample/reasoner")
    );
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.app.sessions[0].options, primary);
    assert_eq!(l.app.sessions[1].scope.provider, Provider::Antigravity);
    assert_eq!(l.app.sessions[1].options.effort.as_deref(), Some("deep"));
    assert_eq!(l.drafts[1].text, "Secondary draft");
    click(&mut rt, "agent-trigger");
    click(&mut rt, "agent-choice-review");
    assert!(element(&rt, "live-draft-1").focused);
    assert_eq!(
        live(&rt.state).app.sessions[1].options.agent.as_deref(),
        Some("review")
    );
    assert_eq!(live(&rt.state).app.sessions[0].options, primary);
    click(&mut rt, "agent-trigger");
    rt.update(|s, _| crate::split::focus_pane(s, crate::split::ActivePane::Primary));
    advance(&mut rt, 0.2);
    assert!(rt.find("agent-popover").is_none());
}

#[test]
fn a_new_worktree_opens_in_the_requesting_split_with_the_original_draft_parked() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    for leave in [false, true] {
        let mut rt = live_runtime_size((1280., 900.));
        rt.update(|s,_| {
            let l = live_mut(s);
            let project = l.app.sessions[1].scope.project.clone();
            l.app.services.checkouts.entry(project.clone()).or_default().worktrees = Some(serde_json::from_value(serde_json::json!({
                "project":{"name":"Project","path":project},"storageDirectory":"/worktrees","branches":["main","feature"],"defaultBase":"main","worktrees":[]
            })).unwrap());
            crate::split::open_session(s,1,crate::split::SplitOrientation::Vertical);
        });
        advance(&mut rt, 0.2);
        fill(&mut rt, "live-draft-1", "Parked with the old checkout");
        click(&mut rt, "composer-target");
        click(&mut rt, "checkout-new");
        fill(&mut rt, "worktree-branch", "work/example");
        key(&mut rt, Key::Enter, Mods::default());
        let req = live_mut(&mut rt.state)
            .app
            .commands()
            .into_iter()
            .find_map(|(r, c)| match c {
                Command::Task(Task::CreateWorktree { base, branch, .. })
                    if base == "main" && branch == "work/example" =>
                {
                    Some(r)
                }
                _ => None,
            })
            .unwrap();
        rt.update(|s,_| {
            if leave {crate::split::focus_pane(s,crate::split::ActivePane::Primary);}
            live_mut(s).apply(Event::Completed(req,Ok(Reply::Task(TaskReply::Worktree(serde_json::from_value(serde_json::json!({
                "path":"/worktrees/example","project":{"path":"/worktrees/example","name":"Example"},"branch":"work/example","main":false,"available":true
            })).unwrap())))));
        });
        let l = live(&rt.state);
        assert_eq!(l.app.selected, Some(0));
        assert_eq!(l.drafts[1].text, "Parked with the old checkout");
        let target = crate::split::composer_target(l).unwrap();
        if leave {
            assert_eq!(target, 0);
        } else {
            assert_eq!(l.app.sessions[target].scope.project, "/worktrees/example");
            assert!(l.panels.overlay().is_none());
        }
    }
}

#[test]
fn adding_a_template_keeps_the_existing_prompt_as_its_arguments() {
    use caelum_core::{
        application::{Command, Event, Reply, Task, TaskReply},
        templates::Template,
    };
    let mut rt = design_runtime("home", (800., 620.));
    fill(&mut rt, "home-draft", "the checkout");
    click(&mut rt, "composer-add");
    click(&mut rt, "composer-templates");
    rt.update(|s, _| {
        let l = live_mut(s);
        let req = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Task(Task::Templates { .. })))
            .unwrap()
            .0;
        let t = Template::parse("review".into(), "Review $ARGUMENTS".into()).unwrap();
        l.apply(Event::Completed(
            req,
            Ok(Reply::Task(TaskReply::Templates(vec![t]))),
        ));
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "template-review");
    assert_eq!(live(&rt.state).app.home.draft.text, "/review the checkout");
    assert!(element(&rt, "home-draft").focused);
    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(live(&rt.state).home.editor.text, "the checkout");
}

#[test]
fn a_late_orchestrator_registration_updates_the_open_agent_menu() {
    use caelum_core::application::{Command, Reply};
    use caelum_protocol::OpenCodeEvent;

    let mut rt = design_runtime("composer-options", (800., 620.));
    let l = live_mut(&mut rt.state);
    let scope = l.app.sessions[0].scope.clone();
    let catalogue = l.app.choices[&scope].clone();
    l.app
        .choices
        .get_mut(&scope)
        .unwrap()
        .agents
        .retain(|a| a.id != "orchestrator");
    let draft = l.drafts[0].text.clone();
    click(&mut rt, "agent-trigger");
    assert!(rt.find("agent-choice-orchestrator").is_none());
    rt.update(|s, _| {
        let l = live_mut(s);
        l.apply(Event::OpenCode(OpenCodeEvent {
            project_path: scope.project.clone(),
            event_type: "agent.updated".into(),
            data: serde_json::json!({}),
            id: None,
            created: None,
            location: None,
        }));
        let request = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, command)| {
                matches!(command, Command::Choices(owner) if owner == scope).then_some(id)
            })
            .unwrap();
        l.apply(Event::Completed(request, Ok(Reply::Choices(catalogue))));
    });
    advance(&mut rt, 0.3);
    let row = element(&rt, "agent-choice-orchestrator");
    assert_eq!(row.label.as_deref(), Some("Orchestrator"));
    assert!(row.visible[3] >= 31. && element(&rt, "agent-choice-build").item_selected);
    click(&mut rt, "agent-choice-orchestrator");
    let l = live(&rt.state);
    assert_eq!(
        l.app.sessions[0].options.agent.as_deref(),
        Some("orchestrator")
    );
    assert_eq!(l.drafts[0].text, draft);
    assert!(element(&rt, "live-draft-0").focused);
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Orchestrator"))
    );
}

#[test]
fn agent_popover_does_not_duplicate_provider_default_agent() {
    let mut rt = design_runtime("composer-options", (1280., 900.));
    rt.update(|s, _| {
        let l = live_mut(s);
        let scope = l.app.sessions[0].scope.clone();
        l.app.sessions[0].options.agent = None;
        l.app.choices.insert(
            scope,
            serde_json::from_value(serde_json::json!({
                "models": [],
                "agents": [
                    {"id": "default", "name": "Default"},
                    {"id": "auto", "name": "Auto"},
                    {"id": "plan", "name": "Plan"}
                ]
            }))
            .unwrap(),
        );
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "agent-trigger");
    assert!(rt.find("agent-default").is_none());
    assert!(rt.find("agent-choice-default").is_some());
    assert!(rt.find("agent-choice-auto").is_some());
    assert!(rt.find("agent-choice-plan").is_some());
}

#[test]
fn branch_popover_omits_prunable_unavailable_and_unopened_worktrees() {
    let mut rt = live_runtime_size((1280., 900.));
    let (project, prunable, unavailable, external) = (
        live(&rt.state).app.sessions[0].scope.project.clone(),
        "/worktrees/prunable",
        "/worktrees/missing",
        "/external/unopened",
    );
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "Prunable".into(),
            path: prunable.into(),
        });
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "Missing".into(),
            path: unavailable.into(),
        });
        l.app
            .services
            .checkouts
            .entry(project.clone())
            .or_default()
            .worktrees = Some(
            serde_json::from_value(serde_json::json!({
                "project": {"name": "Project", "path": project},
                "storageDirectory": "/worktrees",
                "branches": ["main", "feat/live"],
                "defaultBase": "main",
                "worktrees": [
                    {"path": project, "project": {"name": "Project", "path": project}, "branch": "main", "main": true, "available": true},
                    {"path": prunable, "project": {"name": "Prunable", "path": prunable}, "branch": "feat/prunable", "main": false, "prunable": "gitdir file points to non-existent location", "available": true},
                    {"path": unavailable, "project": {"name": "Missing", "path": unavailable}, "branch": "feat/missing", "main": false, "available": false},
                    {"path": external, "project": {"name": "External", "path": external}, "branch": "feat/external", "main": false, "available": true}
                ]
            }))
            .unwrap(),
        );
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "composer-target");
    assert!(rt.find(&format!("branch-checkout-{project}")).is_some());
    assert!(rt.find("branch-switch-feat/live").is_some());
    assert!(rt.find(&format!("branch-checkout-{prunable}")).is_none());
    assert!(rt.find(&format!("branch-checkout-{unavailable}")).is_none());
    assert!(rt.find(&format!("branch-checkout-{external}")).is_none());
}

#[test]
fn large_target_menu_searches_across_machines_and_worktrees_without_editing_the_draft() {
    use caelum_core::application::{Command, Task};
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-branches"));
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let index = l.app.selected.unwrap();
    let project = l.app.sessions[index].scope.project.clone();
    let original = l.drafts[index].text.clone();
    click(&mut rt, "composer-target");
    assert!(element(&rt, "composer-menu-search").focused);
    let field = element(&rt, "composer-menu-search").rect;
    let menu = element(&rt, "composer-context-menu").rect;
    assert!(menu[0] >= element(&rt, "main-pane").rect[0]);
    assert!(rt.find("branch-switch-work/session-110").is_none());
    key(&mut rt, Key::Up, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "branch-switch-fix/sidebar-scroll").visible[3] >= 31.);
    fill(&mut rt, "composer-menu-search", "DEV@BUILD");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("build-box") && e.visible[3] > 0.)
    );
    assert!(rt.find("checkout-new").is_none());
    fill(&mut rt, "composer-menu-search", "not-a-result");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(element(&rt, "composer-menu-search").focused);
    click(&mut rt, "composer-menu-search-clear");
    assert!(element(&rt, "composer-menu-search").focused);
    assert!(element(&rt, "target-local").visible[3] > 0.);
    fill(&mut rt, "composer-menu-search", "sidebar /srv");
    assert!(element(&rt, "branch-checkout-/srv/worktrees/sidebar-search").visible[3] > 0.);
    assert!(rt.find("branch-switch-fix/sidebar-focus").is_none());
    assert!((element(&rt, "composer-menu-search").rect[1] - field[1]).abs() < 1.);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, &format!("live-draft-{index}")).focused);
    click(&mut rt, "composer-target");
    assert!(rt.find("composer-menu-search-clear").is_none());
    fill(&mut rt, "composer-menu-search", "sidebar");
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    let l = live_mut(&mut rt.state);
    assert_eq!(l.drafts[index].text, original);
    assert_eq!(l.app.selected, Some(index));
    assert!(l.app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::SwitchBranch { project: owner, branch })
        if owner == &project && branch == "fix/sidebar-focus"
    )));
}

#[test]
fn target_selection_follows_the_branch_across_refreshes_and_skips_disabled_worktrees() {
    use caelum_core::application::{Command, Task};
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-branches"));
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let project = l.app.sessions[l.app.selected.unwrap()]
        .scope
        .project
        .clone();
    click(&mut rt, "composer-target");
    fill(&mut rt, "composer-menu-search", "sidebar");
    key(&mut rt, Key::Down, Mods::default());
    rt.update(|s, _| {
        let checkout = live_mut(s)
            .app
            .services
            .checkouts
            .get_mut(&project)
            .unwrap();
        let listing = checkout.worktrees.as_mut().unwrap();
        listing.branches.insert(0, "sidebar/before".into());
        listing.branches.retain(|name| name != "fix/sidebar-focus");
        listing.worktrees.push(serde_json::from_value(serde_json::json!({
            "path": "/external/sidebar", "project": {"name":"External","path":"/external/sidebar"},
            "branch":"sidebar/before", "main":false, "available":true
        })).unwrap());
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("branch-external-sidebar/before").is_some());
    key(&mut rt, Key::Enter, Mods::default());
    assert!(
        element(&rt, "composer-menu-search").focused,
        "a vanished choice must not switch to its neighbour"
    );
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Down, Mods::default());
    rt.update(|s, _| {
        let checkout = live_mut(s)
            .app
            .services
            .checkouts
            .get_mut(&project)
            .unwrap();
        checkout
            .worktrees
            .as_mut()
            .unwrap()
            .branches
            .insert(0, "sidebar/new".into());
    });
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c,
                Command::Task(Task::SwitchBranch { project: owner, branch })
                if owner == &project && branch == "fix/sidebar-scroll"
            ))
    );
}

#[test]
fn ssh_branch_choices_follow_git_when_discovery_still_points_at_the_previous_branch() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "ssh-worktree");
        let l = live_mut(s);
        let project = &l.app.sessions[l.app.selected.unwrap()].scope.project;
        l.app.services.checkouts.get_mut(project).unwrap().git =
            Some(caelum_protocol::GitRepositoryStatus {
                project_path: project.clone(),
                repository_root: Some("/srv/caelum".into()),
                branch: None,
                changes: vec![],
            });
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "composer-target");
    assert_eq!(
        element(&rt, "branch-current").label.as_deref(),
        Some("Detached HEAD")
    );
    assert!(rt.find("branch-checkout-/srv/caelum").is_none());
    assert!(rt.find("branch-switch-main").is_some());
    rt.update(|s, _| {
        let l = live_mut(s);
        let project = &l.app.sessions[l.app.selected.unwrap()].scope.project;
        l.app
            .services
            .checkouts
            .get_mut(project)
            .unwrap()
            .git
            .as_mut()
            .unwrap()
            .branch = Some("fix/navigation".into());
    });
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "branch-checkout-/srv/caelum").label.as_deref(),
        Some("fix/navigation")
    );
    assert!(rt.find("branch-switch-main").is_some());
}

#[test]
fn branch_popover_switches_branches_in_current_checkout_and_shows_errors() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    let mut rt = live_runtime_size((1280., 900.));
    let project = live(&rt.state).app.sessions[0].scope.project.clone();
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app
            .services
            .checkouts
            .entry(project.clone())
            .or_default()
            .worktrees = Some(
            serde_json::from_value(serde_json::json!({
                "project": {"name": "Project", "path": project},
                "storageDirectory": "/worktrees",
                "branches": ["main", "feat/switch-me"],
                "defaultBase": "main",
                "worktrees": [
                    {"path": project, "project": {"name": "Project", "path": project}, "branch": "main", "main": true, "available": true}
                ]
            }))
            .unwrap(),
        );
    });
    advance(&mut rt, 0.2);

    click(&mut rt, "composer-target");
    click(&mut rt, "branch-switch-feat/switch-me");
    let req = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(r, c)| match c {
            Command::Task(Task::SwitchBranch {
                project: target,
                branch,
            }) if target == project && branch == "feat/switch-me" => Some(r),
            _ => None,
        })
        .expect("dispatches Task::SwitchBranch");

    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            req,
            Err("Git could not switch branch: local changes would be overwritten".into()),
        ));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("composer-branch-error").is_some());
    advance(&mut rt, 4.5);
    assert!(rt.find("composer-branch-error").is_some());
    advance(&mut rt, 0.6);
    assert!(rt.find("composer-branch-error").is_none());

    click(&mut rt, "composer-target");
    click(&mut rt, "branch-switch-feat/switch-me");
    let req = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(r, c)| match c {
            Command::Task(Task::SwitchBranch {
                project: target,
                branch,
            }) if target == project && branch == "feat/switch-me" => Some(r),
            _ => None,
        })
        .expect("re-dispatches Task::SwitchBranch");

    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            req,
            Ok(Reply::Task(TaskReply::Git(
                caelum_protocol::GitRepositoryStatus {
                    project_path: project.clone(),
                    repository_root: Some(project.clone()),
                    branch: Some("feat/switch-me".into()),
                    changes: vec![],
                },
                vec![],
            ))),
        ));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("composer-branch-error").is_none());
    assert!(rt.find("composer-branch").is_none());
    click(&mut rt, "composer-target");
    let current = element(&rt, &format!("branch-checkout-{project}"));
    assert_eq!(current.label.as_deref(), Some("feat/switch-me"));
    assert!(current.item_selected);
    assert!(rt.find("branch-switch-feat/switch-me").is_none());
    assert!(rt.find("branch-switch-main").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(live_mut(&mut rt.state).app.commands().iter().any(
        |(_, c)| matches!(c, Command::Task(Task::Worktrees { project: p, .. }) if p == &project)
    ));
}
