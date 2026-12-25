use super::*;

const LIST: &str = "subagents-tab-list";
const LAYOUT: &str = "subagent-drawer-row-0-opencode-tool-layout";
const CHECKS: &str = "subagent-drawer-row-0-opencode-tool-checks";
const LAYOUT_TAB: &str = "subagent-tab-0-opencode-tool-layout";
const CHECKS_TAB: &str = "subagent-tab-0-opencode-tool-checks";
const SCROLL: &str = "subagent-detail-scroll";
const PROMPT: &str = "subagent-detail-prompt";
const FOOTER: &str = "subagent-detail-footer";

fn contents(rt: &Runtime<Workspace>, key: &str) -> String {
    let path = element(rt, key).path;
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&path))
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn pane(size: (f32, f32)) -> Runtime<Workspace> {
    let mut rt = design_runtime("", size);
    rt.update(|s, _| crate::subagents::pane_scene(s));
    advance(&mut rt, 0.3);
    rt
}

#[test]
fn completed_tasks_use_the_whole_pane_and_keep_their_tabs() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    for size in [(800., 620.), (1280., 1000.)] {
        let mut rt = pane(size);
        assert_small_list(&rt, "2 done · 2 subagents");
        assert!(rt.find("subagent-drawer-stop-all").is_none());
        assert!(rt.find(LAYOUT_TAB).is_none());
        let pane = element(&rt, "workspace-route").rect;
        let footer = element(&rt, "subagents-summary").rect;
        assert!(pane[1] + pane[3] - footer[1] - footer[3] < 20.);
        assert!(element(&rt, "subagents-scroll").visible[3] > pane[3] - 120.);
        let first = contents(&rt, LAYOUT);
        assert!(
            first.contains("GPT-5.4 · The desktop app lives in apps/desktop"),
            "{first}"
        );
        assert!(first.contains("13s") && first.contains("just now"));
        let second = contents(&rt, CHECKS);
        assert!(
            second.contains("Claude Sonnet 4.6 · Run make check"),
            "{second}"
        );
        assert!(second.contains("5s") && second.contains("2m"));
        for row in [LAYOUT, CHECKS] {
            let text = contents(&rt, row);
            assert!(!text.contains(['<', '>', '`']) && !text.contains("Completed"));
            assert_eq!(
                status_dot(&rt, row),
                Some(crate::theme::kit(true).c.success.fg)
            );
        }

        click(&mut rt, LAYOUT);
        assert!(rt.find("subagents-scroll").is_none());
        assert!(rt.find("subagents-summary").is_none());
        assert_eq!(element(&rt, LAYOUT_TAB).role, "tab");
        assert_eq!(element(&rt, LAYOUT_TAB).fill, rune::Color::TRANSPARENT);
        assert!(element(&rt, SCROLL).visible[3] > pane[3] - 140.);
        let detail = contents(&rt, SCROLL);
        assert!(detail.contains("From event to screen"), "{detail}");
        assert!(detail.contains("Both the desktop app and the CLI use it."));
        assert!(!detail.contains("###") && !detail.contains('`'));
        assert_eq!(contents(&rt, FOOTER), "GPT-5.4\nCompleted in 13s");
        let dock = element(&rt, FOOTER).rect;
        assert!(pane[1] + pane[3] - dock[1] - dock[3] < 20.);
        click(&mut rt, "subagent-detail-back");
        assert_small_list(&rt, "2 done · 2 subagents");
        click(&mut rt, CHECKS);
        let recorded = contents(&rt, SCROLL);
        assert!(
            recorded.contains("make check") && recorded.contains("Workflow"),
            "{recorded}"
        );
        assert!(!recorded.contains("task_result") && !recorded.contains(['#', '`']));
        assert_eq!(contents(&rt, FOOTER), "Claude Sonnet 4.6\nCompleted in 5s");
        for key in [LAYOUT_TAB, CHECKS_TAB] {
            let tab = element(&rt, key);
            assert!(tab.visible[2] >= tab.rect[2] - 1., "{tab:?}");
        }
        click(&mut rt, LAYOUT_TAB);
        assert!(rt.find("subagent-detail-0-opencode-tool-layout").is_some());
        click(&mut rt, &format!("close-{LAYOUT_TAB}"));
        assert_small_list(&rt, "2 done · 2 subagents");
        assert!(rt.find(LAYOUT_TAB).is_none());
        click(&mut rt, CHECKS_TAB);
        click(&mut rt, &format!("close-{CHECKS_TAB}"));
        assert!(rt.find(CHECKS_TAB).is_none());
        assert_eq!(live::live(&rt.state).app.selected, Some(0));
        assert_small_list(&rt, "2 done · 2 subagents");
    }
}

