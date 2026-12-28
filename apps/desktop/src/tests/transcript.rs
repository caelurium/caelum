use super::*;

mod bookkeeping;
mod catchup;
mod fold;
mod identity;
mod relocation;
mod scroll;

#[test]
fn completed_reply_repaints_inline_and_display_math_on_worker_wake() {
    use caelum_core::application::{Entry, EntryKind};
    use std::{
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    };

    let message = r"Euler: $e^{i\pi}+1=0$. Radius: \(\sqrt{a^2+b^2}\). Cost: $12.50 in $HOME.

$$a^2+b^2=c^2$$

\[x^2+y^2=1\]

\[
\int_0^1 x\,dx
\]

```math
\frac{1}{2}
```

```latex
\sum_{k=1}^n k
```";
    let mut rt = design_runtime("empty", (1280., 1000.));
    let (send, done) = mpsc::channel();
    let wake = Arc::new(move || {
        let _ = send.send(());
    });
    rt.update(|s, _| {
        spec().setup.unwrap()(s, wake);
        let reply = Entry::new("reply".into(), EntryKind::Assistant, message.into(), true);
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .push(reply);
    });
    rt.frame(1. / 60.);
    let deadline = Instant::now() + Duration::from_secs(15);
    let display = [
        "a^2+b^2=c^2",
        "x^2+y^2=1",
        r"\int_0^1 x\,dx",
        r"\frac{1}{2}",
        r"\sum_{k=1}^n k",
    ];
    let elements = loop {
        done.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("math worker should wake the workspace");
        advance(&mut rt, 0.3);
        let elements = rt.elements();
        if display.iter().all(|tex| {
            elements
                .iter()
                .any(|e| !e.exiting && e.role == "img" && e.label.as_deref() == Some(*tex))
        }) {
            break elements;
        }
    };
    assert!(
        !elements
            .iter()
            .any(|e| !e.exiting && e.label.as_deref() == Some("Copy code"))
    );
    // Inline images paint over the text; the accessible name still carries the source.
    let inline_text = message.lines().next();
    let [left, top, width, height] = elements
        .iter()
        .find(|e| !e.exiting && e.role == "text" && e.accessible_name.as_deref() == inline_text)
        .expect("original equations, price and shell variable")
        .rect;
    let inline = rt.instances.iter().filter(|i| {
        let [x, y, w, h] = i.rect;
        i.kind() == Some(rune::render::Kind::Image)
            && (left..left + width).contains(&(x + w / 2.))
            && (top..top + height).contains(&(y + h / 2.))
    });
    assert_eq!(inline.count(), 2);
}

#[test]
fn prompts_fit_their_content_align_with_the_composer_and_copy_original_markdown() {
    let mut rt = design_runtime("messages", (1280.0, 1000.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let [left, _, width, _] = element(&rt, "message-composer").rect;
    let short = element(&rt, "user-bubble-0-opencode-short");
    let formatted = "user-bubble-0-opencode-formatted";
    let prompt = element(&rt, formatted);
    let files = element(&rt, "user-bubble-0-opencode-attachment");
    assert!(short.rect[2] < width / 2. && short.rect[2] < prompt.rect[2]);
    for bubble in [&short, &prompt, &files] {
        let [x, _, w, _] = bubble.rect;
        assert!(x > left && (x + w - left - width).abs() < 1., "{bubble:?}");
    }
    let copy = "copy-user-0-opencode-formatted";
    let action = element(&rt, copy);
    assert!(action.opacity < 0.01);
    assert!(action.rect[0] >= left && action.rect[0] + action.rect[2] < prompt.rect[0]);
    let (x, y) = rt.find(formatted).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    assert!(element(&rt, copy).opacity > 0.99);
    click(&mut rt, copy);
    assert_eq!(element(&rt, formatted).rect, prompt.rect);
    assert!(clipboard.text().unwrap().contains("**session owner**"));
    assert!(clipboard.text().unwrap().contains("```rust"));

    rt.pointer_move(0., 0.);
    let other = "copy-user-0-opencode-short";
    rt.update(|_, tx| tx.focus(other, true));
    advance(&mut rt, 0.3);
    assert!(element(&rt, other).focused && element(&rt, other).opacity > 0.99);
    assert!(element(&rt, copy).opacity > 0.99, "copy acknowledgement");
    assert!(rt.find("copy-user-0-opencode-attachment").is_none());
    let image = element(&rt, "live-image-0-opencode-attachment-0");
    assert!(image.path.starts_with(&files.path) && image.visible[2] > 100.);
    let file = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("src/session.rs"))
        .expect("grouped file label");
    assert!(
        file.path.starts_with(&files.path) && file.visible[2] > 60.0,
        "{file:?}"
    );
}

#[test]
fn narrow_prompts_preserve_line_breaks_and_fit_long_tokens_and_attachments() {
    let mut rt = design_runtime("messages", (632., 900.));
    let [left, _, width, _] = element(&rt, "message-composer").rect;
    let files = element(&rt, "user-bubble-0-opencode-attachment");
    let path = element(&rt, "live-attachment-0-opencode-attachment-1");
    assert!(files.rect[0] >= left && files.rect[2] <= width);
    assert!(path.rect[0] > files.rect[0] && path.rect[0] + path.rect[2] < left + width);

    let lines = "First line\nSecond line";
    let token = "a1b2c3d4".repeat(16);
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0].conversation.history(
            caelum_core::application::Provider::OpenCode,
            &[serde_json::json!({"id":"wrap", "type":"user", "text":format!("{lines}\n\n{token}")})],
            false,
        );
    });
    advance(&mut rt, 0.5);
    let [x, _, w, _] = element(&rt, "user-bubble-0-opencode-wrap").rect;
    let copy = element(&rt, "copy-user-0-opencode-wrap").rect;
    assert!(copy[0] >= left && copy[0] + copy[2] < x && x + w <= left + width + 1.);
    for text in [lines, &token] {
        let block = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some(text))
            .unwrap();
        assert!(block.rect[3] > 32., "{block:?}");
        assert!(block.rect[0] > x && block.rect[0] + block.rect[2] < x + w);
    }
}

