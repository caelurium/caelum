use super::*;

mod shells;

#[test]
fn background_commands_share_one_bounded_inline_log() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("shells-collapsed", size);
        let collapsed = element(&rt, "background-shells");
        assert!(collapsed.rect[3] <= 28.1, "{collapsed:?}");
        assert!(rt.find("toggle-shell-shell_fixture").is_none());
        click(&mut rt, "toggle-background-shells");
        advance(&mut rt, 0.3);
        assert!(element(&rt, "composer-context-0").rect[3] <= 180.1);
        assert!(element(&rt, "composer-editor").visible[3] >= 46.0);
        assert!(element(&rt, "toggle-background-shells").focused);
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, "toggle-background-shells").focused);
        assert_eq!(
            element(&rt, "toggle-background-shells").expanded,
            Some(false)
        );
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.2);
        click(&mut rt, "toggle-shell-shell_fixture");
        advance(&mut rt, 0.3);
        let output = element(&rt, "shell-output-shell_fixture");
        assert!(
            output.visible[3] >= 80.0 && output.rect[3] <= 120.0,
            "{output:?}"
        );
        assert!(
            rt.elements()
                .iter()
                .filter_map(|e| e.text.as_deref())
                .all(|text| !text.contains("shell_fixture") && !text.contains("shell-1"))
        );
        reveal(&mut rt, "toggle-shell-shell-7");
        click(&mut rt, "toggle-shell-shell-7");
        advance(&mut rt, 0.2);
        assert!(rt.find("shell-output-shell_fixture").is_none());
        assert!(element(&rt, "shell-output-shell-7").visible[3] > 0.);
        assert!(element(&rt, "toggle-background-shells").visible[3] >= 27.);
        // The stop and keyboard flow only needs one viewport.
        if size.0 > 800.0 {
            continue;
        }
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert!(rt.find("shell-output-shell-7").is_none());
        assert!(element(&rt, "toggle-shell-shell-7").focused);
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.3);
        click(&mut rt, "stop-shell-shell-7");
        rt.update(|s, _| {
            let l = crate::live::live_mut(s);
            let stop = l
                .app
                .commands()
                .into_iter()
                .find(|(_, c)| {
                    matches!(c, Command::Task(Task::Shell { project, session, id, stop: true })
                    if project == "/projects/caelum" && session == "ses_fixture" && id == "shell-7")
                })
                .expect("stop belongs to the selected command");
            l.apply(Event::Completed(
                stop.0,
                Ok(Reply::Task(TaskReply::Shell("Shutdown complete".into()))),
            ));
            crate::shells::refresh(l, 0);
            assert!(
                !l.app
                    .commands()
                    .iter()
                    .any(|(_, c)| matches!(c, Command::Task(Task::Shell { .. })))
            );
        });
        advance(&mut rt, 0.3);
        assert_eq!(
            element(&rt, "shell-text-shell-7").text.as_deref(),
            Some("Shutdown complete")
        );
        assert!(rt.find("stop-shell-shell-7").is_none());
        click(&mut rt, "toggle-background-shells");
        advance(&mut rt, 0.3);
        assert!(rt.find("shell-output-shell-7").is_none());
        assert!(element(&rt, "toggle-background-shells").focused);
        assert_eq!(
            element(&rt, "toggle-background-shells").label.as_deref(),
            Some("7 background commands")
        );
    }
}