#[test]
fn delegated_prompt_and_grouped_work_expand_independently() {
    let mut rt = pane((800., 620.));
    click(&mut rt, LAYOUT);
    let fold = "subagent-work-fold-opencode-tool-manifest";
    let last_line = "Return a short guide with links to the relevant files.";
    assert_eq!(element(&rt, PROMPT).expanded, Some(false));
    assert!(contents(&rt, PROMPT).contains("Find the desktop entry point"));
    assert!(!contents(&rt, SCROLL).contains(last_line));
    assert_eq!(element(&rt, fold).expanded, Some(false));
    click(&mut rt, PROMPT);
    assert_eq!(element(&rt, PROMPT).expanded, Some(true));
    assert_eq!(contents(&rt, SCROLL).matches(last_line).count(), 1);
    click(&mut rt, LIST);
    click(&mut rt, CHECKS);
    assert_eq!(element(&rt, PROMPT).expanded, Some(false));
    click(&mut rt, LAYOUT_TAB);
    assert_eq!(element(&rt, PROMPT).expanded, Some(true));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, PROMPT).expanded, Some(false));
    click(&mut rt, PROMPT);
    click(&mut rt, PROMPT);
    assert!(!contents(&rt, SCROLL).contains(last_line));

    let child = live::live(&rt.state)
        .app
        .subagent_session(0, "ses_layout")
        .unwrap();
    let read = format!("tool-{child}-opencode-tool-manifest");
    assert!(rt.find(&read).is_none());
    click(&mut rt, fold);
    assert!(rt.find(&read).is_some());
    assert!(contents(&rt, SCROLL).contains("Cargo.toml"));
    click(&mut rt, fold);
    assert!(rt.find(&read).is_none());
    assert_eq!(live::live(&rt.state).app.selected, Some(0));
}

#[test]
fn transcript_and_recorded_links_open_files_in_their_own_sessions() {
    for (task, path) in [(LAYOUT, "apps/desktop/src/main.rs"), (CHECKS, "Makefile")] {
        let mut rt = pane((1280., 1000.));
        click(&mut rt, task);
        let app = &live::live(&rt.state).app;
        let owner = if task == LAYOUT {
            app.subagent_session(0, "ses_layout").unwrap()
        } else {
            0
        };
        assert_eq!(element(&rt, path).role, "link");
        click(&mut rt, path);
        let l = live::live(&rt.state);
        let project = &l.app.sessions[owner].scope.project;
        assert_eq!(l.app.selected, Some(owner));
        assert_eq!(l.panels.inspector, crate::panels::Screen::Files);
        assert_eq!(
            l.app.services.checkouts[project].selected_file.as_deref(),
            Some(path)
        );
    }
}

#[test]
fn a_reused_child_keeps_the_earlier_launch_report() {
    let mut rt = pane((800., 620.));
    rt.update(|s, _| {
        let entries = &mut live::live_mut(s).app.sessions[0].conversation.entries;
        let layout = entries.last_mut().unwrap();
        let mut follow_up = layout.clone();
        follow_up.id = "opencode-tool-follow-up".into();
        layout.output =
            "<task_result>### First pass\n\nUse `Vec<Entry>` for history.</task_result>".into();
        entries.push(follow_up);
    });
    advance(&mut rt, 0.2);
    click(&mut rt, LAYOUT);
    let first = contents(&rt, SCROLL);
    assert!(
        first.contains("First pass") && first.contains("Vec<Entry>"),
        "{first}"
    );
    assert!(!first.contains("From event to screen"));
    click(&mut rt, LIST);
    click(&mut rt, "subagent-drawer-row-0-opencode-tool-follow-up");
    assert!(contents(&rt, SCROLL).contains("From event to screen"));
}

