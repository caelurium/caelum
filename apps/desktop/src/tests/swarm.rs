use super::*;
use crate::{
    live::live,
    panels::Screen,
    swarm::{self, Scene},
};
use caelum_core::application::swarm::Phase;

#[test]
fn an_accepted_worker_can_be_handling_mail_while_its_assignment_stays_complete() {
    let mut rt = live_runtime_size((1150., 880.));
    rt.update(|s, _| swarm::scene(s, Scene::Messages));
    advance(&mut rt, 0.2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Handling follow-up"))
    );
    click(&mut rt, "swarm-metric-Running");
    assert!(rt.find("swarm-open-1").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Handling messages"))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("11 of 50 assignments complete"))
    );
    click(&mut rt, "swarm-metric-Done");
    assert!(rt.find("swarm-open-1").is_none());
    assert!(rt.find("swarm-open-5").is_some());
}

#[test]
fn missing_evidence_action_queues_visibly_behind_the_concurrency_limit() {
    let mut rt = live_runtime_size((1000., 760.));
    rt.update(|s,_| {
        swarm::scene(s,Scene::Board);
        let run = std::sync::Arc::make_mut(crate::live::live_mut(s).app.sessions[0].swarm.run.as_mut().unwrap());
        run.workers[1].task=Some(serde_json::from_value(serde_json::json!({"attempt":1,"acceptance":"Verify the default","prerequisites":[],"result":"Pending"})).unwrap());
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "swarm-retry-1");
    assert!(rt.find("swarm-retry-1").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Evidence request queued"))
    );
    assert_eq!(
        live(&rt.state).app.sessions[0]
            .swarm
            .run
            .as_ref()
            .unwrap()
            .workers[1]
            .report,
        "Found the legacy callers and documented their replacements."
    );
}

#[test]
fn shared_messages_link_threads_and_worker_transcripts_and_filter_by_direction() {
    let mut rt = live_runtime_size((1150.0, 880.0));
    rt.update(|s, _| swarm::scene(s, Scene::Messages));
    advance(&mut rt, 0.2);
    fill(&mut rt, "swarm-message-search", "explicit --PROFILE");
    assert!(rt.find("swarm-message-note-2").is_some());
    assert!(rt.find("swarm-message-note-3").is_none());
    click(&mut rt, "swarm-thread-2");
    assert!(rt.find("swarm-message-note-2").is_some());
    assert!(rt.find("swarm-message-note-3").is_some());
    assert!(rt.find("swarm-message-note-4").is_none());
    click(&mut rt, "swarm-message-worker-1");
    assert!(rt.find("swarm-inspect-back").is_some());
    click(&mut rt, "swarm-inspect-messages");
    assert!(rt.find("swarm-message-evidence-1-32-1").is_some());
    click(&mut rt, "swarm-messages-To");
    assert!(rt.find("swarm-message-note-2").is_some());
    assert!(rt.find("swarm-message-note-3").is_none());
    click(&mut rt, "swarm-messages-From");
    assert!(rt.find("swarm-message-note-3").is_some());
    assert!(rt.find("swarm-message-note-2").is_none());
    click(&mut rt, "swarm-messages-all");
    assert!(rt.find("swarm-message-handoff-0-33").is_some());
    assert_eq!(live(&rt.state).app.selected, Some(0));
}

#[test]
fn swarm_launcher_captures_count_role_model_and_goal_without_editing_the_lead() {
    let mut rt = live_runtime();
    rt.update(|s, _| swarm::scene(s, Scene::Launcher));
    advance(&mut rt, 0.2);
    fill(&mut rt, "swarm-count", "7");
    fill(&mut rt, "swarm-writers", "2");
    fill(&mut rt, "swarm-goal", "Audit all settings callers");
    let original = live(&rt.state).app.sessions[0].options.clone();
    click(&mut rt, "swarm-model-writers");
    fill(&mut rt, "model-search", "Swift");
    key(&mut rt, Key::Enter, Mods::default());
    click(&mut rt, "swarm-launch");
    let l = live(&rt.state);
    let run = l.app.sessions[0].swarm.run.as_ref().unwrap();
    assert_eq!((run.setup.workers, run.setup.writers), (7, 2));
    assert_eq!(run.setup.writer_model.id.as_deref(), Some("example/swift"));
    assert_eq!(run.goal, "Audit all settings callers");
    assert_eq!(run.phase, Phase::Planning);
    assert_eq!(l.app.sessions[0].options, original);
}

#[test]
fn swarm_worker_inspection_keeps_the_orchestrator_as_the_chat_recipient() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| swarm::scene(s, Scene::Board));
    advance(&mut rt, 0.2);
    click(&mut rt, "swarm-metric-Input");
    assert!(rt.find("swarm-open-1").is_none());
    assert!(rt.find("swarm-open-8").is_some());
    click(&mut rt, "swarm-open-0");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Swarm);
    assert_eq!(l.app.selected, Some(0));
    assert!(rt.find("question-composer").is_some());
    assert!(rt.find("live-draft-0").is_none());
    click(&mut rt, "swarm-inspect-next");
    fill(&mut rt, "live-draft-0", "Summarize the findings");
    click(&mut rt, "send");
    let sends = crate::live::live_mut(&mut rt.state).app.commands();
    assert!(sends.iter().any(|(_, cmd)| matches!(
        cmd,
        caelum_core::application::Command::Send(key, text, ..)
            if key.id == "ses_swarm_lead" && text.contains("<caelum-swarm-context>")
    )));
    assert!(!sends.iter().any(|(_,cmd)|matches!(cmd,caelum_core::application::Command::Send(key,..) if key.id!="ses_swarm_lead")));
    assert!(rt.find("orchestrator-transcript-0").is_some());
    click(&mut rt, "swarm-tab-Workers");
    assert_eq!(live(&rt.state).panels.screen, Screen::Swarm);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert!(rt.find("swarm-open-1").is_none());
    click(&mut rt, "swarm-tab-Activity");
    assert!(rt.find("swarm-activity").is_some());
}