#[test]
fn collapsed_background_commands_keep_running_and_remain_session_local() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    let mut rt = design_runtime("shells-many", (800.0, 620.0));
    fill(
        &mut rt,
        "live-draft-0",
        "Keep this draft while commands run",
    );
    click(&mut rt, "toggle-shell-shell_fixture");
    click(&mut rt, "toggle-background-shells");
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let commands = l.app.commands();
        assert!(!commands.iter().any(|(_, c)| matches!(
            c,
            Command::Cancel(_) | Command::Task(Task::Shell { stop: true, .. })
        )));
        let request = commands
            .into_iter()
            .find(|(_, c)| {
                matches!(c,
            Command::Task(Task::Shell { id, stop: false, .. }) if id == "shell_fixture")
            })
            .unwrap()
            .0;
        l.app.select(1);
        l.app.sessions[1].scope.provider = caelum_core::application::Provider::OpenCode;
        l.app.sessions[1].remote_id = Some("ses_other".into());
        l.app.sessions[1].shells = l.app.sessions[0].shells.clone();
        l.apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::Shell(
                "Fresh output while hidden".into(),
            ))),
        ));
    });
    advance(&mut rt, 0.3);
    click(&mut rt, "toggle-background-shells");
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "toggle-background-shells").expanded,
        Some(true)
    );
    assert!(rt.find("toggle-shell-shell_fixture").is_some());
    assert!(rt.find("shell-output-shell_fixture").is_none());
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(0));
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "toggle-background-shells").expanded,
        Some(false)
    );
    assert!(rt.find("toggle-shell-shell_fixture").is_none());
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0].shells.len(),
        8
    );
    click(&mut rt, "toggle-background-shells");
    advance(&mut rt, 0.2);
    click(&mut rt, "toggle-shell-shell_fixture");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Fresh output while hidden"))
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Keep this draft while commands run"
    );
}

#[test]
fn multiline_background_command_renders_single_line_without_clipping_card() {
    let mut rt = design_runtime("shells-many", (800.0, 620.0));
    let script = concat!(
        "set -e\n",
        "repo=example/caelum\n",
        "run=46673272421\n",
        "gh run watch \"$run\" --repo \"$repo\" --interval 20 --compact >/dev/null\n",
        "state=$(gh api \"repos/$repo/actions/runs/$run\" --jq '[.run_attempt, .status] | @tsv')\n",
        "if [[ \"$state\" == $'1\\tcompleted' ]]; then\n",
        "  gh run rerun \"$run\" --repo \"$repo\"\n",
        "  echo 'Requested retry of rust-tests.'\n",
        "fi\n",
    );
    rt.update(|s, _| {
        let shells = &mut s.live.as_mut().unwrap().app.sessions[0].shells;
        shells[0].command = script.into();
        shells[1].command = script.into();
    });
    advance(&mut rt, 0.1);
    let command = element(&rt, "shell-command-shell_fixture");
    let shown = command.text.as_deref().unwrap_or_default();
    assert!(
        !shown.contains('\n'),
        "expected single-line command: {shown:?}"
    );
    assert!(
        command.rect[3] <= 28.0,
        "expected single-line header height, got {}",
        command.rect[3]
    );
    let context = element(&rt, "composer-context-0");
    let summary = element(&rt, "toggle-background-shells");
    assert!(
        summary.rect[1] + summary.rect[3] <= context.rect[1] + context.rect[3] + 1.0,
        "summary row ({:?}) should remain visible inside composer context ({:?})",
        summary.rect,
        context.rect
    );
    click(&mut rt, "toggle-shell-shell_fixture");
    advance(&mut rt, 0.3);
    let expanded = element(&rt, "shell-command-shell_fixture");
    assert_eq!(expanded.text, command.text);
    assert_eq!(expanded.rect[3], command.rect[3]);
    let stop = element(&rt, "stop-shell-shell_fixture");
    assert!(expanded.rect[0] + expanded.rect[2] < stop.rect[0]);
    assert!(stop.visible[2] >= stop.rect[2] - 1.);
}

#[test]
fn tool_patches_share_the_source_renderer_for_fragments_and_multiple_files() {
    let files = crate::code_view::tool_files("file.rs", "@@ -1 +1 @@\n-old();\n+new();");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path(), "file.rs");
    assert_eq!(files[0].hunks[0].lines.len(), 2);
    let at = crate::code_view::tool_files("file.rs", "@@ -40 +40 @@\n-old();\n+new();");
    assert_eq!(
        at[0].hunks[0].lines[1].number(rune_kit::diff::Side::New),
        Some(40)
    );
    let files = crate::code_view::tool_files(
        "Patch",
        "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-old\n+new\n*** Add File: src/b.rs\n+created\n*** End Patch",
    );
    assert_eq!(
        files.iter().map(|f| f.path()).collect::<Vec<_>>(),
        ["src/a.rs", "src/b.rs"]
    );
}

