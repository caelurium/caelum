use super::*;

#[test]
fn the_execution_target_names_the_machine_and_leaves_room_for_the_model() {
    let mut rt = design_runtime("thread-tabs", (1280., 1000.));
    for width in [1512., 1280., 800.] {
        rt.set_viewport((width, 620.), 1.);
        advance(&mut rt, 0.5);
        let target = element(&rt, "composer-target");
        let elements = rt.elements();
        let labels: Vec<_> = elements
            .iter()
            .filter(|e| !e.exiting && e.path.starts_with(&target.path))
            .filter_map(|e| e.text.as_deref())
            .collect();
        assert_eq!(labels, ["Local"]);
        assert!(target.help.unwrap().contains("caelum · work/session-4"));
        assert!(rt.find("agent-trigger").is_none());
        for label in ["Local", "GPT-6.3 Astra Fast", "· Maximum"] {
            assert!(
                elements.iter().any(|e| !e.exiting
                    && e.text.as_deref() == Some(label)
                    && !e.text_cut
                    && e.visible[2] >= e.rect[2] - 1.),
                "{label} at {width}"
            );
        }
        if width > 800. {
            let usage = element(&rt, "context-usage");
            assert_eq!(usage.label.as_deref(), Some("Context 25%"));
            assert!((target.rect[1] - usage.rect[1]).abs() < 1.);
            assert!(usage.rect[0] - (target.rect[0] + target.rect[2]) >= 32.);
        }
    }
}

