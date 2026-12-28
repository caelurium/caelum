use super::*;
use crate::live::live;

fn visible_text(rt: &Runtime<Workspace>, text: &str) -> bool {
    rt.elements().iter().any(|element| {
        !element.exiting
            && element.visible[2] > 0.0
            && element.visible[3] > 0.0
            && element
                .text
                .as_deref()
                .is_some_and(|value| value.contains(text))
    })
}

fn fold_button(rt: &Runtime<Workspace>) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| {
            !element.exiting
                && element.role == "button"
                && element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("live-work-fold-"))
        })
        .expect("folded work disclosure")
}

#[test]
fn codex_work_folds_into_one_disclosure_and_reveals_readable_steps_and_mcp_arguments() {
    let mut rt = design_runtime("work-fold-codex", (1280., 1000.));
    let group = fold_button(&rt);
    assert_eq!(group.label.as_deref(), Some("12 reads · 4 tool calls"));
    assert_eq!(group.expanded, Some(false));
    assert!(visible_text(&rt, "Running cargo test"));
    assert!(rt.find("tool-0-codex-list").is_none());
    assert!(rt.find("tool-0-codex-verify").is_none());

    let key = group.key.unwrap();
    click(&mut rt, &key);
    advance(&mut rt, 0.4);
    for (id, heading) in [
        ("list", "Search src"),
        ("search", "Search retry"),
        ("image", "Read assets/timer.png"),
        ("web", "Search Rust timer resolution"),
        ("mcp", "MCP docs/lookup"),
        ("git", "Run git status"),
        ("lib", "Read src/lib.rs"),
        ("verify", "Run cargo test"),
    ] {
        let row = element(&rt, &format!("tool-0-codex-{id}"));
        assert_eq!(row.label.as_deref(), Some(heading));
    }
    assert!(!visible_text(&rt, "/bin/"));
    assert!(!visible_text(&rt, "Instant"));
    click(&mut rt, "tool-0-codex-mcp");
    advance(&mut rt, 0.3);
    assert!(visible_text(&rt, "Arguments"));
    assert!(visible_text(&rt, "Instant"));
    assert!(visible_text(&rt, "Monotonically nondecreasing clock."));
    click(&mut rt, &key);
    advance(&mut rt, 0.3);
    assert!(!visible_text(&rt, "Instant"));
    assert_eq!(fold_button(&rt).expanded, Some(false));
}

#[test]
fn narrow_fetch_steps_share_a_fold_and_copy_the_complete_url_and_markdown() {
    let mut rt = design_runtime("work-fold-fetch", (800., 620.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let group = fold_button(&rt);
    assert_eq!(group.label.as_deref(), Some("1 read · 3 fetches"));
    assert_eq!(group.expanded, Some(false));
    assert!(visible_text(&rt, "1 failed"));
    assert_eq!(
        element(&rt, "running-step").text.as_deref(),
        Some("Fetching docs.rs/tokio/latest/tokio/time/fn.sleep.html")
    );
    assert!(!element(&rt, "running-time").text_cut);
    let docs = "tool-0-opencode-tool-docs";
    let group = group.key.unwrap();
    assert!(rt.find(docs).is_none());
    click(&mut rt, &group);
    advance(&mut rt, 0.4);
    assert_eq!(
        element(&rt, docs).label.as_deref(),
        Some("Fetch docs.rs/tokio/latest/tokio")
    );
    assert_eq!(
        element(&rt, "tool-0-opencode-tool-guide")
            .description
            .as_deref(),
        Some("Failed")
    );
    assert!(visible_text(&rt, "Fetching") && !visible_text(&rt, "filter-crate"));
    click(&mut rt, docs);
    advance(&mut rt, 0.4);
    let url = "https://docs.rs/tokio/latest/tokio/?search=tokio%3A%3Atime%3A%3Asleep&filter-crate=tokio#modules";
    let target = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some(url))
        .unwrap();
    let copy = "copy-fetch-url-0-opencode-tool-docs";
    assert!(target.visible[3] >= target.rect[3] - 1.);
    assert!(!target.text_cut && target.rect[0] + target.rect[2] <= element(&rt, copy).rect[0]);
    assert!(visible_text(&rt, "HTTP 200") && visible_text(&rt, "Timers"));
    assert!(!visible_text(&rt, "## Timers"));
    click(&mut rt, copy);
    assert_eq!(clipboard.text().unwrap().as_str(), url);
    click(&mut rt, "tool-output-0-opencode-tool-docs-Output-copy");
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        "## Timers\n\nUse `sleep` for a single delay. **Intervals** track a recurring schedule."
    );
    click(&mut rt, &group);
    advance(&mut rt, 0.3);
    assert!(!visible_text(&rt, "filter-crate") && rt.find(copy).is_none());
}

