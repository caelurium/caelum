use super::*;
use caelum_core::application::{Attachment, Event};

mod codex;
mod completion;
mod controls;
mod editing;
mod pickers;

fn position(rt: &Runtime<Workspace>, index: usize) -> f32 {
    rt.state.live.as_ref().unwrap().composer.editors[index]
        .position
        .get()
        .offset[1]
}

#[test]
fn growing_composer_leaves_transcript_space_and_all_controls_reachable() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        for inspector in [false, true] {
            let mut rt = design_runtime("composer-long", size);
            rt.update(|s, _| {
                s.inspector.set_open(inspector);
                let l = s.live.as_mut().unwrap();
                l.app.sessions[0].conversation.set_working(true);
                l.app.sessions[0].queue = (0..3)
                    .map(|i| caelum_core::application::QueuedPrompt {
                        skills: Vec::new(),
                        provider_command: false,
                        text: format!("Follow-up {i}"),
                        options: Default::default(),
                    })
                    .collect();
            });
            advance(&mut rt, 0.2);
            click(&mut rt, "toggle-queued-messages");
            advance(&mut rt, 0.4);
            let transcript = element(&rt, "live-transcript-0").rect;
            let composer = element(&rt, "message-composer").rect;
            assert!(
                composer[1] - transcript[1] >= 90.0,
                "{size:?}, inspector={inspector}: transcript={transcript:?}, composer={composer:?}"
            );
            assert!(
                transcript[1] + transcript[3] >= composer[1] + composer[3] - 1.0,
                "{size:?}, inspector={inspector}: transcript={transcript:?}, composer={composer:?}"
            );
            for name in [
                "message-composer",
                "composer-editor",
                "send",
                "stop",
                "model-trigger",
                "composer-add",
                "composer-target",
            ] {
                let e = element(&rt, name);
                assert!(
                    e.rect
                        .iter()
                        .zip(e.visible)
                        .all(|(a, b)| (*a - b).abs() < 1.0),
                    "{size:?}, inspector={inspector}: {e:?}"
                );
            }
            assert!(rt.find("expand-composer").is_none());
            assert!(rt.find("queued-messages").is_some());
            assert!(element(&rt, "composer-context-0").rect[3] <= 180.1);
            let grown = element(&rt, "composer-editor").rect[3];

            click(&mut rt, "toggle-queued-messages");
            assert!(rt.find("queued-messages").is_none());
            click(&mut rt, "composer-editor");
            key(
                &mut rt,
                Key::Command('a'),
                Mods {
                    cmd: true,
                    ..Default::default()
                },
            );
            rt.paste("Short prompt");
            advance(&mut rt, 0.5);
            assert_eq!(
                rt.state.live.as_ref().unwrap().drafts[0].text,
                "Short prompt"
            );
            assert!(element(&rt, "composer-editor").rect[3] <= 56.1);
            if size.1 > 620.0 {
                assert!(grown > 220.0);
            }
        }
    }
}

#[test]
fn queued_preview_skips_blank_lines_without_showing_attachment_markup() {
    use crate::panels::queued_preview;

    assert_eq!(
        queued_preview("\n \t\n  Review this  \nMore"),
        "Review this"
    );
    assert_eq!(
        queued_preview("\n\n<caelum-image-context>\nexample\n</caelum-image-context>"),
        "<caelum-image-context>"
    );
    assert_eq!(
        queued_preview("\n\n<caelum-image-context>\n{\"images\":[{}]}\n</caelum-image-context>"),
        "<caelum-image-context>"
    );
    let context = r#"

<caelum-file-context>
{"version":1,"files":[{"id":"f","path":"a.rs","content":"fn main() {}","truncated":false}]}
</caelum-file-context>"#;
    assert_eq!(queued_preview(context), "Attached context");
    let image = r#"

<caelum-image-context>
{"images":[{"kind":"image","id":"i","path":"a.png","content":"data:image/png;base64,AAAA","truncated":false}],"version":1}
</caelum-image-context>"#;
    assert_eq!(queued_preview(image), "Attached context");
    assert_eq!(
        queued_preview(&format!("{context}{image}")),
        "Attached context"
    );
    assert_eq!(
        queued_preview(&format!("\n\n  Inspect this{image}")),
        "Inspect this"
    );
}