#[test]
fn narrow_composer_wraps_all_options_and_keeps_queue_and_stop_reachable() {
    for (size, inspector) in [
        ((800.0, 620.0), false),
        ((800.0, 620.0), true),
        ((1280.0, 1000.0), false),
        ((1280.0, 1000.0), true),
    ] {
        let mut rt = design_runtime("composer-options", size);
        rt.update(|s, _| {
            s.live.as_mut().unwrap().composer.hex_available = true;
            s.inspector.set_open(inspector);
        });
        for working in [false, true] {
            rt.update(|s, _| {
                s.live.as_mut().unwrap().app.sessions[0]
                    .conversation
                    .set_working(working)
            });
            advance(&mut rt, 0.3);
            let send = element(&rt, "send");
            for name in [
                "composer-add",
                "voice-record",
                "agent-trigger",
                "model-trigger",
                "composer-target",
                "send",
            ] {
                let e = element(&rt, name);
                if name != "send" {
                    assert_eq!(e.fill.a, 0., "{name} at rest");
                    assert_eq!(e.radius, send.radius, "{name} should match Send");
                }
                assert!(e.rect[2] >= 32.0 && e.rect[3] >= 28.0, "{name}: {e:?}");
                assert!(
                    e.rect
                        .iter()
                        .zip(e.visible)
                        .all(|(a, b)| (*a - b).abs() < 1.0),
                    "{name} clipped: {e:?}"
                );
                assert!(e.rect[1] + e.rect[3] <= size.1, "{name} below window");
            }
            assert!(element(&rt, "composer-editor").visible[3] >= 46.0);
            assert!(rt.find("composer-projects").is_none());
            let composer = element(&rt, "message-composer");
            assert!(send.fill.a > 0.);
            assert_eq!(element(&rt, "composer-model-effort").fill.a, 0.);
            let usage = element(&rt, "context-usage");
            assert_eq!(usage.radius, send.radius);
            let corner_inset = composer.radius - send.radius;
            let (composer, send) = (composer.rect, send.rect);
            assert!(
                rt.find("composer-project").is_none()
                    && rt.find("composer-checkout").is_none()
                    && rt.find("composer-bottom-rail").is_none()
                    && rt.find("composer-branch").is_none()
            );
            let add = element(&rt, "composer-add").rect;
            let mic = element(&rt, "voice-record").rect;
            let agent = element(&rt, "agent-trigger").rect;
            for (left, right) in [(add, mic), (mic, agent)] {
                assert!((left[0] + left[2] - right[0]).abs() <= 5.);
                assert!((left[1] - right[1]).abs() <= 3.);
            }
            let target = element(&rt, "composer-target");
            assert!(target.path.contains("composer-controls"), "{target:?}");
            assert!(
                agent[0] + agent[2] <= target.rect[0] + 1.0,
                "target follows agent: {agent:?} vs {:?}",
                target.rect
            );
            assert!(
                target.rect[1] >= composer[1]
                    && target.rect[1] + target.rect[3] <= composer[1] + composer[3] + 1.0,
                "target belongs to the composer bar: {target:?}, composer={composer:?}"
            );
            assert_eq!(usage.fill.a, 0.);
            assert!(usage.path.contains("composer-controls"), "{usage:?}");
            assert!((usage.rect[3] - 28.).abs() <= 0.5);
            assert!(
                target.rect[0] + target.rect[2] <= usage.rect[0] + 1.
                    || target.rect[1] + target.rect[3] <= usage.rect[1] + 1.,
                "composer groups overlap: {:?} vs {:?}",
                target.rect,
                usage.rect
            );
            assert!(
                usage.rect[0] + usage.rect[2] <= send[0] + 1.0,
                "context ring sits before Send: {usage:?}, send={send:?}"
            );
            let model = element(&rt, "model-trigger").rect;
            let gap = model[0] - usage.rect[0] - usage.rect[2];
            assert!((2.0..=6.0).contains(&gap) && (model[1] - usage.rect[1]).abs() < 1.);
            assert!(rt.elements().iter().any(|e| !e.exiting
                && e.path.contains("model-trigger")
                && e.text.as_deref() == Some("· High")
                && !e.text_cut));
            for axis in [0, 1] {
                let inset = composer[axis] + composer[axis + 2] - send[axis] - send[axis + 2];
                assert!(
                    (inset - corner_inset).abs() < 0.5,
                    "Send/Stop inset: {inset}; size={size:?}, inspector={inspector}, working={working}"
                );
            }
            if working {
                assert_eq!(element(&rt, "stop").fill.a, 0.);
                assert!(element(&rt, "stop").visible[2] >= 32.0);
                assert_eq!(element(&rt, "send").label.as_deref(), Some("Queue message"));
            } else {
                assert_eq!(element(&rt, "send").label.as_deref(), Some("Send message"));
                assert!(rt.find("stop").is_none());
            }
            for (trigger, popup) in [
                ("model-trigger", "model-popover"),
                ("agent-trigger", "agent-popover"),
                ("composer-add", "composer-context-menu"),
                ("composer-target", "composer-context-menu"),
            ] {
                click(&mut rt, trigger);
                assert!(element(&rt, trigger).fill.a > 0., "{trigger} open");
                if trigger == "model-trigger" && working {
                    assert!(!element(&rt, "model-tab-codex").focusable);
                }
                if trigger == "agent-trigger" && working {
                    assert!(rt.find("agent-provider-codex").is_none());
                    assert!(element(&rt, "agent-choice-plan").focusable);
                }
                let menu = element(&rt, popup);
                assert!(
                    menu.rect
                        .iter()
                        .zip(menu.visible)
                        .all(|(a, b)| (*a - b).abs() < 1.0),
                    "{menu:?}"
                );
                key(&mut rt, Key::Escape, Mods::default());
                advance(&mut rt, 0.2);
                assert!(rt.find(popup).is_none());
            }
            assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].stopping());
        }
    }
}