#[test]
fn tool_details_are_output_first_and_keep_failures_visible() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    let mut rt = design_runtime("tools-collapsed", (1280.0, 1000.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    click(&mut rt, "live-work-fold-opencode-work-reasoning-0");
    advance(&mut rt, 0.4);
    click(&mut rt, "tool-0-opencode-tool-run");
    assert!(element(&rt, "tool-0-opencode-tool-run").expanded.unwrap());
    assert!(!rt.elements().iter().any(|e| {
        !e.exiting
            && e.text
                .as_deref()
                .is_some_and(|t| t == "Input" || t.contains("timeout") || t.contains("Exit 0"))
    }));
    let copy = rt
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Copy output") && !e.exiting)
        .unwrap();
    click(&mut rt, &copy.path);
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        "test result: ok. 190 passed; 0 failed"
    );
    click(&mut rt, "tool-0-opencode-tool-read");
    click(&mut rt, "open-tool-file-0-opencode-tool-read");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/projects/caelum"]
            .selected_file
            .as_deref(),
        Some("src/workspace.rs")
    );
    assert!(rt.state.inspector.is_open());
    let mut failed = design_runtime("tool-failure", (800.0, 620.0));
    let header = element(&failed, "tool-0-opencode-tool-run");
    assert_eq!(header.description.as_deref(), Some("Failed · exit 101"));
    assert_eq!(header.expanded, Some(false));
    assert!(!failed.elements().iter().any(|e| {
        !e.exiting
            && e.text
                .as_deref()
                .is_some_and(|t| t.contains("A workspace test failed"))
    }));
    failed.use_clipboard(&clipboard);
    click(&mut failed, "tool-0-opencode-tool-run");
    advance(&mut failed, 0.3);
    let copy = "tool-output-0-opencode-tool-run-Output-copy";
    let button = element(&failed, copy);
    assert_eq!(button.visible, button.rect);
    click(&mut failed, copy);
    assert!(clipboard.text().unwrap().contains("319 passed; 1 failed"));
    click(&mut failed, "tool-output-0-opencode-tool-run-Error-copy");
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        "A workspace test failed. Open the output for details."
    );
    failed.update(|s, _| {
        let entry = s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .entries
            .iter_mut()
            .find(|e| e.id == "opencode-tool-run")
            .unwrap();
        entry.output.clone_from(&entry.error);
    });
    advance(&mut failed, 0.3);
    assert!(
        failed
            .find("tool-output-0-opencode-tool-run-Output-copy")
            .is_none()
    );
    assert!(
        failed
            .find("tool-output-0-opencode-tool-run-Error-copy")
            .is_some()
    );
}