#[test]
fn short_panes_keep_the_waiting_task_visible_and_escape_scoped_to_the_queue() {
    let mut rt = design_runtime("thread-subagents", (800., 620.));
    let tasks = "subagents-composer-toggle";
    let queue = "toggle-queued-messages";
    click(&mut rt, tasks);
    click(&mut rt, queue);
    advance(&mut rt, 0.4);
    let transcript = element(&rt, "live-transcript-0").rect;
    let composer = element(&rt, "message-composer").rect;
    assert!(composer[1] - transcript[1] >= 180.);
    let first = element(&rt, "subagent-task-0-opencode-tool-review-0");
    assert_eq!(first.description.as_deref(), Some("Waiting"));
    assert!(first.visible[3] >= first.rect[3] - 1.);
    assert!(element(&rt, queue).focused);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, queue).expanded, Some(false));
    assert_eq!(element(&rt, tasks).expanded, Some(true));
    assert!(!crate::live::live(&rt.state).app.sessions[0].stopping());

    rt.update(|s, _| crate::live::live_mut(s).app.sessions[0].queue.clear());
    advance(&mut rt, 0.3);
    assert!(rt.find("session-activity").is_none());
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .set_retrying(true);
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "session-activity").label.as_deref(),
        Some("Retrying…")
    );
}

#[test]
fn idle_composer_keeps_one_bar_and_a_smaller_transcript_reservation() {
    let mut rt = design_runtime("composer-empty", (1280.0, 1000.0));
    advance(&mut rt, 0.3);
    let composer = element(&rt, "message-composer").rect;
    let editor = element(&rt, "composer-editor").rect;
    assert!(rt.find("composer-bottom-rail").is_none());
    assert!(rt.find("composer-branch").is_none());
    assert!(rt.find("composer-target").is_some());
    assert!(
        editor[3] <= 56.1,
        "idle editor stays compact: editor={editor:?}"
    );
    assert!(
        composer[3] < 140.0,
        "one compact bar replaces the extra rail: composer={composer:?}"
    );
    assert!(
        crate::composer::clearance() < 165.0,
        "idle transcript reservation should shrink below the old 188px: {}",
        crate::composer::clearance()
    );
}

#[test]
fn target_menu_keeps_branch_and_worktree_paths_without_a_branch_pill() {
    let mut rt = design_runtime("composer-options", (1280.0, 900.0));
    assert!(rt.find("composer-branch").is_none());
    click(&mut rt, "composer-target");
    assert!(rt.find("target-local").is_some());
    assert!(rt.find("branch-current").is_some());
    assert!(rt.find("checkout-new").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("composer-context-menu").is_none());
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn composer_resize_preserves_unicode_selection_scroll_and_undo() {
    let mut rt = design_runtime("composer-multiline", (1280.0, 1000.0));
    let prompt = "Keep café ☁️ and its selection.\n".repeat(80);
    fill(&mut rt, "live-draft-0", &prompt);
    rt.update(|s, tx| {
        let draft = &mut s.live.as_mut().unwrap().drafts[0];
        draft.anchor = prompt.find("café").unwrap();
        draft.focus = draft.anchor + "café ☁️".len();
        tx.scroll_to_y("composer-editor", 260.0);
    });
    advance(&mut rt, 0.3);
    let selection = {
        let draft = &rt.state.live.as_ref().unwrap().drafts[0];
        (draft.anchor, draft.focus)
    };
    let before = position(&rt, 0);
    assert!(before > 200.0);
    for size in [(1280.0, 800.0), (1280.0, 1000.0), (1280.0, 760.0)] {
        rt.set_viewport(size, 1.0);
        advance(&mut rt, 0.3);
        let l = rt.state.live.as_ref().unwrap();
        assert_eq!((l.drafts[0].anchor, l.drafts[0].focus), selection);
        assert_eq!(l.drafts[0].text, prompt);
        assert!(element(&rt, "live-draft-0").focused);
        assert!(
            (position(&rt, 0) - before).abs() < 1.0,
            "{} -> {}",
            before,
            position(&rt, 0)
        );
    }
    rt.paste("replacement");
    advance(&mut rt, 0.1);
    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.1);
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, prompt);

    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.1);
    assert_ne!(rt.state.live.as_ref().unwrap().drafts[0].text, prompt);
}