#[test]
fn a_short_screenshot_with_a_caption_fits_its_prompt() {
    let mut rt = design_runtime("empty", (800., 620.));
    rt.update(|s, _| {
        let pixels = rune::ClipboardImage::from_rgba(270, 20, &vec![255; 270 * 20 * 4]).unwrap();
        let image =
            caelum_core::application::Attachment::image("strip.png".into(), pixels.png()).unwrap();
        let session = &mut crate::live::live_mut(s).app.sessions[0];
        session.conversation.history(
            caelum_core::application::Provider::OpenCode,
            &[serde_json::json!({
                "id": "strip", "type": "user",
                "text": "The session name should have more room in this tab",
                "files": [{"mime": "image/png", "uri": image.content, "name": "strip.png"}]
            })],
            false,
        );
    });
    advance(&mut rt, 0.5);
    let bubble = element(&rt, "user-bubble-0-opencode-strip");
    let key = "live-image-0-opencode-strip-0";
    let thumb = element(&rt, key);
    let image = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&thumb.path) && e.label.as_deref() == Some("strip.png"))
        .unwrap();
    assert!(image.visible[2] >= 200. && image.visible[3] >= 18.);
    assert_eq!(image.rect, thumb.rect);
    let below = bubble.rect[1] + bubble.rect[3] - thumb.rect[1] - thumb.rect[3];
    assert!((0.0..24.0).contains(&below), "{below}");
    click(&mut rt, key);
    advance(&mut rt, 0.4);
    assert!(element(&rt, "image-canvas").visible[3] > 100.);
}

#[test]
fn an_image_sent_without_a_caption_is_visible_and_inspectable() {
    let mut rt = design_runtime("empty", (800., 620.));
    rt.update(|s, _| {
        let image = caelum_core::application::Attachment::image(
            "Caelum.png".into(),
            include_bytes!("../../assets/icon.png"),
        )
        .unwrap();
        crate::live::live_mut(s).app.attach(0, image);
    });
    advance(&mut rt, 0.3);
    click(&mut rt, "send");
    advance(&mut rt, 0.5);
    let image = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.path.contains("user-bubble-")
                && e.label.as_deref() == Some("Inspect Caelum.png")
        })
        .expect("sent thumbnail");
    assert!(
        image.visible[2] > 100. && image.visible[3] > 100.,
        "{image:?}"
    );
    click(&mut rt, image.key.as_deref().unwrap());
    advance(&mut rt, 0.4);
    assert!(element(&rt, "image-canvas").visible[3] > 100.);
}

