use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Command, Event, Provider, Reply, Task, TaskReply};
use serde_json::json;

#[test]
fn inline_output_scrolls_and_copies_without_moving_the_draft_or_replacing_an_inspector() {
    use crate::panels::{self, Screen};
    for (size, inspector) in [((800., 620.), None), ((1280., 900.), Some(Screen::Changes))] {
        let mut rt = design_runtime("shells", size);
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        rt.update(|s, _| {
            if let Some(screen) = inspector {
                panels::show(s, screen);
            }
            let draft = &mut live_mut(s).drafts[0];
            draft.replace_text("Continue drafting");
            draft.set_selection(2, 7);
        });
        advance(&mut rt, 0.4);
        let editor = element(&rt, "composer-editor").rect;
        let toggle = "toggle-shell-shell_fixture";
        assert_eq!(element(&rt, toggle).expanded, Some(false));
        click(&mut rt, toggle);
        advance(&mut rt, 0.4);
        assert_eq!(element(&rt, toggle).expanded, Some(true));
        let l = live(&rt.state);
        assert!(l.panels.route_id().is_none() && !l.app.conversation_hidden);
        assert_eq!(rt.state.inspector.is_open(), inspector.is_some());
        if let Some(screen) = inspector {
            assert_eq!(l.panels.inspector, screen);
            assert!(element(&rt, "inspector-pane").visible[2] > 0.);
        }
        assert_eq!(element(&rt, "composer-editor").rect, editor);
        let draft = &l.drafts[0];
        assert_eq!(draft.text, "Continue drafting");
        assert_eq!((draft.anchor, draft.focus), (2, 7));

        let output = element(&rt, "shell-output-shell_fixture");
        assert!(output.visible[3] >= 120. && output.rect[3] <= 140.);
        let text = "shell-text-shell_fixture";
        let start = element(&rt, text);
        assert!(
            start.rect[1] < output.rect[1] - 250.,
            "log starts at the tail"
        );
        let (x, y) = rt.find("shell-output-shell_fixture").unwrap();
        rt.wheel(x, y, 200.);
        advance(&mut rt, 0.3);
        let scrolled = element(&rt, text).rect[1];
        assert!(scrolled > start.rect[1] + 100.);
        key(&mut rt, Key::PageDown, Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, text).rect[1] < scrolled - 50.);
        assert_eq!(element(&rt, "composer-editor").rect, editor);
        click(&mut rt, "copy-shell-0-shell_fixture");
        assert_eq!(clipboard.text().unwrap().as_str(), start.text.unwrap());
        assert!(
            rt.state
                .copy_feedback
                .is_active("copy-shell-0-shell_fixture", rt.state.clock)
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert!(rt.find("shell-output-shell_fixture").is_none());
        assert!(element(&rt, toggle).focused);
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.3);
        assert!(element(&rt, "shell-output-shell_fixture").visible[3] >= 120.);
    }
}

#[test]
fn split_commands_with_the_same_id_keep_expansion_and_actions_with_their_session() {
    use crate::split::{self, ActivePane, SplitOrientation};
    let mut rt = design_runtime("shells", (1440.0, 900.0));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[1].scope = l.app.sessions[0].scope.clone();
        l.app.sessions[1].remote_id = Some("ses_other".into());
        l.app.sessions[1].shells = l.app.sessions[0].shells.clone();
        l.app.select(1);
        split::open_session(s, 0, SplitOrientation::Horizontal);
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "toggle-shell-shell_fixture");
    assert!(rt.find("shell-output-shell_fixture").is_some());
    rt.update(|s, _| split::focus_pane(s, ActivePane::Primary));
    advance(&mut rt, 0.4);
    assert!(rt.find("shell-output-shell_fixture").is_none());
    assert_eq!(
        element(&rt, "toggle-shell-shell_fixture").expanded,
        Some(false)
    );
    rt.update(|s, _| split::focus_pane(s, ActivePane::Secondary));
    advance(&mut rt, 0.4);
    assert!(rt.find("shell-output-shell_fixture").is_some());
    click(&mut rt, "stop-shell-shell_fixture");
    let commands = live_mut(&mut rt.state).app.commands();
    let stopped: Vec<_> = commands
        .iter()
        .filter_map(|(_, command)| match command {
            Command::Task(Task::Shell {
                session,
                stop: true,
                ..
            }) => Some(session.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(stopped, ["ses_fixture"], "{commands:?}");
    click(&mut rt, "toggle-shell-shell_fixture");
    let l = live_mut(&mut rt.state);
    assert!(!l.app.commands().iter().any(|(_, c)| matches!(
        c,
        Command::Task(Task::Shell { stop: true, .. }) | Command::Cancel(_)
    )));
    assert!(!l.app.sessions[0].shells.is_empty());
    assert!(!l.app.sessions[1].shells.is_empty());
}

#[test]
fn refreshing_an_inline_command_keeps_its_latest_tail_until_final_output_arrives() {
    let mut rt = design_runtime("shells", (800., 620.));
    click(&mut rt, "toggle-shell-shell_fixture");
    for output in ["Initial output", "Latest café output"] {
        rt.update(|s, _| {
            let l = live_mut(s);
            let request = l
                .app
                .commands()
                .into_iter()
                .find_map(|(id, c)| match c {
                    Command::Task(Task::Shell {
                        session,
                        id: shell,
                        stop: false,
                        ..
                    }) if session == "ses_fixture" && shell == "shell_fixture" => Some(id),
                    _ => None,
                })
                .expect("refresh reads this command");
            l.apply(Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::Shell(output.into()))),
            ));
        });
        advance(&mut rt, 0.3);
        assert_eq!(
            element(&rt, "shell-text-shell_fixture").text.as_deref(),
            Some(output)
        );
        if output == "Initial output" {
            click(&mut rt, "refresh-shell-shell_fixture");
        }
    }
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].shells.clear();
        l.app
            .services
            .checkouts
            .get_mut("/projects/caelum")
            .unwrap()
            .shell_output
            .clear();
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "shell-text-shell_fixture").text.as_deref(),
        Some("Latest café output")
    );
    assert!(rt.find("stop-shell-shell_fixture").is_none());
    assert!(rt.find("refresh-shell-shell_fixture").is_none());
}