#[test]
fn composer_draft_height_and_scroll_are_session_owned() {
    let mut rt = design_runtime("composer-long", (1280.0, 1000.0));
    fill(&mut rt, "live-draft-0", &"First draft café\n".repeat(80));
    rt.update(|_, tx| tx.scroll_to_y("composer-editor", 230.0));
    advance(&mut rt, 0.2);
    let first = position(&rt, 0);
    click(&mut rt, "live-session-1");
    advance(&mut rt, 0.4);
    assert!(element(&rt, "composer-editor").rect[3] <= 56.1);
    fill(
        &mut rt,
        "live-draft-1",
        &"Second independent draft\n".repeat(80),
    );
    rt.update(|_, tx| tx.scroll_to_y("composer-editor", 460.0));
    advance(&mut rt, 0.2);
    let second = position(&rt, 1);
    click(&mut rt, "live-session-0");
    advance(&mut rt, 0.3);
    assert!(element(&rt, "composer-editor").rect[3] > 180.0);
    assert!(
        (position(&rt, 0) - first).abs() < 1.0,
        "first: {} -> {}",
        first,
        position(&rt, 0)
    );
    click(&mut rt, "live-session-1");
    advance(&mut rt, 0.3);
    assert!(
        (position(&rt, 1) - second).abs() < 1.0,
        "second: {} -> {}",
        second,
        position(&rt, 1)
    );
    rt.update(|s, _| s.live.as_mut().unwrap().panels.screen = crate::panels::Screen::Review);
    advance(&mut rt, 0.2);
    assert!(rt.find("composer-editor").is_none());
    click(&mut rt, "nav-pull-requests");
    advance(&mut rt, 0.2);
    assert!((position(&rt, 1) - second).abs() < 1.0);
}

#[test]
fn attachment_preview_copies_the_captured_snapshot_and_removal_is_separate() {
    let mut rt = design_runtime("composer-attachment-status", (800.0, 620.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let snapshot = rt.state.live.as_ref().unwrap().app.sessions[0].attachments[0].clone();
    let prompt = "Keep this draft café\n".repeat(60);
    fill(&mut rt, "live-draft-0", &prompt);
    key(
        &mut rt,
        Key::Left,
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    let selected = {
        let draft = &rt.state.live.as_ref().unwrap().drafts[0];
        (draft.anchor, draft.focus)
    };
    rt.update(|_, tx| tx.scroll_to_y("composer-editor", 210.0));
    advance(&mut rt, 0.2);
    let offset = position(&rt, 0);
    click(&mut rt, "composer-attachment-source");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .attachments
            .len(),
        2
    );
    let route = element(&rt, "workspace-route");
    assert_eq!(route.label.as_deref(), Some("composer.rs"));
    assert!(rt.find("workspace-back").is_some());
    assert!(rt.find("workspace-dialog").is_none());
    let viewport = element(&rt, "attachment-preview-scroll");
    let content = element(&rt, "attachment-preview-text");
    assert!(content.path.starts_with(&format!("{}/", viewport.path)));
    assert!((content.rect[1] - viewport.rect[1] - 12.0).abs() < 1.0);
    assert_eq!(
        element(&rt, "attachment-preview-lines").text.as_deref(),
        Some("40\n41\n42\n43\n44")
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| { e.text.as_deref().is_some_and(|t| t == "Partial") })
    );

    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.attach(
            0,
            Attachment::new(
                snapshot.path.clone(),
                "newer source".into(),
                Some((40, 44)),
                false,
            ),
        );
    });
    click(&mut rt, "copy-attachment-snapshot");
    assert_eq!(clipboard.text().unwrap().as_str(), snapshot.content);
    assert_eq!(
        element(&rt, "attachment-preview-text").text.as_deref(),
        Some(snapshot.content.as_str())
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "live-draft-0").focused);
    let l = rt.state.live.as_ref().unwrap();
    assert!(l.panels.attachment().is_none());
    assert_eq!((l.drafts[0].anchor, l.drafts[0].focus), selected);
    assert_eq!(l.drafts[0].text, prompt);
    assert!((position(&rt, 0) - offset).abs() < 1.0);
    click(&mut rt, "remove-attachment-image");
    assert!(rt.find("workspace-dialog").is_none());
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .attachments
            .len(),
        1
    );
}

#[test]
fn sent_file_chip_opens_the_message_snapshot_without_reading_the_checkout() {
    let mut rt = design_runtime("messages", (1280.0, 900.0));
    let button = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "button" && e.label.as_deref() == Some("src/session.rs"))
        .unwrap()
        .key
        .unwrap();
    crate::live::live_mut(&mut rt.state).app.commands();
    click(&mut rt, &button);
    assert_eq!(
        element(&rt, "attachment-preview-text").text.as_deref(),
        Some("let owner = session.key();")
    );
    assert_eq!(
        element(&rt, "attachment-preview-lines").text.as_deref(),
        Some("12")
    );
    assert!(
        !crate::live::live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| {
                matches!(
                    c,
                    caelum_core::application::Command::Task(
                        caelum_core::application::Task::File { .. }
                    )
                )
            })
    );
    advance(&mut rt, 0.4);
    click(&mut rt, "workspace-back");
    assert!(rt.find("workspace-back").is_none());
    assert!(element(&rt, &button).focused);
}