#[test]
fn long_tool_output_preserves_copy_selection_scrolling_and_expansion_anchor() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    let mut rt = design_runtime("tool-output-long", (800.0, 620.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let raw = rt.state.live.as_ref().unwrap().app.sessions[0]
        .conversation
        .entries
        .iter()
        .find(|e| e.id == "opencode-tool-run")
        .unwrap()
        .output
        .clone();
    let text = "tool-output-0-opencode-tool-run-Output-text";
    let copy = "tool-output-0-opencode-tool-run-Output-copy";
    let toggle = "tool-output-0-opencode-tool-run-Output-expand";
    let preview = element(&rt, text).text.unwrap();
    assert!(preview.chars().count() <= 12_000);
    assert!(raw.starts_with(&preview) && preview.len() < raw.len());
    assert!(preview.contains("café"));
    assert!(raw.lines().any(|line| Some(line) == preview.lines().last()));
    click(&mut rt, copy);
    assert_eq!(clipboard.text().unwrap().as_str(), raw);

    let [x, y, _, _] = element(&rt, text).visible;
    rt.pointer_down(x + 2.0, y + 10.0);
    rt.pointer_move(x + 110.0, y + 10.0);
    rt.pointer_up(x + 110.0, y + 10.0);
    let selected = rt.selected_text().expect("tool output remains selectable");
    assert!(!selected.is_empty() && raw.contains(&selected));
    advance(&mut rt, 0.1);
    assert!(rt.find("selection-popover").is_some());
    key(
        &mut rt,
        Key::Command('c'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(clipboard.text().unwrap().as_str(), selected);

    let header_y = element(&rt, "tool-0-opencode-tool-run").rect[1];
    let text_y = element(&rt, text).rect[1];
    rt.wheel(x + 30.0, y + 30.0, -120.0);
    advance(&mut rt, 0.3);
    assert!(element(&rt, text).rect[1] < text_y - 50.0);
    assert!((element(&rt, "tool-0-opencode-tool-run").rect[1] - header_y).abs() < 1.0);
    assert!(rt.find("selection-popover").is_none());

    let toggle_y = element(&rt, toggle).rect[1];
    click(&mut rt, toggle);
    advance(&mut rt, 0.5);
    assert_eq!(element(&rt, text).text.as_deref(), Some(raw.as_str()));
    assert!((element(&rt, toggle).rect[1] - toggle_y).abs() < 1.0);
    click(&mut rt, toggle);
    assert_eq!(element(&rt, text).text.as_deref(), Some(preview.as_str()));
    // A late update can change only the hidden tail. Copy the new, sanitized value.
    rt.update(|s, _| {
        let entry = s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .entries
            .iter_mut()
            .find(|e| e.id == "opencode-tool-run")
            .unwrap();
        entry
            .output
            .push_str(r#"<shell id="sh_internal">done</shell>"#);
    });
    assert_eq!(element(&rt, text).text.as_deref(), Some(preview.as_str()));
    click(&mut rt, copy);
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        format!("{raw}<shell>done</shell>")
    );
}

#[test]
fn compaction_milestones_stream_expand_copy_and_survive_history_refresh() {
    use caelum_core::application::Provider;

    let _fonts = rune::text::with_families("Inter", "Inter");
    let mut rt = design_runtime("compaction-running", (800.0, 620.0));
    let key = "compaction-0-opencode-compact";
    assert_eq!(
        element(&rt, key).label.as_deref(),
        Some("Compacting context…")
    );
    assert!(!element(&rt, key).focusable);
    let summary = "## Context\n\nKeep **drafts** intact.\n\n- Review the tool layout.";
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0].conversation.apply(
            Provider::OpenCode,
            "session.compaction.delta",
            &serde_json::json!({"inputID":"compact","text":summary,"_created":100}),
        )
    });
    advance(&mut rt, 0.3);
    click(&mut rt, key);
    assert_eq!(element(&rt, key).expanded, Some(true));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    click(&mut rt, "copy-compaction-0-opencode-compact");
    assert_eq!(clipboard.text().unwrap().as_str(), summary);
    rt.update(|s, _| {
        let c = &mut s.live.as_mut().unwrap().app.sessions[0].conversation;
        c.apply(Provider::OpenCode, "session.compaction.ended", &serde_json::json!({"inputID":"compact","_created":200}));
        c.history(Provider::OpenCode, &[serde_json::json!({"id":"compact","type":"compaction","summary":"","status":"completed"})], false);
        c.set_working(false);
    });
    advance(&mut rt, 0.5);
    assert_eq!(
        element(&rt, key).label.as_deref(),
        Some("Context compacted")
    );
    assert_eq!(element(&rt, key).expanded, Some(true));
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .count(),
        1
    );
    assert!(
        !rt.elements().iter().any(|e| e.path.contains(key)
            && e.key.as_deref() == Some("shimmer-band")
            && !e.exiting)
    );
    click(&mut rt, key);
    assert!(rt.find("copy-compaction-0-opencode-compact").is_none());
    for (scene, title) in [
        ("compaction-empty", "Context compacted"),
        ("compaction-error", "Context compaction failed"),
        ("compaction-interrupted", "Context compaction interrupted"),
    ] {
        let rt = design_runtime(scene, (800.0, 620.0));
        let milestone = element(&rt, key);
        assert_eq!(milestone.label.as_deref(), Some(title));
        assert!(!milestone.focusable);
        assert!(
            milestone
                .rect
                .iter()
                .zip(milestone.visible)
                .all(|(a, b)| (*a - b).abs() < 1.0)
        );
    }
    let mut expanded = design_runtime("compaction", (800.0, 620.0));
    let before = element(&expanded, key).rect[1];
    click(&mut expanded, key);
    advance(&mut expanded, 0.8);
    let header = element(&expanded, key);
    assert!(
        (header.rect[1] - before).abs() < 1.0,
        "before={before}, after={:?}, scroll={:?}",
        header.rect,
        header.scrolled
    );
    assert!((header.rect[3] - header.visible[3]).abs() < 1.0);
}