#[test]
fn an_offline_swarm_can_be_stopped_and_removed_from_the_sidebar() {
    let mut rt = live_runtime();
    rt.update(|s, _| {
        swarm::scene(s, Scene::Board);
        let l = crate::live::live_mut(s);
        let runner = l.app.sessions[0].swarm.run.as_ref().unwrap().setup.pool[0]
            .project
            .clone();
        l.app.sessions[0].scope.project.clone_from(&runner);
        l.app.select(0);
        let events = l.app.native_connection_lost(&runner);
        l.apply_events(events);
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "swarm-stop");
    assert!(rt.find("swarm-stop").is_none());
    assert!(rt.find("swarm-reconnect").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    click(&mut rt, "session-actions-0");
    click(&mut rt, "delete-session");
    assert!(
        element(&rt, "delete-session-description")
            .text
            .as_deref()
            .unwrap()
            .contains("from this device")
    );
    click(&mut rt, "cancel-delete-session");
    assert!(!live(&rt.state).app.sessions[0].forgotten());
    close_session(&mut rt, 0);
    click(&mut rt, "confirm-delete-session");
    assert!(live(&rt.state).app.sessions[0].forgotten());
    assert_eq!(live(&rt.state).panels.screen, Screen::Home);
    assert!(rt.find("session-actions-0").is_none());
}

#[test]
fn stage_reports_arrive_as_chat_replies_and_scroll_clear_of_the_composer() {
    use caelum_core::application::swarm::Role;
    use std::sync::Arc;

    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| swarm::scene(s, Scene::Board));
    advance(&mut rt, 0.2);
    click(&mut rt, "swarm-tab-Orchestrator");
    fill(&mut rt, "live-draft-0", "Which change should land first?");
    let finish = |s: &mut Workspace, role, text| {
        let lead = &mut crate::live::live_mut(s).app.sessions[0];
        Arc::make_mut(lead.swarm.run.as_mut().unwrap()).finish_confirmation(
            role,
            text,
            &mut lead.conversation,
        );
    };
    rt.update(|s, _| {
        finish(
            s,
            Role::Explore,
            format!(
                "### Explorer findings\n\n{}\nVerify the migration last.",
                "- Update the **settings loader** before migrating callers.\n".repeat(75)
            ),
        )
    });
    advance(&mut rt, 0.3);
    let transcript = element(&rt, "orchestrator-transcript-0").rect;
    rt.wheel(transcript[0] + 40.0, transcript[1] + 25.0, -10000.0);
    advance(&mut rt, 0.3);
    let last = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.contains("response-md-0-swarm-example-brief")
                && e.text.as_deref() == Some("Verify the migration last.")
        })
        .unwrap();
    assert!(last.visible[3] >= last.rect[3] - 1.0);
    assert!(last.rect[1] + last.rect[3] <= element(&rt, "composer-overlay").rect[1]);
    assert_eq!(
        live(&rt.state).drafts[0].text,
        "Which change should land first?"
    );
    click(&mut rt, "send");
    rt.update(|s, _| finish(s, Role::Write, "Both checks passed.".into()));
    advance(&mut rt, 0.5);
    click(&mut rt, "bookmark-response-0-swarm-example-review");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    let review = element(&rt, "response-md-0-swarm-example-review");
    assert!(review.path.contains("live-transcript-0"));
    assert!(live(&rt.state).app.sessions[0].is_bookmarked("swarm-example-review"));
}

