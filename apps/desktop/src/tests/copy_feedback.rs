use super::*;
use crate::live::live_mut;
use caelum_core::remote::{Line, Speaker};

fn row_keys(rt: &Runtime<Workspace>) -> Vec<String> {
    let mut keys: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key)
        .filter(|key| key.starts_with("live-entry-") || key.starts_with("remote-line-"))
        .collect();
    keys.sort();
    keys
}

#[test]
fn copy_code_uses_only_the_selected_block_and_reports_clipboard_results() {
    let mut rt = design_runtime("empty", (800., 800.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let first = "fn demo() {\n\tlet x = 1;  \n\n    run(x);\n}";
    let message = format!(
        "Before `inline`.\n\n```rust\n{first}\n```\n\nBetween.\n\n~~~diff\n-old\n+new\n~~~\n\n```\nlast\n```\n\nAfter."
    );
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[0];
        session.conversation.history(
            caelum_core::application::Provider::OpenCode,
            &[serde_json::json!({
                "id": "snippets", "type": "assistant", "finish": "stop",
                "content": [{"id": "text", "type": "text", "text": message}]
            })],
            false,
        );
    });
    advance(&mut rt, 0.5);
    let keys: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.label.as_deref() == Some("Copy code"))
        .map(|e| e.key.unwrap())
        .collect();
    assert_eq!(keys.len(), 3, "{keys:?}");
    for (key, language) in keys.iter().zip([Some("rust"), Some("diff"), None]) {
        let copy = element(&rt, key);
        let header = copy.path.rsplit_once('/').unwrap().0;
        let labels: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.path.starts_with(header))
            .filter_map(|e| e.text)
            .collect();
        assert_eq!(labels, language.into_iter().collect::<Vec<_>>());
    }
    for (index, expected) in [first, "-old\n+new", "last"].iter().enumerate() {
        click(&mut rt, &keys[index]);
        advance(&mut rt, 0.1);
        assert_eq!(clipboard.text().unwrap().as_str(), *expected);
        for (i, key) in keys.iter().enumerate() {
            let label = if i == index { "Copied" } else { "Copy code" };
            assert_eq!(element(&rt, key).label.as_deref(), Some(label));
        }
    }
    clipboard.fail_writes(Some("denied"));
    click(&mut rt, &keys[0]);
    advance(&mut rt, 0.1);
    assert_eq!(element(&rt, &keys[0]).label.as_deref(), Some("Copy failed"));
    assert_eq!(clipboard.text().unwrap().as_str(), "last");
    advance(&mut rt, 1.8);
    assert_eq!(element(&rt, &keys[0]).label.as_deref(), Some("Copy code"));
}

#[test]
fn transcript_copy_acknowledges_in_place_and_repeated_clicks_restart() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    let mut rt = design_runtime("messages", (800., 620.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let copy = "copy-response-0-opencode-reply";
    let row = "live-entry-0-opencode-reply";
    let answer = "I'll keep the draft and reading position intact.";
    reveal(&mut rt, copy);
    let rows = row_keys(&rt);
    let button = element(&rt, copy).rect;
    let line = element(&rt, row).rect;

    click(&mut rt, copy);
    assert_eq!(element(&rt, copy).label.as_deref(), Some("Copied"));
    assert_eq!(clipboard.text().unwrap().as_str(), answer);
    assert_eq!(element(&rt, copy).rect, button);
    assert_eq!(element(&rt, row).rect, line);
    assert_eq!(row_keys(&rt), rows, "virtual rows keep their keys");

    advance(&mut rt, 0.9);
    click(&mut rt, copy);
    assert_eq!(element(&rt, copy).label.as_deref(), Some("Copied"));
    assert_eq!(clipboard.text().unwrap().as_str(), answer);
    advance(&mut rt, 1.0);
    assert_eq!(
        element(&rt, copy).label.as_deref(),
        Some("Copied"),
        "a second copy restarts the acknowledgement"
    );

    let user = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("copy-user-") && key.contains("formatted"))
        })
        .unwrap()
        .key
        .unwrap();
    reveal(&mut rt, &user);
    let (x, y) = rt.find(&user).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    click(&mut rt, &user);
    assert_eq!(element(&rt, &user).label.as_deref(), Some("Copied"));
    assert!(
        clipboard.text().unwrap().contains("**session owner**"),
        "the original message still reaches the clipboard"
    );
    assert_eq!(
        element(&rt, copy).label.as_deref(),
        Some("Copy response"),
        "only the control that was pressed shows the acknowledgement"
    );

    advance(&mut rt, 1.8);
    assert_eq!(element(&rt, &user).label.as_deref(), Some("Copy message"));
}