#[test]
fn reminders_are_absent_from_transcript_copy_and_timeline_with_stable_jumps() {
    let app = spec();
    let mut state = crate::evaluation::design();
    let l = state.live.as_mut().unwrap();
    l.app.sessions[0].conversation = Default::default();
    let mut messages = vec![
        serde_json::json!({"id":"prompt","type":"user","text":"Visible café prompt"}),
        serde_json::json!({"id":"answer","type":"assistant","finish":"stop","content":[{"id":"text","type":"text","text":"Visible answer<system-reminder>internal secret</system-reminder>"}]}),
    ];
    messages.extend((0..30).map(|i| serde_json::json!({"id":format!("hidden-{i}"),"type":"synthetic","text":"<system-reminder>internal secret</system-reminder>"})));
    l.app.sessions[0].conversation.history(
        caelum_core::application::Provider::OpenCode,
        &messages,
        false,
    );
    let mut rt = Runtime::new(state, app.view, (800.0, 620.0), Env::new(true, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    advance(&mut rt, 0.5);
    assert!(!rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("internal secret"))
    }));
    assert!(element(&rt, "live-entry-0-opencode-prompt").visible[3] > 20.0);
    click(&mut rt, "copy-response-0-opencode-answer");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("Visible answer")
    );
    fill(&mut rt, "live-draft-0", "/timeline");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    fill(&mut rt, "timeline-search", "internal secret");
    assert!(!rt.elements().iter().any(|e| {
        !e.exiting
            && e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("timeline-opencode"))
    }));
    fill(&mut rt, "timeline-search", "café");
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .history(
                caelum_core::application::Provider::OpenCode,
                &[serde_json::json!({"id":"older","type":"user","text":"Earlier history"})],
                true,
            )
    });
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.5);
    assert!(rt.state.live.as_ref().unwrap().panels.overlay().is_none());
    assert!(element(&rt, "live-entry-0-opencode-prompt").visible[3] > 20.0);
}

#[test]
fn shimmer_keeps_ink_stationary_and_stops_for_reduced_motion_and_completion() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    for dark in [false, true] {
        for reduced in [false, true] {
            let mut rt = Runtime::new(
                true,
                |running: &bool, cx: &mut rune::Cx<bool>| {
                    let k = crate::theme::appearance(cx.system_dark(), "vercel", "theme");
                    rune::col()
                        .padding(12.0)
                        .gap(8.0)
                        .child(
                            if *running {
                                crate::ui::busy_text("Compacting context…", k.ty.small_medium, &k)
                            } else {
                                rune::text("Context compacted").font(k.ty.small_medium)
                            }
                            .key("label"),
                        )
                        .child(
                            if *running {
                                crate::ui::busy_icon(&crate::ui::CLOCK, 14.0, &k)
                            } else {
                                crate::ui::outcome(
                                    caelum_core::application::presentation::Outcome::Success,
                                    &k,
                                )
                            }
                            .key("icon"),
                        )
                },
                (400.0, 100.0),
                Env::new(dark, 2.0),
            );
            rt.set_system_reduced_motion(reduced);
            let mut positions = Vec::new();
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
                let elements = rt.elements();
                let labels: Vec<_> = elements
                    .iter()
                    .filter(|e| !e.exiting && e.text.as_deref() == Some("Compacting context…"))
                    .collect();
                assert_eq!(labels.len(), 2);
                assert!((labels[0].rect[0] - labels[1].rect[0]).abs() < 1.0);
                assert!((labels[0].rect[1] - labels[1].rect[1]).abs() < 1.0);
                positions.push(
                    elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some("shimmer-band"))
                        .unwrap()
                        .rect[0],
                );
            }
            if reduced {
                assert!((positions[10] - positions[59]).abs() < 0.1, "{positions:?}");
            } else {
                assert!(positions[59] - positions[10] > 20.0);
            }
            rt.update(|running, _| *running = false);
            for _ in 0..30 {
                rt.frame(1.0 / 60.0);
            }
            assert!(
                !rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some("shimmer-band"))
            );
        }
    }
}