#[test]
fn switching_in_a_conversation_keeps_the_mounted_transcript_and_draft() {
    use caelum_core::application::{Attachment, Provider};

    let mut rt = design_runtime("tool-output-long", (1280.0, 1000.0));
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0].remote_id = Some("original".into());
        s.live.as_mut().unwrap().app.attach(
            0,
            Attachment::new("notes.txt".into(), "Context".into(), None, false),
        );
    });
    fill(&mut rt, "live-draft-0", "Keep typing here");
    let tool = "tool-0-opencode-tool-run";
    let before = element(&rt, tool);
    assert_eq!(before.expanded, Some(true));
    let count = rt.state.live.as_ref().unwrap().app.sessions.len();
    click(&mut rt, "model-trigger");
    click(&mut rt, "model-tab-opencode");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .scope
            .provider,
        Provider::Codex
    );
    click(&mut rt, "option0");
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.app.selected, Some(0));
    assert_eq!(live.app.sessions.len(), count);
    assert_eq!(live.app.sessions[0].scope.provider, Provider::OpenCode);
    assert_eq!(live.app.sessions[0].attachments[0].content, "Context");
    assert_eq!(live.drafts[0].text, "Keep typing here");
    assert!(element(&rt, "live-draft-0").focused);
    let after = element(&rt, tool);
    assert_eq!(after.expanded, before.expanded);
    assert_eq!(after.key, before.key);
    assert_eq!(after.rect[0], before.rect[0]);
    assert_eq!(after.rect[2..], before.rect[2..]);
}

#[test]
fn provider_tabs_offer_installed_providers_and_allow_leaving_an_uninstalled_provider() {
    use caelum_core::application::Provider;

    let mut rt = design_runtime("composer-options", (1280.0, 1000.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[0].scope.provider = Provider::OpenCode;
        l.app
            .set_installed_providers(vec![Provider::OpenCode, Provider::Antigravity]);
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "model-trigger");
    assert!(rt.find("model-tab-codex").is_none());
    assert!(element(&rt, "model-tab-opencode").focusable);
    click(&mut rt, "model-tab-antigravity");
    click(&mut rt, "option0");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .scope
            .provider,
        Provider::Antigravity
    );

    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .app
            .set_installed_providers(vec![Provider::Antigravity]);
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "model-trigger");
    assert!(rt.find("model-tab-opencode").is_none());
    assert!(rt.find("model-tab-codex").is_none());
    key(&mut rt, Key::Escape, Mods::default());

    // Current provider is not installed, but OpenCode is -> allow switching away.
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .app
            .set_installed_providers(vec![Provider::OpenCode]);
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("agent-trigger").is_none());
    click(&mut rt, "model-trigger");
    assert!(element(&rt, "model-tab-antigravity").item_selected);
    click(&mut rt, "model-tab-opencode");
    click(&mut rt, "option0");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .scope
            .provider,
        Provider::OpenCode
    );
    assert!(rt.find("model-popover").is_none());
}

#[test]
fn composer_submission_matches_enter_and_stop_keeps_the_next_draft() {
    use caelum_core::application::{Attachment, Command, Provider};
    for provider in Provider::ALL {
        for working in [false, true] {
            for keyboard in [false, true] {
                for attachment_only in [false, true] {
                    let mut rt = live_runtime_size((800.0, 620.0));
                    rt.update(|s, _| {
                        let l = s.live.as_mut().unwrap();
                        let session = &mut l.app.sessions[0];
                        session.scope.provider = provider;
                        session.remote_id = Some("session".into());
                        session.conversation.set_working(working);
                        if attachment_only {
                            session.attachments.push(Attachment::new(
                                "src/main.rs".into(),
                                "fn main() {}".into(),
                                None,
                                false,
                            ));
                        }
                        l.app.commands();
                    });
                    fill(
                        &mut rt,
                        "live-draft-0",
                        if attachment_only {
                            ""
                        } else {
                            "Next message café"
                        },
                    );
                    assert!(element(&rt, "send").focusable);
                    assert_eq!(
                        element(&rt, "send").label.as_deref(),
                        Some(if working {
                            "Queue message"
                        } else {
                            "Send message"
                        })
                    );
                    if keyboard {
                        key(&mut rt, Key::Enter, Mods::default());
                    } else {
                        click(&mut rt, "send");
                    }
                    let l = rt.state.live.as_mut().unwrap();
                    let commands = l.app.commands();
                    let prompt = if working && provider != Provider::OpenCode {
                        assert_eq!(l.app.sessions[0].queue.len(), 1);
                        l.app.sessions[0].queue[0].text.clone()
                    } else {
                        commands
                            .iter()
                            .find_map(|(_, command)| match command {
                                Command::Enqueue(_, _, text, ..) if working => Some(text.clone()),
                                Command::Send(_, text, ..) if !working => Some(text.clone()),
                                _ => None,
                            })
                            .expect("the primary action must submit rather than cancel")
                    };
                    assert!(prompt.contains(if attachment_only {
                        "fn main() {}"
                    } else {
                        "Next message café"
                    }));
                    assert!(l.drafts[0].text.is_empty());
                    assert!(l.app.sessions[0].attachments.is_empty());
                    assert!(!l.app.sessions[0].stopping());
                    assert!(element(&rt, "live-draft-0").focused);
                    if working {
                        fill(&mut rt, "live-draft-0", "Keep this newer draft");
                        click(&mut rt, "stop");
                        let l = rt.state.live.as_mut().unwrap();
                        assert_eq!(l.drafts[0].text, "Keep this newer draft");
                        assert!(l.app.sessions[0].queue_paused());
                        assert!(
                            l.app
                                .commands()
                                .iter()
                                .any(|(_, c)| matches!(c, Command::Cancel(_)))
                        );
                        assert!(!element(&rt, "send").focusable);
                        assert!(!element(&rt, "stop").focusable);
                    }
                }
            }
        }
    }
}