#[test]
fn narrow_codex_fold_tracks_the_running_action_across_completions() {
    use caelum_core::application::Provider;
    use serde_json::json;

    let mut rt = design_runtime("work-fold-codex", (800., 620.));
    let anchor = fold_button(&rt).key.unwrap();
    let mut previous = "verify";
    for (id, action, expected, counts) in [
        (
            "read",
            json!({"type":"read","path":"src/main.rs"}),
            "Reading src/main.rs",
            "13 reads · 4 tool calls",
        ),
        (
            "searching",
            json!({"type":"search","query":"retry"}),
            "Searching retry",
            "14 reads · 4 tool calls",
        ),
        (
            "listing",
            json!({"type":"listFiles","path":"tests"}),
            "Searching tests",
            "15 reads · 4 tool calls",
        ),
        (
            "check",
            json!({"type":"unknown"}),
            "Running git status",
            "15 reads · 5 tool calls",
        ),
    ] {
        rt.update(|s, _| {
            let c = &mut crate::live::live_mut(s).app.sessions[0].conversation;
            c.apply(Provider::Codex, "item/completed", &json!({
                "item":{"id":previous,"type":"commandExecution","exitCode":0}
            }));
            c.apply(Provider::Codex, "item/started", &json!({
                "item":{"id":id,"type":"commandExecution","command":"sh -c 'git status'","commandActions":[action]}
            }));
        });
        advance(&mut rt, 0.2);
        let group = element(&rt, &anchor);
        assert_eq!(group.label.as_deref(), Some(counts));
        assert_eq!(group.expanded, Some(false));
        let step = element(&rt, "running-step");
        assert_eq!(step.text.as_deref(), Some(expected));
        assert!(step.visible[2] > 0. && !element(&rt, "running-time").text_cut);
        previous = id;
    }
    rt.update(|s, _| {
        let c = &mut crate::live::live_mut(s).app.sessions[0].conversation;
        c.apply(
            Provider::Codex,
            "item/completed",
            &json!({
                "item":{"id":previous,"type":"commandExecution","exitCode":0}
            }),
        );
        c.apply(Provider::Codex, "turn/completed", &json!({}));
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, &anchor).label.as_deref(),
        Some("15 reads · 5 tool calls")
    );
    assert!(rt.find("running-step").is_none());
}

#[test]
fn codex_review_statuses_and_plan_body_are_readable_without_raw_tool_rows() {
    use caelum_core::application::Provider;
    let mut rt = design_runtime("empty", (800., 620.));
    rt.update(|s, _| {
        let session = &mut crate::live::live_mut(s).app.sessions[0];
        session.scope.provider = Provider::Codex;
        session.conversation.history(Provider::Codex, &[serde_json::json!({
            "status":"completed","items":[
                {"id":"enter","type":"enteredReviewMode","review":"Pending changes"},
                {"id":"plan","type":"plan","text":"# Review timer\n\nCheck the retry boundary."},
                {"id":"exit","type":"exitedReviewMode","review":"No issues"}
            ]
        })], false);
    });
    advance(&mut rt, 0.4);
    assert!(visible_text(&rt, "Entered review mode · Pending changes"));
    assert!(visible_text(&rt, "Exited review mode · No issues"));
    assert!(rt.find("tool-0-codex-enter").is_none());
    let plan = "tool-0-codex-plan";
    assert_eq!(
        element(&rt, plan).label.as_deref(),
        Some("Plan Review timer")
    );
    assert!(!visible_text(&rt, "Check the retry boundary."));
    click(&mut rt, plan);
    advance(&mut rt, 0.4);
    assert!(visible_text(&rt, "Check the retry boundary."));
}