#[test]
fn default_patch_previews_are_lazy_and_explicit_collapse_survives_stream_updates() {
    let app = spec();
    let mut state = crate::evaluation::design();
    crate::evaluation::scene(&mut state, "tools-collapsed");
    // Even the first step, which anchors the disclosure, stays lazy until opened.
    state.live.as_mut().unwrap().app.sessions[0]
        .conversation
        .entries[1..]
        .rotate_right(1);
    let mut rt = Runtime::new(state, app.view, (1280.0, 1000.0), Env::new(true, 1.0));
    rt.poll = app.poll;
    advance(&mut rt, 0.5);
    assert!(rt.state.live.as_ref().unwrap().patches.is_empty());
    click(&mut rt, "live-work-fold-opencode-tool-patch");
    advance(&mut rt, 0.5);
    let l = rt.state.live.as_ref().unwrap();
    let id = l.app.sessions[0]
        .conversation
        .entries
        .iter()
        .find(|e| e.name == "apply_patch")
        .unwrap()
        .id
        .clone();
    assert!(l.patches.contains_key(&(0, id.clone())));
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("restore_owned_draft"))
    }));
    click(&mut rt, &format!("tool-0-{id}"));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let entry = l.app.sessions[0]
            .conversation
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .unwrap();
        entry.output.push_str("\nAnother output event");
    });
    advance(&mut rt, 0.5);
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .collapsed_patches
            .contains(&(0, id.clone()))
    );
    assert!(!rt.elements().iter().any(|e| {
        !e.exiting
            && e.text
                .as_deref()
                .is_some_and(|t| t.contains("restore_owned_draft"))
    }));
}

#[test]
fn collapsed_patch_counts_header_like_fragment_lines() {
    let mut rt = design_runtime("patch-short", (1280.0, 1000.0));
    click(&mut rt, "tool-0-opencode-tool-patch");
    rt.update(|s, _| {
        let entry = s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .entries
            .iter_mut()
            .find(|entry| entry.id == "opencode-tool-patch")
            .unwrap();
        entry.input = serde_json::json!({
            "filePath": "notes", "oldString": "-- old", "newString": "++ new\n++counter"
        })
        .to_string();
    });
    advance(&mut rt, 0.5);
    assert!(rt.elements().iter().any(|e| {
        !e.exiting
            && e.text
                .as_deref()
                .is_some_and(|text| text.ends_with(" · +2 −1"))
    }));
}