#[test]
fn composer_queue_disclosure_preserves_ownership_and_restores_saved_options() {
    let mut rt = design_runtime("composer-queued", (800.0, 620.0));
    let draft = rt.state.live.as_ref().unwrap().drafts[0].text.clone();
    let options = rt.state.live.as_ref().unwrap().app.sessions[0].queue[0]
        .options
        .clone();
    assert_eq!(
        element(&rt, "toggle-queued-messages").label.as_deref(),
        Some("2 queued")
    );
    assert!(rt.find("queued-messages").is_none());
    let composer_before = element(&rt, "message-composer").rect;
    click(&mut rt, "toggle-queued-messages");
    assert_eq!(element(&rt, "toggle-queued-messages").expanded, Some(true));
    assert!(rt.find("queued-messages").is_some());
    assert!(
        element(&rt, "message-composer").rect[3] > composer_before[3],
        "expanded queue belongs to the composer"
    );
    assert!(
        !element(&rt, "edit-queued-0-0").focusable,
        "editing must not overwrite a newer draft"
    );
    click(&mut rt, "move-queued-0-1");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0].queue[0].text,
        "Check attachments and multiline drafts."
    );
    click(&mut rt, "pause-queued-messages");
    assert_eq!(
        element(&rt, "toggle-queued-messages").label.as_deref(),
        Some("2 queued · Paused")
    );
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(1));
    advance(&mut rt, 0.3);
    assert!(rt.find("toggle-queued-messages").is_none());
    assert!(rt.find("queued-messages").is_none());
    click(&mut rt, "live-session-0");
    assert_eq!(element(&rt, "toggle-queued-messages").expanded, Some(true));
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, draft);
    fill(&mut rt, "live-draft-0", "");
    click(&mut rt, "edit-queued-0-0");
    assert!(rt.find("queued-messages").is_none());
    assert!(element(&rt, "live-draft-0").focused);
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.drafts[0].text, "Check attachments and multiline drafts.");
    assert_eq!(l.app.sessions[0].options, options);
    assert_eq!(l.app.sessions[0].queue.len(), 1);
    click(&mut rt, "toggle-queued-messages");
    click(&mut rt, "remove-local-queued-0-0");
    assert!(rt.find("toggle-queued-messages").is_none());
    assert!(rt.find("queued-messages").is_none());
}