#[test]
fn expired_shell_retires_its_controls_and_keeps_output_until_the_real_result() {
    for stop in [false, true] {
        let mut rt = design_runtime("shells", (800., 620.));
        click(&mut rt, "toggle-shell-shell_fixture");
        advance(&mut rt, 0.3);
        let tail = element(&rt, "shell-text-shell_fixture").text.unwrap();
        if stop {
            click(&mut rt, "stop-shell-shell_fixture");
        }
        rt.update(|s, _| {
            let l = live_mut(s);
            let pending = l.app.commands();
            let request = pending
                .iter()
                .find(|(_, c)| {
                    matches!(c,
                        Command::Task(Task::Shell {stop: stopping, ..}) if *stopping == stop
                    )
                })
                .unwrap()
                .0;
            l.apply(Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::ShellEnded(
                    caelum_core::opencode::ShellEnd::Released,
                    String::new(),
                ))),
            ));
            for (id, command) in pending {
                if id != request && matches!(command, Command::Task(Task::Shell { .. })) {
                    l.apply(Event::Completed(id, Err("stale HTTP 404".into())));
                }
            }
            crate::shells::refresh(l, 0);
            crate::shells::poll_lists(l);
            assert!(
                !l.app.commands().iter().any(|(_, c)| matches!(
                    c,
                    Command::Task(Task::Shell { .. }) | Command::Shells(_)
                ))
            );
        });
        advance(&mut rt, 0.3);
        assert_eq!(element(&rt, "shell-text-shell_fixture").text, Some(tail));
        assert!(rt.find("stop-shell-shell_fixture").is_none());
        assert!(rt.find("refresh-shell-shell_fixture").is_none());
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Exit unknown"))
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref().is_some_and(|s| s.contains("404")))
        );
        rt.update(|s, _| {
            live_mut(s).apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
                project_path: "/projects/caelum".into(), event_type: "session.synthetic".into(),
                id: Some("evt_real_result".into()), created: Some(2000), location: None,
                data: json!({
                    "sessionID":"ses_fixture", "description":"cargo test --workspace",
                    "metadata":{"source":"shell", "shellID":"shell_fixture", "jobID":"job_test", "state":"completed", "exit":101},
                    "text":"<background-result kind=\"shell\" id=\"job_test\" state=\"completed\" command=\"cargo test --workspace\">\nBuild failed\n</background-result>"
                }),
            }));
        });
        advance(&mut rt, 0.3);
        assert_eq!(
            element(&rt, "shell-text-shell_fixture").text.as_deref(),
            Some("Build failed")
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Failed"))
        );
        assert!(rt.find("stop-shell-shell_fixture").is_none());
    }
}

#[test]
fn shell_output_errors_pause_automatic_reads_but_allow_manual_retry_and_list_recovery() {
    let mut rt = design_runtime("shells", (800., 620.));
    click(&mut rt, "toggle-shell-shell_fixture");
    rt.update(|s, _| {
        let l = live_mut(s);
        let read = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Task(Task::Shell { .. })))
            .unwrap()
            .0;
        l.apply(Event::Completed(read, Err("Output unavailable".into())));
        crate::shells::refresh(l, 0);
        assert!(l.app.commands().is_empty());
    });
    advance(&mut rt, 0.3);
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Output unavailable"))
    );
    click(&mut rt, "refresh-shell-shell_fixture");
    rt.update(|s, _| {
        let l = live_mut(s);
        assert!(
            l.app
                .commands()
                .iter()
                .any(|(_, c)| matches!(c, Command::Task(Task::Shell { stop: false, .. })))
        );
        crate::shells::poll_lists(l);
        let list = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Shells(_)))
            .unwrap()
            .0;
        l.apply(Event::Completed(list, Ok(Reply::Shells(vec![]))));
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("stop-shell-shell_fixture").is_none());
    assert!(rt.find("refresh-shell-shell_fixture").is_none());
}