#[test]
fn inline_patches_fit_short_changes_and_shrink_when_files_collapse() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        for scene in ["patch-short", "patch-long", "patch-multi"] {
            let mut rt = design_runtime(scene, size);
            advance(&mut rt, 0.6);
            let preview = "patch-preview-0-opencode-tool-patch";
            let expand = "expand-patch-0-opencode-tool-patch";
            let compact = element(&rt, preview);
            assert!(compact.rect[3] <= 218.0);
            assert!(
                (compact.rect[3] - compact.visible[3]).abs() < 1.0,
                "{scene} at {size:?}: {compact:?}"
            );
            if scene != "patch-long" {
                assert!(rt.find(expand).is_none());
                let last = element(
                    &rt,
                    if scene == "patch-short" {
                        "df0.n1"
                    } else {
                        "df2.n1"
                    },
                );
                assert!((last.visible[3] - last.rect[3]).abs() < 1.0);
                assert!(
                    (compact.rect[1] + compact.rect[3] - last.rect[1] - last.rect[3] - 1.0).abs()
                        < 1.0
                );
            } else {
                click(&mut rt, expand);
                advance(&mut rt, 0.8);
                let expanded = element(&rt, preview);
                assert!(expanded.rect[3] > compact.rect[3]);
                assert!(expanded.rect[3] <= (size.1 * 0.5).min(480.0) + 2.0);
                assert!(element(&rt, expand).visible[3] >= 30.0);
                click(&mut rt, expand);
                advance(&mut rt, 0.8);
                assert!((element(&rt, preview).rect[3] - compact.rect[3]).abs() < 1.0);
            }
            // Both height caps matter; exercise per-file toggles once per scene.
            if size.0 > 800.0 {
                continue;
            }
            let owner = (0, "opencode-tool-patch".to_owned());
            let files = rt.state.live.as_ref().unwrap().patches[&owner]
                .diff
                .files()
                .len();
            for _ in 0..files {
                let toggle = rt
                    .elements()
                    .into_iter()
                    .find(|e| {
                        !e.exiting
                            && e.path.contains(preview)
                            && e.label.as_deref() == Some("Collapse file")
                    })
                    .unwrap();
                click(&mut rt, &toggle.path);
                advance(&mut rt, 0.8);
            }
            assert!(rt.find(expand).is_none());
            assert!(element(&rt, preview).rect[3] < compact.rect[3]);
            assert!((0..files).all(|f| {
                rt.state.live.as_ref().unwrap().patches[&owner]
                    .diff
                    .collapsed(f)
            }));
            let toggle = rt
                .elements()
                .into_iter()
                .find(|e| {
                    !e.exiting
                        && e.path.contains(preview)
                        && e.label.as_deref() == Some("Expand file")
                })
                .unwrap();
            click(&mut rt, &toggle.path);
            assert!(
                !rt.state.live.as_ref().unwrap().patches[&owner]
                    .diff
                    .collapsed(0)
            );
        }
    }
}