#[test]
fn completed_work_collapses_and_toggles_in_both_directions() {
    let mut rt = design_runtime("work-fold", (1280.0, 1000.0));
    let button = fold_button(&rt);
    assert_eq!(
        button.label.as_deref(),
        Some("1 thought · 1 read · 2 tool calls")
    );
    assert!(visible_text(&rt, "1m 13s"));
    assert!(!visible_text(&rt, "failed"));
    assert_eq!(button.expanded, Some(false));
    let key = button.key.clone().unwrap();
    let before = button.rect[1];
    assert!(rt.find("tool-0-opencode-tool-read").is_none());
    assert!(rt.find("tool-0-opencode-tool-run").is_none());
    assert!(rt.find("tool-0-opencode-tool-patch").is_none());

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(true));
    assert!(
        (element(&rt, &key).rect[1] - before).abs() < 2.0,
        "expanding keeps the disclosure in place"
    );
    for tool in ["read", "run", "patch"] {
        assert!(
            rt.find(&format!("tool-0-opencode-tool-{tool}")).is_some(),
            "{tool} should be revealed"
        );
    }

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(false));
    assert!(rt.find("tool-0-opencode-tool-read").is_none());
    assert!(rt.find("tool-0-opencode-tool-run").is_none());
    assert!(rt.find("tool-0-opencode-tool-patch").is_none());
    assert_eq!(fold_button(&rt).key.as_deref(), Some(key.as_str()));
}

#[test]
fn hovering_the_whole_disclosure_highlights_only_its_own_controls() {
    let mut rt = design_runtime("work-fold-expanded", (1280., 1000.));
    let group = fold_button(&rt);
    let counts = |rt: &Runtime<Workspace>| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.starts_with(&group.path) && e.text == group.label)
            .unwrap()
            .text_color
    };
    let icon = "tool-icon-0-opencode-tool-read";
    let muted = counts(&rt);
    let idle = element(&rt, icon).text_color;

    // Aim at the space between the counts and duration, well past the chevron.
    let [x, y, w, h] = group.rect;
    rt.pointer_move(x + w * 0.75, y + h / 2.);
    advance(&mut rt, 1.);
    let highlighted = counts(&rt);
    assert_ne!(highlighted, muted);
    assert_eq!(element(&rt, icon).text_color, idle);
    assert!(rt.help_tooltip().is_none());

    let (x, y) = rt.find("tool-0-opencode-tool-read").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 1.);
    assert_eq!(counts(&rt), muted);
    assert_ne!(element(&rt, icon).text_color, idle);
    assert!(rt.help_tooltip().is_none());

    rt.pointer_move(0., 0.);
    rt.update(|_, tx| tx.focus(group.key.as_ref().unwrap(), true));
    advance(&mut rt, 0.3);
    assert!(fold_button(&rt).focus_visible);
    assert_eq!(counts(&rt), highlighted);
}

#[test]
fn opening_a_step_keeps_the_disclosure_and_collapsing_it_hides_details() {
    let mut rt = design_runtime("work-fold", (1280.0, 1000.0));
    let key = fold_button(&rt).key.unwrap();
    click(&mut rt, &key);
    advance(&mut rt, 0.4);
    click(&mut rt, "tool-0-opencode-tool-read");
    assert_eq!(
        element(&rt, "tool-0-opencode-tool-read").expanded,
        Some(true)
    );
    assert_eq!(element(&rt, &key).expanded, Some(true));

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(false));
    assert!(rt.find("tool-0-opencode-tool-read").is_none());
    assert!(
        !rt.state
            .live
            .as_ref()
            .unwrap()
            .expanded
            .contains(&(0, "opencode-tool-read".into()))
    );
}

#[test]
fn pre_expanded_work_can_collapse_without_losing_its_disclosure() {
    let mut rt = design_runtime("work-fold-expanded", (1280.0, 1000.0));
    let key = fold_button(&rt).key.unwrap();
    assert_eq!(element(&rt, &key).expanded, Some(true));
    assert!(rt.find("tool-0-opencode-tool-run").is_some());

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(false));
    assert!(rt.find("tool-0-opencode-tool-run").is_none());
}