#[test]
fn pull_request_snapshot_preserves_the_original_json_and_partial_status() {
    let mut rt = design_runtime("composer-attachments", (1280.0, 900.0));
    let captured = "{ \"z\": 1,\n \"a\":2 }";
    rt.update(|s, _| {
        let attachment = &mut crate::live::live_mut(s).app.sessions[0].attachments[0];
        attachment.kind = caelum_core::application::AttachmentKind::PullRequest;
        attachment.path = "example/app#27".into();
        attachment.content = captured.into();
        attachment.truncated = true;
    });
    click(&mut rt, "composer-attachment-source");
    rt.update(|s, _| crate::live::live_mut(s).app.sessions[0].attachments[0].content = "{}".into());
    advance(&mut rt, 0.1);
    assert_eq!(
        element(&rt, "attachment-preview-text").text.as_deref(),
        Some(captured)
    );
    let inspector = element(&rt, "workspace-route").path;
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&inspector) && e.text.as_deref() == Some("Partial"))
    );
    assert!(rt.find("live-draft-0").is_some());
}

#[test]
fn attachment_status_is_named_dismissible_and_loading_blocks_submission() {
    let mut rt = design_runtime("composer-attachment-status", (800.0, 620.0));
    let request = rt.state.live.as_ref().unwrap().app.attachment_reads(0)[0].0;
    assert!(rt.find(&format!("attachment-loading-{request}")).is_some());
    assert!(!element(&rt, "send").focusable);
    click(&mut rt, "dismiss-attachment-error-0-0");
    assert!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .attachment_errors
            .is_empty()
    );
    rt.update(|s, _| {
        s.live.as_mut().unwrap().apply(Event::Completed(
            request,
            Err("The file is unavailable".into()),
        ))
    });
    advance(&mut rt, 0.2);
    assert!(rt.find(&format!("attachment-loading-{request}")).is_none());
    assert!(element(&rt, "send").focusable);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Could not attach docs/design/notes.md"))
    );
    click(&mut rt, "live-session-1");
    assert!(rt.find("attachment-error-0-0").is_none());
    click(&mut rt, "live-session-0");
    assert!(rt.find("attachment-error-0-0").is_some());
}

#[test]
fn image_snapshot_keeps_its_source_when_the_selected_session_changes() {
    let mut rt = design_runtime("composer-attachments", (800.0, 620.0));
    let snapshot = rt.state.live.as_ref().unwrap().app.sessions[0].attachments[1].clone();
    click(&mut rt, "composer-attachment-image");
    assert!(element(&rt, "image-canvas").visible[3] > 100.0);
    assert_eq!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .panels
            .attachment()
            .unwrap()
            .attachment
            .content,
        snapshot.content
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .attachments
            .len(),
        2
    );
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(1));
    advance(&mut rt, 0.3);
    assert!(rt.find("workspace-dialog").is_none());
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .panels
            .attachment()
            .is_some()
    );
}