#[test]
fn scrolling_the_queue_keeps_its_toggle_and_keyboard_actions_in_view() {
    let mut rt = design_runtime("composer-inbox", (800., 620.));
    click(&mut rt, "toggle-queued-messages");
    rt.pointer_move(0., 0.);
    advance(&mut rt, 0.3);
    let toggle = element(&rt, "toggle-queued-messages");
    assert!(toggle.focused);
    let editor = element(&rt, "composer-editor").rect;
    assert!(element(&rt, "remove-queued-inbox-0").opacity < 0.01);
    let (x, y) = rt.find("composer-context-0").unwrap();
    rt.wheel(x, y, -500.);
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, "toggle-queued-messages").rect, toggle.rect);
    let last = element(&rt, "remove-queued-inbox-6");
    assert!(last.visible[3] >= last.rect[3] - 1.);

    rt.pointer_move(0., 0.);
    for i in 0..7 {
        key(&mut rt, Key::Tab, Mods::default());
        advance(&mut rt, 0.3);
        let action = element(&rt, &format!("remove-queued-inbox-{i}"));
        assert!(action.focused && action.opacity > 0.99, "{action:?}");
        assert!(
            action.rect[1] >= toggle.rect[1] + toggle.rect[3],
            "{action:?}"
        );
        assert!(action.rect[1] + action.rect[3] < editor[1], "{action:?}");
    }
    assert_eq!(element(&rt, "composer-editor").rect, editor);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "toggle-queued-messages").focused);
    assert!(rt.find("queued-messages").is_none());
    assert!(rt.state.live.as_ref().unwrap().app.sessions[0].working());
}

#[test]
fn composer_inbox_errors_stay_visible_when_collapsed_and_retry_the_same_message() {
    use caelum_core::application::{Command, Event, Provider, Reply};
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let session = &mut l.app.sessions[0];
        session.scope.provider = Provider::OpenCode;
        session.remote_id = Some("session".into());
        session.conversation.set_working(true);
        l.app.commands();
    });
    fill(&mut rt, "live-draft-0", "Keep this queued message");
    click(&mut rt, "send");
    assert_eq!(
        element(&rt, "toggle-queued-messages").label.as_deref(),
        Some("1 queued · Saving…")
    );
    let (request, id) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .into_iter()
        .find_map(|(request, command)| match command {
            Command::Enqueue(_, id, ..) => Some((request, id)),
            _ => None,
        })
        .unwrap();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().apply(Event::Completed(
            request,
            Err("Could not save the message".into()),
        ))
    });
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "toggle-queued-messages").label.as_deref(),
        Some("1 queued · Needs attention")
    );
    assert!(rt.find("queued-messages").is_none());
    click(&mut rt, "toggle-queued-messages");
    assert_eq!(element(&rt, "toggle-queued-messages").expanded, Some(true));
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(element(&rt, "toggle-queued-messages").expanded, Some(false));
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    assert_eq!(element(&rt, "toggle-queued-messages").expanded, Some(true));
    click(&mut rt, &format!("retry-queued-{id}"));
    let (retry, command) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Enqueue(..)))
        .unwrap();
    assert!(matches!(command, Command::Enqueue(_, current, ..) if current == id));
    assert!(!element(&rt, &format!("remove-queued-{id}")).focusable);
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .apply(Event::Completed(retry, Ok(Reply::Done)))
    });
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "toggle-queued-messages").label.as_deref(),
        Some("1 queued")
    );
    click(&mut rt, &format!("remove-queued-{id}"));
    let removal = |rt: &mut Runtime<Workspace>| {
        rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::RemoveQueued(_, current) if current == &id))
            .unwrap()
            .0
    };
    let request = removal(&mut rt);
    assert_eq!(
        element(&rt, "toggle-queued-messages").label.as_deref(),
        Some("1 queued · Removing…")
    );
    rt.update(|s, _| {
        s.live.as_mut().unwrap().apply(Event::Completed(
            request,
            Err("Could not remove the message".into()),
        ))
    });
    advance(&mut rt, 0.2);
    assert!(rt.find(&format!("remove-queued-{id}")).is_none());
    click(&mut rt, &format!("retry-queued-{id}"));
    let retry = removal(&mut rt);
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .apply(Event::Completed(retry, Ok(Reply::Done)))
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("toggle-queued-messages").is_none());
}