#[test]
fn editing_sending_background_streaming_and_stopping_stay_session_scoped() {
    let mut rt = runtime((1280.0, 1000.0));
    let original = rt.state.active().draft.text.clone();
    click(&mut rt, "session-1");
    click(&mut rt, "draft-1");
    rt.paste("Review café ☁️");
    key(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    rt.paste("Keep the draft isolated.");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        rt.state.active().turns[0].prompt,
        "Review café ☁️\nKeep the draft isolated."
    );
    assert!(rt.state.active().working());
    assert!(rt.state.active().draft.text.is_empty());

    rt.paste("Next message");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        rt.state.active().turns.len(),
        1,
        "no second send during a stream"
    );
    click(&mut rt, "session-0");
    advance(&mut rt, 6.0);
    assert_eq!(rt.state.active().draft.text, original);
    assert!(!rt.state.sessions[1].working());
    assert!(
        rt.state.sessions[1].turns[0]
            .response()
            .ends_with("sample patch.")
    );

    click(&mut rt, "session-1");
    assert_eq!(rt.state.active().draft.text, "Next message");
    click(&mut rt, "send");
    advance(&mut rt, 0.5);
    click(&mut rt, "stop");
    let stopped = rt.state.active().turns[1].response().to_owned();
    assert!(!stopped.is_empty());
    assert!(rt.state.active().turns[1].stopped());
    advance(&mut rt, 6.0);
    assert_eq!(
        rt.state.active().turns[1].response(),
        stopped,
        "stop cancels future chunks"
    );
    click(&mut rt, "draft-1");
    rt.paste("Try the keyboard stop shortcut");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.active().working());
    assert!(rt.state.active().turns[2].stopped());
}

#[test]
fn panes_theme_tools_and_diff_preserve_the_conversation_and_draft() {
    let mut rt = runtime((1280.0, 1000.0));
    let draft = rt.state.active().draft.text.clone();
    let response = rt.state.active().turns[0].response().to_owned();
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    click(&mut rt, "copy-0");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some(response.as_str())
    );
    click(&mut rt, "tool-0");
    assert!(rt.state.active().turns[0].expanded());
    rt.set_system_dark(false);
    advance(&mut rt, 0.1);
    click(&mut rt, "inspector-toggle");
    advance(&mut rt, 0.5);
    assert!(rt.state.inspector.is_open());
    click(&mut rt, "diff-mode");
    assert_eq!(rt.state.diff.mode(), rune_kit::diff::DiffMode::Split);

    let resized = rt.state.sidebar.width() + 40.0;
    let (x, y) = rt.find("sidebar-grip").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 40.0, y);
    rt.pointer_up(x + 40.0, y);
    advance(&mut rt, 0.5);
    assert_eq!(rt.state.sidebar.width(), resized);
    key(
        &mut rt,
        Key::Command('b'),
        Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    );
    advance(&mut rt, 0.5);
    assert!(!rt.state.sidebar.is_open());
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.5);
    assert!(rt.state.sidebar.is_open());
    assert_eq!(rt.state.sidebar.width(), resized);
    assert_eq!(rt.state.active().draft.text, draft);
    assert_eq!(rt.state.active().turns[0].response(), response);
}

#[test]
fn scrolling_up_during_a_reply_preserves_the_reading_position() {
    let mut rt = runtime((1000.0, 700.0));
    click(&mut rt, "send");
    advance(&mut rt, 1.0);
    assert_eq!(rt.scroll_at_bottom("transcript-0"), Some(true));
    let (x, y) = rt.find("transcript-0").unwrap();
    rt.wheel(x, y, 250.0);
    advance(&mut rt, 0.1);
    assert_eq!(rt.scroll_at_bottom("transcript-0"), Some(false));
    let reading = element(&rt, "turn-0").rect[1];
    advance(&mut rt, 6.0);
    assert_eq!(element(&rt, "turn-0").rect[1], reading);
    rt.wheel(x, y, -10000.0);
    advance(&mut rt, 0.5);
    assert_eq!(rt.scroll_at_bottom("transcript-0"), Some(true));
}