#[test]
fn inline_patch_navigation_copy_and_selection_survive_theme_changes() {
    use rune_kit::diff::{LineRange, LineRef, Side};
    let mut rt = design_runtime("patch-multi", (1280.0, 1000.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let owner = (0, "opencode-tool-patch".to_owned());
    let view = format!("tool-{}", crate::code_view::source_key("0", &owner.1));
    let draft = rt.state.live.as_ref().unwrap().drafts[0].text.clone();
    // Three two-line edits now fit exactly. Add a fourth to exercise scrolling.
    rt.update(|s, _| {
        let entry = s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .entries
            .iter_mut()
            .find(|entry| entry.id == owner.1)
            .unwrap();
        let mut input: serde_json::Value = serde_json::from_str(&entry.input).unwrap();
        let patch = input["patch"].as_str().unwrap();
        input["patch"] =
            format!("{patch}--- a/src/ui.rs\n+++ b/src/ui.rs\n@@ -1 +1 @@\n-old();\n+new();\n")
                .into();
        entry.input = input.to_string();
    });
    advance(&mut rt, 0.4);
    click(&mut rt, &view);
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .patches
            .get_mut(&owner)
            .unwrap()
            .diff
            .set_selection(Some(LineRange::line(1, LineRef::new(Side::New, 1))));
    });
    key(&mut rt, Key::Text("]".into()), Mods::default());
    advance(&mut rt, 0.3);
    let selection = rt.state.live.as_ref().unwrap().patches[&owner]
        .diff
        .selection()
        .unwrap();
    assert_eq!(selection.file, 1);
    assert!(element(&rt, "df1").scrolled[1] > 0.0);
    for (family, _) in crate::theme::FAMILIES {
        for dark in [false, true] {
            rt.update(|s, _| {
                let p = &mut s.live.as_mut().unwrap().app.preferences;
                p.theme = if dark { "dark" } else { "light" }.into();
                p.theme_family = family.into();
                p.accent_color = "theme".into();
            });
            advance(&mut rt, 0.8);
            let palette = crate::theme::appearance(dark, family, "theme");
            assert_eq!(element(&rt, &view).fill, palette.c.surface_base);
            let selected =
                rune_kit::over(crate::theme::selection(&palette), palette.c.surface_base);
            assert!(
                rt.elements().iter().any(|e| {
                    !e.exiting && e.path.contains(&view) && e.fill == selected && e.visible[3] > 0.
                }),
                "{family} dark={dark}: selected line"
            );
            let header = rt
                .elements()
                .into_iter()
                .find(|e| {
                    !e.exiting
                        && e.path.contains(&view)
                        && e.role == "heading"
                        && e.visible[3] > 0.0
                })
                .unwrap();
            assert_eq!(header.fill, palette.c.layer_01);
            assert_eq!(header.rect[3], 32.);
            assert_eq!(
                rt.state.live.as_ref().unwrap().patches[&owner]
                    .diff
                    .selection(),
                Some(selection)
            );
        }
    }
    key(
        &mut rt,
        Key::Command('c'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(clipboard.text().unwrap().contains("MAX_HEIGHT"));
    key(&mut rt, Key::Escape, Mods::default());
    assert!(
        rt.state.live.as_ref().unwrap().patches[&owner]
            .diff
            .selection()
            .is_none()
    );
    let copy = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.path.contains(&view)
                && e.label.as_deref() == Some("Copy patch")
                && e.visible[3] > 0.0
        })
        .unwrap();
    click(&mut rt, &copy.path);
    let patch = clipboard.text().unwrap();
    assert!(patch.contains("--- a/src/session.rs") && patch.contains("--- a/src/theme.rs"));
    click(&mut rt, "tool-details-0-opencode-tool-patch");
    assert!(rt.state.live.as_ref().unwrap().expanded.contains(&owner));
    click(&mut rt, "tool-0-opencode-tool-patch");
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .collapsed_patches
            .contains(&owner)
    );
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("src/session.rs, src/composer.rs, src/theme.rs"))
    }));
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, draft);
    click(&mut rt, "tool-0-opencode-tool-patch");
    advance(&mut rt, 0.4);
    rt.update(|_, tx| tx.scroll_to_y(format!("{view}/scroll"), 0.0));
    advance(&mut rt, 0.2);
    click(&mut rt, "open-patch-file-0-opencode-tool-patch-0");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/projects/caelum"]
            .selected_file
            .as_deref(),
        Some("src/session.rs")
    );
    assert!(rt.state.inspector.is_open());
}

#[test]
fn code_mode_calls_render_as_code_rows_with_code_details() {
    let _fonts = rune::text::with_families("Inter", "Inter");
    let mut rt = design_runtime("tools-collapsed", (800.0, 620.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let script = "const hits = search({namespace: \"caelum\"});\nreturn hits.items;";
    rt.update(|s, _| {
        let entry = s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .entries
            .iter_mut()
            .find(|e| e.id == "opencode-tool-run")
            .unwrap();
        entry.name = "execute".into();
        entry.input = serde_json::json!({ "code": script }).to_string();
    });
    click(&mut rt, "live-work-fold-opencode-work-reasoning-0");
    advance(&mut rt, 0.4);
    let header = element(&rt, "tool-0-opencode-tool-run");
    assert_eq!(
        header.label.as_deref(),
        Some("Code const hits = search({namespace: …")
    );
    click(&mut rt, "tool-0-opencode-tool-run");
    advance(&mut rt, 0.3);
    assert!(
        rt.find("tool-output-0-opencode-tool-run-Code-text")
            .is_some()
    );
    let copy = element(&rt, "tool-output-0-opencode-tool-run-Code-copy");
    assert_eq!(copy.label.as_deref(), Some("Copy code"));
    click(&mut rt, "tool-output-0-opencode-tool-run-Code-copy");
    assert_eq!(clipboard.text().unwrap().as_str(), script);
}