#[test]
fn composer_menus_use_provider_ids_restore_defaults_and_dismiss_on_session_change() {
    let mut rt = design_runtime("composer-options", (800.0, 620.0));
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        let scope = app.sessions[0].scope.clone();
        app.choices
            .get_mut(&scope)
            .unwrap()
            .agents
            .push(caelum_protocol::ProviderChoice {
                id: "custom-review".into(),
                name: "Review assistant".into(),
            });
    });
    advance(&mut rt, 0.2);
    let draft = rt.state.live.as_ref().unwrap().drafts[0].text.clone();
    click(&mut rt, "agent-trigger");
    assert_eq!(
        element(&rt, "agent-choice-custom-review").label.as_deref(),
        Some("Review assistant")
    );
    click(&mut rt, "agent-choice-custom-review");
    assert!(element(&rt, "live-draft-0").focused);
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .options
            .agent
            .as_deref(),
        Some("custom-review")
    );
    click(&mut rt, "model-trigger");
    click(&mut rt, "effort-stop-Low");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .options
            .effort
            .as_deref(),
        Some("Low")
    );
    click(&mut rt, "model-trigger");
    click(&mut rt, "effort-reset");
    click(&mut rt, "agent-trigger");
    click(&mut rt, "agent-default");
    let options = &rt.state.live.as_ref().unwrap().app.sessions[0].options;
    assert_eq!(options.effort.as_deref(), Some(""));
    assert!(options.agent.is_none());
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, draft);
    let other = rt.state.live.as_ref().unwrap().app.sessions[1]
        .options
        .clone();
    click(&mut rt, "agent-trigger");
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(1));
    advance(&mut rt, 0.3);
    assert!(rt.find("agent-popover").is_none());
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[1].options,
        other
    );
}

#[test]
fn composer_activity_is_visible_without_sidebar_and_settles_with_reduced_motion() {
    use caelum_core::application::{Command, Event, Reply};

    for reduced in [false, true] {
        let mut rt = live_runtime_size((800.0, 620.0));
        rt.set_system_reduced_motion(reduced);
        rt.update(|s, _| {
            s.live.as_mut().unwrap().app.sessions[0].remote_id = Some("thread".into());
        });
        fill(&mut rt, "live-draft-0", "Start working");
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert!(element(&rt, "session-activity").visible[3] > 15.0);
        rt.update(|s, _| {
            s.sidebar.set_open(false);
        });
        advance(&mut rt, 0.4);
        assert!(element(&rt, "session-activity").visible[3] >= 24.0);
        assert!(element(&rt, "stop").focusable);
        rt.update(|s, _| {
            let app = &mut s.live.as_mut().unwrap().app;
            let request = app
                .commands()
                .into_iter()
                .find(|(_, command)| matches!(command, Command::Send(..)))
                .unwrap()
                .0;
            app.apply(Event::Completed(request, Ok(Reply::Done)));
            app.sessions[0].conversation.settle();
        });
        advance(&mut rt, 0.4);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("session-activity"))
        );
    }
}

#[test]
fn composer_send_now_steers_without_adding_a_queue_row() {
    use caelum_core::application::{Command, Steering};
    let mut rt = design_runtime("composer-queued", (800.0, 620.0));
    rt.state.live.as_mut().unwrap().app.commands();
    assert_eq!(
        element(&rt, "send-now").help.as_deref(),
        Some("Steer current turn now")
    );
    fill(&mut rt, "live-draft-0", "");
    assert!(
        rt.find("send-now").is_none(),
        "Send now hides when the draft is empty"
    );
    fill(&mut rt, "live-draft-0", "Urgent follow-up");
    click(&mut rt, "send-now");
    assert_eq!(
        element(&rt, "toggle-queued-messages").label.as_deref(),
        Some("2 queued")
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("↳ Steering conversation"))
    );
    let l = rt.state.live.as_mut().unwrap();
    assert!(l.drafts[0].text.is_empty());
    let session = &l.app.sessions[0];
    assert!(session.working() && !session.stopping());
    assert!(session.inbox.items.is_empty());
    assert_eq!(
        session.conversation.entries.last().unwrap().text,
        "Urgent follow-up"
    );
    assert!(
        matches!(l.app.commands().as_slice(), [(_, Command::Steer(_, text, Steering::OpenCode { .. }))] if text == "Urgent follow-up")
    );
}