#[test]
fn completed_assistant_response_shows_agent_and_duration_below_the_output() {
    use caelum_core::application::{Event, Provider};
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        {
            let session = &mut app.sessions[1];
            session.remote_id = Some("session-1".into());
            session.options.agent = Some("build".into());
            session
                .conversation
                .begin_turn(Some("build".into()), 1_000);
            session.conversation.optimistic("local-1".into(), "Build this".into());
        }
        app.select(1);
        for (event_type, data) in [
            (
                "session.execution.started",
                serde_json::json!({"sessionID":"session-1", "_created":2000}),
            ),
            (
                "session.text.started",
                serde_json::json!({"sessionID":"session-1", "assistantMessageID":"message-1", "ordinal":0, "agent":"build", "_created":3000}),
            ),
            (
                "session.text.delta",
                serde_json::json!({"sessionID":"session-1", "assistantMessageID":"message-1", "ordinal":0, "delta":"Finished response"}),
            ),
            (
                "session.text.ended",
                serde_json::json!({"sessionID":"session-1", "assistantMessageID":"message-1", "ordinal":0, "text":"Finished response", "agent":"build", "_created":4000}),
            ),
            (
                "session.execution.succeeded",
                serde_json::json!({"sessionID":"session-1", "_created":5000}),
            ),
        ] {
            app.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
                project_path: "/project".into(),
                event_type: event_type.into(),
                data,
                id: None,
                created: None,
                location: None,
            }));
        }
        assert_eq!(app.sessions[1].scope.provider, Provider::OpenCode);
    });
    advance(&mut rt, 0.3);

    let output = element(&rt, "live-entry-1-opencode-message-1");
    let details = element(&rt, "output-details-1-opencode-message-1");
    assert_eq!(details.text.as_deref(), Some("build · 4.0s"));
    assert!(details.rect[1] > output.rect[1]);
}

#[test]
fn restored_response_duration_includes_work_before_the_final_answer() {
    use caelum_core::application::Provider;
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        let session = &mut app.sessions[1];
        session.remote_id = Some("session-1".into());
        session.conversation = Default::default();
        session.conversation.history(Provider::OpenCode, &[
            serde_json::json!({"id":"prompt", "type":"user", "text":"Build this", "time":{"created":1000}}),
            serde_json::json!({"id":"work", "type":"assistant", "time":{"created":2000,"completed":120000}, "content":[
                {"id":"build", "type":"tool", "name":"bash", "state":{"status":"completed", "input":{"command":"cargo build"}, "content":[{"type":"text","text":"Build finished"}]}}
            ]}),
            serde_json::json!({"id":"answer", "type":"assistant", "agent":"build", "time":{"created":121000,"completed":129000}, "content":[{"type":"text","text":"Finished response"}]}),
            serde_json::json!({"id":"idle", "type":"idle", "outcome":"succeeded", "time":{"created":130000}}),
        ], false);
        app.select(1);
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "output-details-1-opencode-answer")
            .text
            .as_deref(),
        Some("build · 2m 9s")
    );
}

#[test]
fn remote_transcript_renders_mermaid_in_user_and_assistant_messages_and_copies_the_source() {
    use caelum_core::remote::{Line, Speaker};
    use std::{
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    };

    const SOURCE: &str = "flowchart LR\n  Prompt --> Reply";
    let message = format!("Before\n\n```mermaid\n{SOURCE}\n```\n\nAfter");
    let mut rt = design_runtime("", (900.0, 720.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let (send, done) = mpsc::channel();
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-working");
        let live = s.live.as_mut().unwrap();
        live.diagrams = crate::diagrams::State::new(Arc::new(move || {
            let _ = send.send(());
        }));
        live.app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap()
            .thread
            .lines = vec![
            Line::new(Speaker::You, message.clone()),
            Line::new(Speaker::OpenCode, message.clone()),
        ];
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        advance(&mut rt, 0.1);
        let diagrams = rt
            .elements()
            .iter()
            .filter(|e| {
                !e.exiting && e.role == "img" && e.label.as_deref() == Some("Mermaid diagram")
            })
            .count();
        if diagrams == 2 {
            break;
        }
        done.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("background diagram worker should wake both transcript messages");
    }
    // Let the diagram rows finish growing before aiming at the footer.
    advance(&mut rt, 0.7);
    let copy = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.label.as_deref() == Some("Copy response"))
        .expect("assistant copy action");
    assert!(
        copy.rect[1] + copy.rect[3] <= element(&rt, "message-composer").rect[1],
        "{copy:?}"
    );
    let key = copy.key.unwrap();
    let (x, y) = rt.find(&key).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.25);
    assert!(element(&rt, &key).opacity > 0.9);
    click(&mut rt, &key);
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some(message.as_str())
    );
    let prompt = "copy-user-remote-checkout-example-line-0";
    reveal(&mut rt, prompt);
    click(&mut rt, prompt);
    assert_eq!(element(&rt, prompt).label.as_deref(), Some("Copied"));
    assert_eq!(clipboard.text().unwrap().as_str(), message);
}