#[test]
fn bulk_model_selection_keeps_the_current_turn_and_unselected_workers_intact() {
    let mut rt = live_runtime();
    rt.update(|s, _| swarm::scene(s, Scene::Board));
    advance(&mut rt, 0.2);
    click(&mut rt, "swarm-select-0");
    click(&mut rt, "swarm-select-1");
    click(&mut rt, "swarm-model-selected");
    fill(&mut rt, "model-search", "Coder");
    key(&mut rt, Key::Enter, Mods::default());
    let l = live(&rt.state);
    for slot in [0, 1, 3] {
        let worker = &l.app.sessions[0].swarm.run.as_ref().unwrap().workers[slot];
        let child = &l.app.sessions[l.app.swarm_child(0, slot).unwrap()];
        assert_eq!(worker.model.id.as_deref(), Some("example/swift"));
        let next = if slot == 3 {
            "example/swift"
        } else {
            "example/coder"
        };
        assert_eq!(child.options.model.as_deref(), Some(next));
    }
    assert!(rt.find("swarm-roster").is_some());
}

#[test]
fn swarm_launcher_suggests_and_provisions_runner_vms_without_dead_end() {
    use caelum_core::remote::{Inventory, Picker, Source};
    let mut rt = live_runtime();
    rt.update(|s, _| {
        swarm::scene(s, Scene::Launcher);
        let l = crate::live::live_mut(s);
        l.app.remote.saved.checkouts.clear();
        l.app.remote.inventory = Some(Inventory {
            account: "acct".into(),
            machines: Vec::new(),
        });
        let project = l.app.swarm_runner_source(0).unwrap();
        l.app.remote.picker = Some(Picker::Ready(Source {
            account: "acct".into(),
            project,
            repository: "example/caelum".into(),
            base: "main".into(),
            published_tip: Some("a".repeat(40)),
            publish: None,
            environment: None,
        }));
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "swarm-count", "10");
    fill(&mut rt, "swarm-writers", "4");
    advance(&mut rt, 0.1);
    let suggestion = element(&rt, "swarm-vm-suggestion");
    assert!(
        suggestion
            .text
            .as_deref()
            .is_some_and(|t| t.contains("3 VMs")),
        "expected suggestion for 3 VMs, got {:?}",
        suggestion.text
    );
    click(&mut rt, "swarm-provision-runners");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Swarm);
    assert_eq!(l.app.provisioning_swarm_runners(0).len(), 3);
}