#[test]
fn image_controls_follow_the_title_and_canvas_from_a_narrow_dock_to_full_width() {
    fn check_layout(rt: &Runtime<Workspace>, expanded: bool) {
        let title = element(rt, "workspace-route-title");
        assert_eq!(title.text.as_deref(), Some("rune-dark-user-copy-small.png"));
        let [tx, ty, tw, th] = title.rect;
        let check_action = |key: &str| {
            let [x, y, w, h] = element(rt, key).visible;
            assert!(
                x >= tx + tw && w >= 24. && h >= 24.,
                "{key} overlaps or clips"
            );
            assert!(
                (y + h / 2. - ty - th / 2.).abs() < 1.,
                "{key} is off the title row"
            );
        };
        check_action("media-copy");
        if expanded {
            assert!(rt.find("media-expand").is_none());
        } else {
            check_action("media-expand");
        }
        let [x, y, w, h] = element(rt, "image-canvas").rect;
        let [ix, iy, iw, ih] = element(rt, "media-image").rect;
        assert!((ix + iw / 2. - x - w / 2.).abs() < 1.);
        assert!((iy + ih / 2. - y - h / 2.).abs() < 1.);
        let [zx, zy, zw, zh] = element(rt, "media-zoom").visible;
        assert!(zy >= y + h && zw < w && zh >= 28.);
        assert!((zx + zw / 2. - x - w / 2.).abs() < 1.);
    }

    let mut rt = design_runtime("composer-attachments", (1280., 1000.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.update(|s, _| {
        s.detail_inspector.set_width(280.);
        crate::live::live_mut(s).app.sessions[0].attachments[1].path =
            "apps/desktop/preview-results/rune-dark-user-copy-small.png".into();
    });
    click(&mut rt, "composer-attachment-image");
    advance(&mut rt, 0.5);
    check_layout(&rt, false);
    click(&mut rt, "media-copy");
    assert_eq!(element(&rt, "media-copy").label.as_deref(), Some("Copied"));
    let (w, h) = clipboard.content().unwrap().image().unwrap().size();

    rt.set_viewport((800., 620.), 1.);
    advance(&mut rt, 0.5);
    check_layout(&rt, false);
    let compact = element(&rt, "image-canvas").rect[2];
    click(&mut rt, "media-expand");
    advance(&mut rt, 0.5);
    assert!(element(&rt, "image-canvas").rect[2] > compact + 100.);
    check_layout(&rt, true);
    click(&mut rt, "media-actual");
    advance(&mut rt, 0.5);
    let image = element(&rt, "media-image");
    assert_eq!(image.rect[2..], [w as f32, h as f32]);
    assert_eq!(image.radius, 0.);
    rt.update(|_, tx| tx.focus("image-canvas", true));
    key(&mut rt, Key::Down, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "media-image").rect[1] < image.rect[1] - 10.);
    click(&mut rt, "media-fit");
    advance(&mut rt, 0.5);
    check_layout(&rt, true);
    click(&mut rt, "workspace-back");
    advance(&mut rt, 0.5);
    assert_eq!(element(&rt, "image-canvas").rect[2], compact);
    assert!(element(&rt, "media-expand").focused);
}

#[test]
fn expanded_attachment_returns_to_its_immutable_preview_and_split_draft() {
    let mut rt = design_runtime("composer-attachments", (1440.0, 900.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).app.select(1);
        crate::split::open_session(s, 0, crate::split::SplitOrientation::Horizontal);
    });
    advance(&mut rt, 0.1);
    fill(&mut rt, "live-draft-0", "Draft from the lower pane");
    click(&mut rt, "composer-attachment-image");
    let before = element(&rt, "image-canvas").visible[2];
    assert!(rt.find("live-draft-0").is_some());
    rt.update(|s, _| crate::live::live_mut(s).app.sessions[0].attachments.clear());
    click(&mut rt, "media-expand");
    assert!(element(&rt, "image-canvas").visible[2] > before + 50.0);
    assert!(rt.find("live-draft-0").is_none());
    click(&mut rt, "workspace-back");
    assert!(rt.find("media-expand").is_some());
    assert!(rt.find("live-draft-0").is_some());
    click(&mut rt, "workspace-back");
    assert_eq!(
        crate::split::composer_target(crate::live::live(&rt.state)),
        Some(0)
    );
    assert_eq!(
        crate::live::live(&rt.state).drafts[0].text,
        "Draft from the lower pane"
    );
}

#[test]
fn image_decode_failure_is_visible_and_does_not_remove_the_attachment() {
    let mut rt = design_runtime("composer-attachments", (800.0, 620.0));
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0].attachments[1].content =
            "data:image/png;base64,AQ==".into();
    });
    advance(&mut rt, 0.2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Image preview unavailable"))
    );
    click(&mut rt, "composer-attachment-image");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Image unavailable"))
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .attachments
            .len(),
        2
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "composer-attachment-image").focused);
}

#[test]
fn long_attachment_snapshot_scrolls_inside_the_preview() {
    let mut rt = design_runtime("composer-attachments", (800.0, 620.0));
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0].attachments[0].content =
            "Captured source line café\n".repeat(300);
    });
    click(&mut rt, "composer-attachment-source");
    let before = element(&rt, "attachment-preview-text").rect[1];
    let (x, y) = rt.find("attachment-preview-scroll").unwrap();
    rt.wheel(x, y, -240.0);
    advance(&mut rt, 0.2);
    let viewport = element(&rt, "attachment-preview-scroll");
    let content = element(&rt, "attachment-preview-text");
    assert!(content.rect[1] < before - 200.0);
    assert!(content.visible[1] >= viewport.rect[1]);
    assert!(content.visible[3] <= viewport.rect[3] + 1.0);
    assert!(element(&rt, "copy-attachment-snapshot").visible[3] >= 28.0);
}