#[test]
fn waiting_rows_surface_the_request_and_respond_in_the_child() {
    let mut rt = fixture((800., 620.), "running");
    let question = "Keep offline retries?";
    rt.update(|s, _| {
        live::live_mut(s).apply(Event::Questions(vec![caelum_protocol::QuestionPrompt {
            provider: "opencode".into(),
            project_path: "/project".into(),
            session_id: "ses_explore".into(),
            request_id: "retry".into(),
            title: question.into(),
            fields: vec![],
        }]));
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "subagents-composer-inspect");
    let row = "subagent-drawer-row-0-opencode-tool-explore";
    assert_small_list(&rt, "1 waiting · 1 subagent");
    assert_eq!(
        status_dot(&rt, row),
        Some(crate::theme::kit(true).c.warning.fg)
    );
    assert!(contents(&rt, row).contains(question));
    click(&mut rt, row);
    let detail = contents(&rt, "subagent-detail-0-opencode-tool-explore");
    assert!(detail.contains("Waiting for input") && detail.contains(question));
    assert!(rt.find("subagent-detail-stop").is_some());
    click(&mut rt, "subagent-detail-respond");
    let l = live::live(&rt.state);
    assert_eq!(l.app.selected, l.app.subagent_session(0, "ses_explore"));
    assert!(l.panels.overlay().is_none());
}

#[test]
fn failed_launch_shows_a_clean_report_and_no_stop_action() {
    let mut rt = fixture((800., 620.), "running");
    click(&mut rt, "subagents-composer-inspect");
    provider_event(
        &mut rt,
        "ses_parent",
        "session.synthetic",
        caelum_core::application::presentation::now(),
        json!({"metadata":{"source":"subagent","childID":"ses_explore","state":"error"},
            "text":"<background-result description=\"A > B\" state=\"error\">The **router** timed out.</background-result>"}),
    );
    advance(&mut rt, 0.3); // Let the running spinner settle into the failure dot.
    let row = "subagent-drawer-row-0-opencode-tool-explore";
    assert_small_list(&rt, "1 failed · 1 subagent");
    assert_eq!(
        status_dot(&rt, row),
        Some(crate::theme::kit(true).c.danger.fg)
    );
    assert!(rt.find("subagent-drawer-stop-all").is_none());
    let hint = contents(&rt, row);
    assert!(hint.contains("The router timed out."), "{hint}");
    assert!(!hint.contains(['<', '>', '*']) && !hint.contains("Failed"));
    click(&mut rt, row);
    assert!(rt.find("subagent-detail-stop").is_none());
    let report = contents(&rt, SCROLL);
    assert!(
        report.starts_with("Error") && report.contains("The router timed out."),
        "{report}"
    );
    assert!(!report.contains("background-result"));
}

#[test]
fn overflow_keeps_the_list_and_the_selected_tab_reachable() {
    let mut rt = fixture((1280., 900.), "mixed");
    rt.update(|s, _| s.detail_inspector.set_width(s.detail_inspector.min_width()));
    click(&mut rt, "subagents-composer-inspect");
    for i in [6, 5, 4] {
        let id = format!("subagent-drawer-row-0-opencode-tool-review-{i}");
        click(&mut rt, &id);
        advance(&mut rt, 0.4);
        let close = element(
            &rt,
            &format!("close-subagent-tab-0-opencode-tool-review-{i}"),
        );
        assert!(close.visible[2] >= close.rect[2] - 1., "{close:?}");
        click(&mut rt, LIST);
    }
    key(&mut rt, Key::Right, Mods::default());
    advance(&mut rt, 0.4);
    let selected = element(&rt, "subagent-tab-0-opencode-tool-review-6");
    assert!(selected.focused && selected.visible[2] >= selected.rect[2] - 1.);
    assert!(
        rt.find("subagent-detail-0-opencode-tool-review-6")
            .is_some()
    );
    assert!(rt.find(LIST).is_some());
}

#[test]
fn six_tasks_enable_search_and_active_filters_survive_a_shrinking_list() {
    let mut rt = fixture((800., 620.), "mixed");
    rt.update(|s, _| {
        live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .truncate(7)
    });
    click(&mut rt, "subagents-composer-inspect");
    assert_drawer_counts(&rt, 0, 5, 1);
    let first = "subagent-drawer-row-0-opencode-tool-explore";
    click(&mut rt, "subagent-filter-running");
    assert!(rt.find(first).is_none());
    fill(&mut rt, "subagent-search", "no-match-xyz");
    rt.update(|s, _| {
        live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .truncate(6)
    });
    advance(&mut rt, 0.2);
    assert!(contents(&rt, "subagents-scroll").contains("No matching subagents"));
    click(&mut rt, "subagent-filter-all");
    assert!(rt.find(first).is_none());
    fill(&mut rt, "subagent-search", "MAP request");
    click(&mut rt, first);
    assert!(rt.find("subagent-search").is_none());
    click(&mut rt, LIST);
    assert!(rt.find(first).is_some());
    assert!(
        rt.find("subagent-drawer-row-0-opencode-tool-review-0")
            .is_none()
    );
    click(&mut rt, "subagent-filter-completed");
    click(&mut rt, "subagent-search-clear");
    assert!(rt.find("subagent-search").is_some());
    click(&mut rt, "subagent-filter-all");
    assert_small_list(&rt, "4 running · 1 done · 5 subagents");
}

#[test]
fn streamed_text_replaces_the_live_hint_without_exposing_provider_markup() {
    let mut rt = fixture((800., 620.), "running");
    click(&mut rt, "subagents-composer-inspect");
    let row = "subagent-drawer-row-0-opencode-tool-explore";
    click(&mut rt, row);
    click(&mut rt, LIST);
    let delta = |text: &str| {
        Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: "/project".into(),
            event_type: "session.text.delta".into(),
            data: json!({"sessionID":"ses_explore","assistantMessageID":"progress","delta":text,"_created":1000}),
            id: None,
            created: Some(1000),
            location: None,
        })
    };
    rt.update(|s, _| {
        assert!(live::live_mut(s).apply_events([delta("<result id=\"hidden\">Read ")]));
        assert!(live::live_mut(s).apply_events([delta("**café**.</result><partial")]));
    });
    advance(&mut rt, 0.1);
    let hint = contents(&rt, row);
    assert!(hint.contains("Read café."), "{hint}");
    assert!(
        !hint.contains(['<', '>', '*']) && !hint.contains("hidden"),
        "{hint}"
    );
    click(&mut rt, row);
    rt.update(|s, _| {
        let l = live::live_mut(s);
        l.apply_events([delta(&format!("> {}", "progress ".repeat(30)))]);
        assert!(l.apply_events([delta("Last line.")]));
    });
    advance(&mut rt, 0.1);
    assert!(contents(&rt, SCROLL).contains("Last line."));
    assert!(contents(&rt, FOOTER).contains("Running · "));
    rt.update(|s, _| {
        live::live_mut(s).apply_events([delta(&"\n\nNext paragraph.".repeat(48))]);
    });
    advance(&mut rt, 0.5);
    assert_eq!(rt.scroll_at_bottom(SCROLL), Some(true));
    let (x, y) = rt.find(SCROLL).unwrap();
    rt.wheel(x, y, 240.);
    advance(&mut rt, 0.3);
    assert_eq!(rt.scroll_at_bottom(SCROLL), Some(false));
    let end = "subagent-detail-end";
    assert_eq!(element(&rt, end).label.as_deref(), Some("Scroll to end"));
    rt.update(|s, _| {
        live::live_mut(s).apply_events([delta("\n\n**Finished** tracing.")]);
    });
    advance(&mut rt, 0.3);
    assert_eq!(rt.scroll_at_bottom(SCROLL), Some(false));
    click(&mut rt, end);
    advance(&mut rt, 0.5);
    assert_eq!(rt.scroll_at_bottom(SCROLL), Some(true));
    assert!(rt.find(end).is_none());
    assert!(contents(&rt, SCROLL).contains("Finished tracing."));
}