#[test]
fn patch_and_tool_output_copy_controls_acknowledge_without_moving_content() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    let mut rt = design_runtime("tools-collapsed", (800., 620.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    click(&mut rt, "live-work-fold-opencode-work-reasoning-0");
    advance(&mut rt, 0.4);
    click(&mut rt, "tool-0-opencode-tool-run");
    let copy = "tool-output-0-opencode-tool-run-Output-copy";
    let header = "tool-0-opencode-tool-run";
    let output = rt.state.live.as_ref().unwrap().app.sessions[0]
        .conversation
        .entries
        .iter()
        .find(|entry| entry.id == "opencode-tool-run")
        .unwrap()
        .output
        .clone();
    let button = element(&rt, copy).rect;
    let row = element(&rt, header).rect;
    click(&mut rt, copy);
    assert_eq!(element(&rt, copy).label.as_deref(), Some("Copied"));
    assert_eq!(clipboard.text().unwrap().as_str(), output);
    assert_eq!(element(&rt, copy).rect, button);
    assert_eq!(element(&rt, header).rect, row);
    advance(&mut rt, 1.8);
    assert_eq!(element(&rt, copy).label.as_deref(), Some("Copy output"));
    assert_eq!(element(&rt, copy).rect, button);

    let mut rt = design_runtime("patch-multi", (800., 620.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let view = format!(
        "tool-{}",
        crate::code_view::source_key("0", "opencode-tool-patch")
    );
    click(&mut rt, &view);
    advance(&mut rt, 0.5);
    let copy = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.label.as_deref() == Some("Copy patch") && e.visible[3] > 0.)
        .unwrap();
    let key = copy.key.clone().unwrap();
    let button = copy.rect;
    assert!(key.starts_with("copy-patch-0-"));
    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).label.as_deref(), Some("Copied"));
    let patch = clipboard.text().unwrap();
    assert!(patch.contains("--- a/src/session.rs") && patch.contains("--- a/src/theme.rs"));
    assert_eq!(element(&rt, &key).rect, button);
    advance(&mut rt, 1.8);
    assert_eq!(element(&rt, &key).label.as_deref(), Some("Copy patch"));
    assert_eq!(element(&rt, &key).rect, button);
}

#[test]
fn remote_message_and_tool_output_copy_controls_acknowledge_in_place() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    let mut rt = design_runtime("", (800., 800.));
    let answer = "Remote answer\n\n```sh\ncargo test\n```";
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-trace");
        let l = live_mut(s);
        let checkout = l
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        checkout.thread.lines.push(Line {
            key: Some("remote-answer".into()),
            ..Line::new(Speaker::OpenCode, answer)
        });
    });
    advance(&mut rt, 0.5);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let message = "copy-remote-checkout-example-line-remote-answer";
    let copy = element(&rt, message);
    let button = copy.rect;
    click(&mut rt, message);
    assert_eq!(element(&rt, message).label.as_deref(), Some("Copied"));
    assert_eq!(clipboard.text().unwrap().as_str(), answer);
    assert_eq!(element(&rt, message).rect, button);

    let block = rt
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Copy code"))
        .unwrap()
        .key
        .unwrap();
    click(&mut rt, &block);
    advance(&mut rt, 0.1);
    assert_eq!(clipboard.text().unwrap().as_str(), "cargo test");
    assert_eq!(element(&rt, &block).label.as_deref(), Some("Copied"));

    let tool = "copy-vm-tool-checkout-example-test-call";
    let button = element(&rt, tool).rect;
    click(&mut rt, tool);
    assert_eq!(element(&rt, tool).label.as_deref(), Some("Copied"));
    assert!(clipboard.text().unwrap().contains("1 passed; 0 failed"));
    assert_eq!(element(&rt, tool).rect, button);
    assert_eq!(
        element(&rt, message).label.as_deref(),
        Some("Copy response"),
        "the older acknowledgement clears when another control copies"
    );
    advance(&mut rt, 1.8);
    assert_eq!(
        element(&rt, tool).label.as_deref(),
        Some("Copy displayed output")
    );
    assert_eq!(element(&rt, tool).rect, button);
}