#[test]
fn background_completion_output_is_expandable_and_copyable_live_and_restored() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let output = "Build finished café\n2 tests passed\n";
    for restored in [false, true] {
        let mut rt = live_runtime_size((800.0, 620.0));
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        rt.update(|s, _| {
            let live = s.live.as_mut().unwrap();
            live.fixture = true;
            live.app.sessions[0].scope.provider = Provider::OpenCode;
            live.app.sessions[0].remote_id = Some("ses_build".into());
            let data = json!({
                "id": "msg_finished", "type": "synthetic", "sessionID": "ses_build",
                "time": {"created": 2000}, "description": "cargo test",
                "metadata": {"source": "shell", "shellID": "sh_build", "state": "completed", "exit": 0},
                "text": format!("<shell id=\"sh_build\" state=\"completed\" command=\"cargo test\">\n{output}\n</shell>")
            });
            if restored {
                live.app.sessions[0].conversation.history(Provider::OpenCode, &[data], false);
            } else {
                live.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
                    project_path: "/project".into(), event_type: "session.synthetic".into(),
                    id: Some("evt_finished".into()), created: Some(2000), data, location: None,
                }));
            }
        });
        advance(&mut rt, 0.4);
        let key = "tool-0-opencode-shell-sh_build";
        assert!(element(&rt, key).visible[3] > 0.0);
        click(&mut rt, key);
        advance(&mut rt, 0.3);
        assert_eq!(element(&rt, key).expanded, Some(true));
        assert!(rt.elements().iter().any(|e| {
            !e.exiting
                && e.visible[3] > 0.0
                && e.text
                    .as_deref()
                    .is_some_and(|text| text.contains("Build finished café"))
        }));
        assert!(!rt.elements().iter().any(|e| {
            !e.exiting
                && e.text
                    .as_deref()
                    .is_some_and(|text| text.contains("<shell") || text.contains("sh_build"))
        }));
        click(&mut rt, "tool-output-0-opencode-shell-sh_build-Output-copy");
        assert_eq!(clipboard.text().unwrap().as_str(), output);
    }
}

#[test]
fn an_open_output_reader_receives_final_output_after_navigation_and_cache_retirement() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    for synthetic in [false, true] {
        let mut rt = design_runtime("shells", (800.0, 620.0));
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        click(&mut rt, "toggle-shell-shell_fixture");
        rt.update(|s, _| {
            let live = s.live.as_mut().unwrap();
            live.app.select(1);
            let data = if synthetic {
                json!({
                    "sessionID": "ses_fixture", "description": "cargo test --workspace",
                    "metadata": {"source": "shell", "shellID": "shell_fixture", "state": "completed", "exit": 0},
                    "text": "<shell id=\"shell_fixture\" state=\"completed\" command=\"cargo test --workspace\">\nFinal café output\n</shell>"
                })
            } else {
                json!({"sessionID": "ses_fixture", "shell": {
                    "id": "shell_fixture", "command": "cargo test --workspace", "status": "exited", "exit": 0,
                    "time": {"started": 1000, "completed": 2000}
                }, "output": {"output": "Final café output"}})
            };
            live.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
                project_path: "/projects/caelum".into(),
                event_type: if synthetic { "session.synthetic" } else { "session.shell.ended" }.into(),
                id: Some("evt_finished".into()), created: Some(2000), data, location: None,
            }));
        });
        advance(&mut rt, 0.3);
        let live = rt.state.live.as_ref().unwrap();
        assert_eq!(live.app.selected, Some(1));
        assert!(live.app.sessions[0].shells.is_empty());
        assert!(
            live.app.services.checkouts["/projects/caelum"]
                .shell_output
                .is_empty()
        );
        assert!(rt.find("shell-output-shell_fixture").is_none());
        rt.update(|s, _| live_mut(s).app.select(0));
        advance(&mut rt, 0.4);
        let reader = element(&rt, "shell-output-shell_fixture");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.path.starts_with(&reader.path)
                    && e.visible[3] > 0.0
                    && e.text.as_deref() == Some("Final café output"))
        );
        click(&mut rt, "copy-shell-0-shell_fixture");
        assert_eq!(clipboard.text().unwrap().as_str(), "Final café output");
        click(&mut rt, "toggle-shell-shell_fixture");
        advance(&mut rt, 0.3);
        assert!(rt.find("background-shells").is_none());
        assert!(rt.find("tool-0-opencode-shell-shell_fixture").is_some());
    }
}