#[test]
fn swarm_orchestrator_composer_submits_on_enter_and_inspect_steps_between_workers() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| swarm::scene(s, Scene::Board));
    advance(&mut rt, 0.2);
    click(&mut rt, "swarm-open-0");
    click(&mut rt, "swarm-inspect-next");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("#02"))
    );
    fill(&mut rt, "live-draft-0", "Check the diff");
    key(&mut rt, Key::Enter, Mods::default());
    let sends = crate::live::live_mut(&mut rt.state).app.commands();
    assert!(sends.iter().any(|(_, cmd)| matches!(
        cmd,
        caelum_core::application::Command::Send(key, text, ..)
            if key.id == "ses_swarm_lead" && text.contains("<caelum-swarm-context>")
    )));
    assert!(rt.find("orchestrator-transcript-0").is_some());
    click(&mut rt, "swarm-tab-Workers");
    click(&mut rt, "swarm-open-0");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("#01"))
    );
    assert!(rt.find("question-composer").is_some());
}

#[test]
fn swarm_launcher_completes_boat_repository_discovery_without_clearing_picker() {
    use caelum_core::{
        application::{Command, Event, Reply},
        remote::{Inventory, Operation, Outcome, Picker, Source},
    };
    let mut rt = live_runtime();
    rt.update(|s, _| {
        swarm::scene(s, Scene::Launcher);
        let l = crate::live::live_mut(s);
        l.app.remote.saved.checkouts.clear();
        l.app.remote.inventory = Some(Inventory {
            account: "acct".into(),
            machines: Vec::new(),
        });
        let project = l.app.swarm_runner_source(0).unwrap();
        l.app.remote_picker(project);
    });
    advance(&mut rt, 0.1);
    let (request, project) = {
        let l = crate::live::live_mut(&mut rt.state);
        let project = l.app.swarm_runner_source(0).unwrap();
        let req = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, cmd)| {
                matches!(cmd, Command::Remote(Operation::Discover(_))).then_some(id)
            })
            .expect("expected remote discovery command");
        (req, project)
    };
    rt.update(|s, _| {
        crate::live::live_mut(s).apply(Event::Completed(
            request,
            Ok(Reply::Remote(Outcome::Source(Source {
                account: "acct".into(),
                project: project.clone(),
                repository: "example/caelum".into(),
                base: "main".into(),
                published_tip: Some("a".repeat(40)),
                publish: None,
                environment: None,
            }))),
        ));
    });
    advance(&mut rt, 0.1);
    assert!(matches!(
        live(&rt.state).app.remote.picker,
        Some(Picker::Ready(_))
    ));
    assert!(rt.find("swarm-provision-runners").is_some());
}

#[test]
fn swarm_can_be_launched_from_sidebar_even_from_a_codex_session() {
    let mut rt = live_runtime();
    advance(&mut rt, 0.2);
    assert_eq!(
        live(&rt.state).app.sessions[live(&rt.state).app.selected.unwrap()]
            .scope
            .provider,
        caelum_core::application::Provider::Codex
    );
    assert!(rt.find("open-swarm").is_none());
    click(&mut rt, "new-swarm");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Swarm);
    let selected = l.app.selected.unwrap();
    assert_eq!(
        l.app.sessions[selected].scope.provider,
        caelum_core::application::Provider::OpenCode
    );
    assert!(rt.find("swarm-goal").is_some());
}

#[test]
fn swarm_can_pause_resume_and_change_orchestrator_model() {
    let mut rt = live_runtime_size((900.0, 660.0));
    rt.update(|s, _| swarm::scene(s, Scene::Board));
    advance(&mut rt, 0.2);
    click(&mut rt, "swarm-pause");
    assert!(matches!(
        live(&rt.state).app.sessions[0]
            .swarm
            .run
            .as_ref()
            .unwrap()
            .phase,
        Phase::Paused { .. }
    ));
    click(&mut rt, "swarm-resume-control");
    assert!(matches!(
        live(&rt.state).app.sessions[0]
            .swarm
            .run
            .as_ref()
            .unwrap()
            .phase,
        Phase::Ready { .. }
    ));
    click(&mut rt, "swarm-board-concurrency-8");
    assert_eq!(
        live(&rt.state).app.sessions[0]
            .swarm
            .run
            .as_ref()
            .unwrap()
            .setup
            .concurrency,
        8
    );
    click(&mut rt, "swarm-model-orchestrator");
    fill(&mut rt, "model-search", "Coder");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.sessions[0].options.model.as_deref(),
        Some("example/coder")
    );
}