#[test]
fn local_queue_send_now_can_steer_past_an_inbox_without_replacing_the_editor() {
    use caelum_core::application::{Command, Steering};
    let mut rt = design_runtime("composer-queued", (800.0, 620.0));
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        let session = &mut app.sessions[0];
        session.inbox.snapshot(
            0,
            &[serde_json::json!({"id":"waiting","type":"user","payload":{"text":"Remote queue"}})],
        );
        app.commands();
    });
    advance(&mut rt, 0.2);
    let draft = rt.state.live.as_ref().unwrap().drafts[0].text.clone();
    click(&mut rt, "toggle-queued-messages");
    click(&mut rt, "pause-queued-messages");
    let action = element(&rt, "send-now-queued-0-1");
    assert!(action.focusable);
    assert_eq!(action.help.as_deref(), Some("Steer current turn now"));
    click(&mut rt, "send-now-queued-0-1");
    let l = rt.state.live.as_mut().unwrap();
    assert_eq!(l.drafts[0].text, draft);
    assert_eq!(l.app.sessions[0].queue.len(), 1);
    assert_eq!(
        l.app.sessions[0].queue[0].text,
        "Review keyboard focus and session switching."
    );
    assert_eq!(l.app.sessions[0].inbox.items.len(), 1);
    assert!(l.app.sessions[0].queue_paused() && !l.app.sessions[0].stopping());
    assert!(
        matches!(l.app.commands().as_slice(), [(_, Command::Steer(_, text, Steering::OpenCode { .. }))] if text == "Check attachments and multiline drafts.")
    );
}

#[test]
fn send_now_help_and_dispatch_follow_the_available_turn() {
    use caelum_core::application::{Command, Event, Provider, Reply, Steering};
    for (working, active, help) in [
        (false, false, "Send now ahead of queued messages"),
        (true, false, "Stop current turn and send now"),
        (true, true, "Steer current turn now"),
    ] {
        let mut rt = design_runtime("composer-queued", (800.0, 620.0));
        rt.update(|s, _| {
            let app = &mut s.live.as_mut().unwrap().app;
            let session = &mut app.sessions[0];
            session.scope.provider = Provider::Codex;
            session.remote_id = Some("thread".into());
            session.conversation.set_working(working);
            if active {
                session.conversation.apply(
                    Provider::Codex,
                    "turn/started",
                    &serde_json::json!({"turn":{"id":"active"}}),
                );
            }
            session.pause_queue();
            app.commands();
        });
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, "send-now").help.as_deref(), Some(help));
        click(&mut rt, "toggle-queued-messages");
        assert_eq!(
            element(&rt, "send-now-queued-0-0").help.as_deref(),
            Some(help)
        );
        fill(&mut rt, "live-draft-0", "Now");
        click(&mut rt, "send-now");
        let app = &mut rt.state.live.as_mut().unwrap().app;
        let mut commands = app.commands();
        if working && !active {
            let [(stop, Command::Cancel(_))] = commands.as_slice() else {
                panic!("{commands:?}")
            };
            app.apply(Event::Completed(*stop, Ok(Reply::Done)));
            commands = app.commands();
        }
        if active {
            assert!(
                matches!(commands.as_slice(), [(_, Command::Steer(_, text, Steering::Codex {expected_turn_id, ..}))] if text == "Now" && expected_turn_id == "active")
            );
        } else {
            assert!(
                matches!(commands.as_slice(), [(_, Command::Send(_, text, ..))] if text == "Now")
            );
        }
        assert_eq!(app.sessions[0].queue.len(), 2);
        assert!(app.sessions[0].working() && !app.sessions[0].stopping());
    }
}