#[test]
fn live_groups_reveal_running_work_on_demand_and_keep_focus_on_completion() {
    use caelum_core::application::Provider;
    let mut rt = design_runtime("work-fold-live", (800., 620.));
    let button = fold_button(&rt);
    let anchor = button.key.unwrap();
    assert_eq!(
        button.label.as_deref(),
        Some("1 thought · 2 reads · 3 tool calls")
    );
    assert!(button.description.as_deref().is_some_and(|description| {
        description.starts_with("Running cargo test --workspace · ")
            && description.ends_with("s · Show 6 steps")
    }));
    assert!(visible_text(&rt, "Running cargo test --workspace"));
    assert!(!element(&rt, "running-time").text_cut);
    assert_eq!(button.expanded, Some(false));
    for tool in ["read", "test", "run", "patch", "verify"] {
        assert!(rt.find(&format!("tool-0-opencode-tool-{tool}")).is_none());
    }
    assert!(!visible_text(&rt, "Running retry tests"));

    rt.update(|_, tx| tx.focus(&anchor, true));
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, &anchor).expanded, Some(true));
    assert!(element(&rt, &anchor).focused);
    assert!(element(&rt, "tool-0-opencode-tool-read").rect[0] > button.rect[0]);
    let running = "tool-0-opencode-tool-verify";
    assert_eq!(
        element(&rt, running).description.as_deref(),
        Some("Running")
    );
    rt.update(|s, _| {
        let c = &mut s.live.as_mut().unwrap().app.sessions[0].conversation;
        c.apply(
            Provider::OpenCode,
            "session.tool.success",
            &serde_json::json!({"id":"verify","name":"bash","_created":86000,"output":"Passed"}),
        );
    });
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, &anchor).label, button.label);
    assert!(visible_text(&rt, "1m 25s"));
    assert!(rt.find("running-time").is_none());
    assert_eq!(element(&rt, &anchor).expanded, Some(true));
    assert!(element(&rt, &anchor).focused);
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, &anchor).expanded, Some(false));
    assert!(rt.find(running).is_none());

    choose_workspace_action(&mut rt, "Peaceful mode");
    advance(&mut rt, 0.3);
    assert!(rt.find(&anchor).is_none());
    choose_workspace_action(&mut rt, "Peaceful mode");
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, &anchor).expanded, Some(false));
}

#[test]
fn long_running_commands_yield_to_counts_and_elapsed_time_in_a_narrow_pane() {
    let mut rt = design_runtime("work-fold-live", (800., 620.));
    rt.update(|s, _| {
        let entries = &mut s.live.as_mut().unwrap().app.sessions[0].conversation.entries;
        let step = entries.iter_mut().find(|e| e.id == "opencode-tool-verify").unwrap();
        step.input = serde_json::json!({"command": format!("cargo test --workspace -- {}", "abcde".repeat(20))}).to_string();
    });
    advance(&mut rt, 0.4);
    let group = fold_button(&rt);
    let label = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&group.path) && e.text == group.label)
        .unwrap();
    let action = element(&rt, "running-step");
    let time = element(&rt, "running-time");
    assert!(
        !label.text_cut && !time.text_cut && action.text_cut,
        "label {:?} {}, time {:?} {}, action {:?} {} {:?}",
        label.rect,
        label.text_cut,
        time.rect,
        time.text_cut,
        action.rect,
        action.text_cut,
        action.text
    );
    assert!(action.rect[2] > 72. && action.rect[0] + action.rect[2] <= time.rect[0]);
    assert!(time.rect[0] + time.rect[2] <= group.rect[0] + group.rect[2]);
    let (x, y) = rt.find("running-step").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 1.);
    assert_eq!(
        rt.help_tooltip().map(|(text, _)| text),
        action.text.as_deref()
    );
}

#[test]
fn collapsed_group_keeps_failed_calls_and_subsequent_work_together() {
    use caelum_core::application::Provider;
    use serde_json::json;

    let mut rt = design_runtime("work-fold-live", (800., 1000.));
    let group = fold_button(&rt);
    let anchor = group.key.unwrap();
    for (event, data, expected) in [
        (
            "session.tool.success",
            json!({"id":"verify","_created":86000}),
            "1 thought · 2 reads · 3 tool calls",
        ),
        (
            "session.tool.input.started",
            json!({"id":"next","name":"read"}),
            "1 thought · 3 reads · 3 tool calls",
        ),
        (
            "session.tool.called",
            json!({"id":"next","input":{"filePath":"src/new.rs"}}),
            "1 thought · 3 reads · 3 tool calls",
        ),
        (
            "session.tool.progress",
            json!({"id":"next","output":"Partial"}),
            "1 thought · 3 reads · 3 tool calls",
        ),
        (
            "session.tool.failed",
            json!({"id":"next","error":"File unavailable"}),
            "1 thought · 3 reads · 3 tool calls",
        ),
        (
            "session.tool.input.started",
            json!({"id":"retry","name":"bash"}),
            "1 thought · 3 reads · 4 tool calls",
        ),
    ] {
        rt.update(|s, _| {
            s.live.as_mut().unwrap().app.sessions[0].conversation.apply(
                Provider::OpenCode,
                event,
                &data,
            );
        });
        advance(&mut rt, 0.1);
        let current = element(&rt, &anchor);
        if event == "session.tool.called" {
            assert!(visible_text(&rt, "Reading src/new.rs"));
        }
        assert_eq!(current.label.as_deref(), Some(expected), "{event}");
        assert_eq!(current.expanded, Some(false));
        assert_eq!(current.rect, group.rect);
        assert!(rt.find("tool-0-opencode-tool-next").is_none());
    }
    click(&mut rt, &anchor);
    advance(&mut rt, 0.3);
    assert!(!visible_text(&rt, "File unavailable"));
    click(&mut rt, "tool-0-opencode-tool-next");
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "tool-0-opencode-tool-next").expanded,
        Some(true)
    );
    assert!(visible_text(&rt, "File unavailable"));
}

#[test]
fn appearance_switch_restores_individual_rows_independently_of_peaceful_mode() {
    let mut rt = design_runtime("work-fold", (800., 620.));
    let anchor = fold_button(&rt).key.unwrap();
    let tool = "tool-0-opencode-tool-read";
    for grouped in [false, true] {
        key(
            &mut rt,
            Key::Command(','),
            Mods {
                cmd: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.3);
        search_settings(&mut rt, "group tool calls");
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.5);
        assert!(element(&rt, "group-tool-calls-switch").focused);
        click(&mut rt, "group-tool-calls-switch");
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert_eq!(
            live(&rt.state).app.snapshot().preferences.group_tool_calls,
            grouped
        );
        assert_eq!(rt.find(&anchor).is_some(), grouped);
        assert_eq!(rt.find(tool).is_some(), !grouped);
        choose_workspace_action(&mut rt, "Peaceful mode");
        assert!(rt.find(&anchor).is_none() && rt.find(tool).is_none());
        choose_workspace_action(&mut rt, "Peaceful mode");
        advance(&mut rt, 0.3);
        assert_eq!(rt.find(tool).is_some(), !grouped);
    }
}

#[test]
fn failed_calls_keep_their_status_without_exposing_model_diagnostics() {
    let mut failed = design_runtime("work-fold-failed", (1280.0, 1000.0));
    assert_eq!(
        fold_button(&failed).label.as_deref(),
        Some("1 thought · 1 read · 3 tool calls")
    );
    assert!(visible_text(&failed, "59.0s"));
    assert!(visible_text(&failed, "2 failed"));
    assert!(
        fold_button(&failed)
            .description
            .unwrap()
            .contains("2 failed")
    );
    let search = "tool-0-opencode-tool-search";
    let run = "tool-0-opencode-tool-failed";
    assert!(failed.find(search).is_none() && failed.find(run).is_none());
    let anchor = fold_button(&failed).key.unwrap();
    click(&mut failed, &anchor);
    advance(&mut failed, 0.3);
    assert!(!visible_text(&failed, "2 failed"));
    for peaceful in [false, true] {
        if peaceful {
            choose_workspace_action(&mut failed, "Peaceful mode");
            advance(&mut failed, 0.4);
        }
        let row = element(&failed, search);
        assert_eq!(row.description.as_deref(), Some("Failed"));
        assert_eq!(row.expanded, None);
        assert!(!row.focusable);
        assert!(visible_text(&failed, "crates/caelum-core/src/application"));
        assert!(!visible_text(&failed, "Invalid regex pattern"));
        assert!(!visible_text(&failed, "tool.execution"));
        assert!(visible_text(&failed, "Failed · exit 101"));
        assert!(!visible_text(&failed, "The retry test failed"));
        click(&mut failed, run);
        advance(&mut failed, 0.3);
        assert!(visible_text(&failed, "The retry test failed"));
        assert!(visible_text(&failed, "17 passed; 1 failed"));
        click(&mut failed, run);
        advance(&mut failed, 0.3);
    }
}

fn assert_exit_only_failure(rt: &Runtime<Workspace>) {
    let entry = &live(&rt.state).app.sessions[0].conversation.entries;
    let run = entry
        .iter()
        .find(|entry| entry.id == "opencode-tool-run")
        .unwrap();
    assert_eq!(run.status(), "completed");
    assert!(run.error.is_empty());
    assert_eq!(run.metadata["exit"].as_i64(), Some(1));
    let header = element(rt, "tool-0-opencode-tool-run");
    assert_eq!(header.description.as_deref(), Some("Failed · exit 1"));
    assert_eq!(header.label.as_deref(), Some("Run python3 -c …"));
    assert!(header.rect[3] < 40.);
    assert!(visible_text(rt, "Failed · exit 1") && visible_text(rt, "48.0s"));
    assert!(
        rt.find("tool-output-0-opencode-tool-run-Command-text")
            .is_none()
    );
    assert!(!visible_text(rt, "17 passed; 1 failed"));
}

#[test]
fn exit_only_completed_tools_show_failure_details_and_output_in_both_modes() {
    let mut normal = design_runtime("work-fold-exit", (1280.0, 1000.0));
    let clipboard = rune::clipboard::memory();
    normal.use_clipboard(&clipboard);
    assert!(normal.find("tool-0-opencode-tool-run").is_none());
    assert!(visible_text(&normal, "1 failed"));
    let anchor = fold_button(&normal).key.unwrap();
    click(&mut normal, &anchor);
    advance(&mut normal, 0.3);
    assert_exit_only_failure(&normal);
    for tool in ["read", "run", "patch"] {
        assert!(
            normal
                .find(&format!("tool-0-opencode-tool-{tool}"))
                .is_some()
        );
    }
    click(&mut normal, "tool-0-opencode-tool-run");
    advance(&mut normal, 0.4);
    assert_eq!(
        element(&normal, "tool-0-opencode-tool-run").expanded,
        Some(true)
    );
    assert!(visible_text(&normal, "17 passed; 1 failed"));
    click(&mut normal, "tool-output-0-opencode-tool-run-Command-copy");
    let command = clipboard.text().unwrap();
    assert!(command.starts_with("python3 -c 'import subprocess\n"));
    assert!(command.ends_with("\nraise SystemExit(result.returncode)'"));

    let mut peaceful = design_runtime("work-fold-exit", (1280.0, 1000.0));
    choose_workspace_action(&mut peaceful, "Peaceful mode");
    advance(&mut peaceful, 0.4);
    assert!(live(&peaceful.state).app.preferences.peaceful_mode);
    assert!(peaceful.find("tool-0-opencode-tool-read").is_none());
    assert!(peaceful.find("tool-0-opencode-tool-patch").is_none());
    assert_exit_only_failure(&peaceful);
    click(&mut peaceful, "tool-0-opencode-tool-run");
    advance(&mut peaceful, 0.4);
    assert_eq!(
        element(&peaceful, "tool-0-opencode-tool-run").expanded,
        Some(true)
    );
    assert!(visible_text(&peaceful, "17 passed; 1 failed"));
}
