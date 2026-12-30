use super::*;

#[test]
fn skill_completion_inserts_the_id_in_home_and_conversation_without_sending() {
    use crate::live::{live, live_mut};
    use caelum_core::application::{Command, Event, Provider, Reply};
    for (scene, field, provider) in [
        ("composer-empty", "live-draft-0", Provider::OpenCode),
        ("composer-codex", "live-draft-0", Provider::Codex),
        ("composer-empty", "live-draft-0", Provider::Antigravity),
        ("home", "home-draft", Provider::OpenCode),
        ("home", "home-draft", Provider::Codex),
        ("home", "home-draft", Provider::Antigravity),
    ] {
        let mut rt = design_runtime(scene, (800., 620.));
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            if scene == "home" {
                app.home_set_provider(provider);
            } else {
                app.sessions[0].scope.provider = provider;
            }
        });
        fill(&mut rt, field, "café $rev");
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            let (id, _) = app
                .commands()
                .into_iter()
                .find(
                    |(_, cmd)| matches!(cmd, Command::Skills(scope) if scope.provider == provider),
                )
                .unwrap();
            app.apply(Event::Completed(
                id,
                Ok(Reply::Skills(vec![caelum_core::opencode::Skill {
                    id: "review".into(),
                    name: "Code Review".into(),
                    description: "Review changes".into(),
                }])),
            ));
        });
        advance(&mut rt, 0.2);
        assert_eq!(
            element(&rt, "completion-0").label.as_deref(),
            Some("$review")
        );
        key(&mut rt, Key::Enter, Mods::default());
        assert_eq!(
            crate::completion::editor(&rt.state).unwrap().text,
            "café $review "
        );
        assert!(!live(&rt.state).app.sessions.iter().any(|s| s.submitting()));
    }
}

#[test]
fn antigravity_session_command_updates_drive_the_menu_and_compaction() {
    use crate::live::{live, live_mut};
    use caelum_core::application::{Command, Event, Provider};
    let mut rt = design_runtime("composer-empty", (800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let session = &mut app.sessions[0];
        session.scope.provider = Provider::Antigravity;
        session.remote_id = Some("current".into());
        let project_path = session.scope.project.clone();
        app.apply(Event::Antigravity(caelum_protocol::AntigravityEvent {
            project_path,
            session_id: Some("current".into()),
            method: "available_commands_update".into(),
            params: serde_json::json!({"availableCommands":[{"name":"compact","description":"Summarize history"}]}),
        }));
        app.commands();
    });
    assert!(live(&rt.state).app.supports_compaction(0));
    fill(&mut rt, "live-draft-0", "/compac");
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.templates = caelum_core::templates::Catalog::Ready {
            target: caelum_core::templates::Target::Checkout(app.sessions[0].scope.project.clone()),
            items: vec![],
        };
    });
    assert_eq!(
        element(&rt, "completion-0").label.as_deref(),
        Some("/compact")
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| {
        matches!(c, Command::Send(key, text, ..) if key.scope.provider == Provider::Antigravity && text == "/compact")
    }));
}

#[test]
fn template_group_tab_and_arguments_use_the_editor_that_opened_the_menu() {
    use crate::live::{live, live_mut};
    use caelum_core::{
        application::{Command, Event, Reply, Task, TaskReply},
        remote::{Operation, Outcome},
        templates::Template,
    };
    for (scene, field) in [
        ("composer-empty", "live-draft-0"),
        ("home", "home-draft"),
        ("remote-model-draft", "remote-draft-checkout-example"),
    ] {
        let mut rt = design_runtime(scene, (800., 620.));
        if scene == "remote-model-draft" {
            crate::remote::scene(&mut rt.state, scene);
            advance(&mut rt, 0.2);
        }
        fill(&mut rt, field, "/expl");
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            let template = Template::parse(
                "explain".into(),
                "---\ndescription: Explain a change\nargument_hint: <topic>\n---\nExplain $1"
                    .into(),
            )
            .unwrap();
            let (id, reply) = app
                .commands()
                .into_iter()
                .find_map(|(id, c)| match c {
                    Command::Task(Task::Templates { .. }) => Some((
                        id,
                        Reply::Task(TaskReply::Templates(vec![template.clone()])),
                    )),
                    Command::Remote(Operation::Templates(_)) => Some((
                        id,
                        Reply::Remote(Outcome::Templates(vec![template.clone()])),
                    )),
                    _ => None,
                })
                .unwrap();
            app.apply(Event::Completed(id, Ok(reply)));
        });
        advance(&mut rt, 0.2);
        assert_eq!(
            element(&rt, "completion-0").label.as_deref(),
            Some("/explain"),
            "{scene}"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("<topic>") && e.visible[3] > 0.),
            "{scene}"
        );
        key(&mut rt, Key::Tab, Mods::default());
        rt.paste("\"the change\"");
        key(&mut rt, Key::Enter, Mods::default());
        let l = live(&rt.state);
        if scene == "remote-model-draft" {
            assert_eq!(
                l.app.remote.saved.checkouts["checkout-example"]
                    .thread
                    .lines
                    .last()
                    .unwrap()
                    .text,
                "Explain the change"
            );
        } else {
            assert_eq!(
                l.app.sessions[l.app.selected.unwrap()]
                    .conversation
                    .entries
                    .last()
                    .unwrap()
                    .text,
                "Explain the change",
                "{scene}"
            );
        }
    }
}

#[test]
fn command_completions_overlay_background_output_without_moving_the_editor() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        for scene in ["shells", "shells-many", "shell-output"] {
            let mut rt = design_runtime(scene, size);
            fill(&mut rt, "live-draft-0", "");
            let editor = element(&rt, "composer-editor").rect;
            let shells = element(&rt, "background-shells").rect;
            rt.paste("/");
            advance(&mut rt, 0.2);

            let menu = element(&rt, "completion-menu");
            assert!(
                menu.rect
                    .iter()
                    .zip(menu.visible)
                    .all(|(a, b)| (*a - b).abs() < 1.0),
                "completion menu is clipped: {menu:?}"
            );
            assert!(menu.rect[1] + menu.rect[3] <= editor[1] + 1.0);
            assert!(menu.rect[1] < shells[1] + shells[3]);
            assert!(menu.rect[1] + menu.rect[3] > shells[1]);
            assert_eq!(element(&rt, "composer-editor").rect, editor);
            assert_eq!(element(&rt, "background-shells").rect, shells);
            assert!(element(&rt, "live-draft-0").focused);

            let choice = element(&rt, "completion-1");
            assert!(
                choice
                    .rect
                    .iter()
                    .zip(choice.visible)
                    .all(|(a, b)| (*a - b).abs() < 1.0)
            );
            let (x, y) = rt.find("completion-1").unwrap();
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            advance(&mut rt, 0.1);
            assert!(element(&rt, "live-draft-0").focused);
            rt.pointer_up(x, y);
            advance(&mut rt, 0.3);
            let live = rt.state.live.as_ref().unwrap();
            assert_eq!(live.drafts[0].text.trim(), "/sessions");
            assert_eq!(
                rt.find("shell-output-shell_fixture").is_some(),
                scene == "shell-output"
            );
            assert!(rt.find("completion-menu").is_none());
            assert!(element(&rt, "live-draft-0").focused);
        }
    }
}

#[test]
fn slash_completion_groups_commands_templates_and_custom_with_right_hints() {
    use crate::live::live_mut;
    use caelum_core::templates::{Catalog, Target, Template};

    let mut rt = design_runtime("composer-options", (800., 620.));
    let scope = live_mut(&mut rt.state).app.sessions[0].scope.clone();
    fill(&mut rt, "live-draft-0", "/");
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.templates = Catalog::Ready {
            target: Target::Checkout(scope.project.clone()),
            items: vec![Template::parse("review".into(), "Review $ARGUMENTS".into()).unwrap()],
        };
        l.app.provider_commands.insert(
            scope.clone(),
            vec![caelum_protocol::OpenCodeCommandInfo {
                name: "house-style".into(),
                description: Some("Apply the project voice".into()),
            }],
        );
    });
    advance(&mut rt, 0.2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Commands") && e.visible[3] > 0.)
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("[level]") && e.visible[3] > 0.),
        "command arguments stay visible on the right"
    );
    rt.update(|_, tx| tx.scroll_into_view("completion-section-templates"));
    advance(&mut rt, 0.2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Templates") && e.visible[3] > 0.)
    );
    rt.update(|_, tx| tx.scroll_into_view("completion-section-custom"));
    advance(&mut rt, 0.2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Custom") && e.visible[3] > 0.)
    );
    assert!(rt.find("completion-menu").is_some());
}

fn complete_file_query(rt: &mut Runtime<Workspace>, project: &str, query: &str) {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    use caelum_protocol::{ProjectSearchMatch, ProjectSearchResults};
    advance(rt, 0.2);
    let request = crate::live::live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(id, command)| match command {
            Command::Task(Task::Completions {
                project: p,
                query: q,
            }) if p == project && q == query => Some(id),
            _ => None,
        })
        .expect("secondary checkout completion request");
    let results = ProjectSearchResults {
        matches: vec![ProjectSearchMatch {
            path: format!("src/{query}.rs"),
            line: None,
            column: None,
            preview: None,
        }],
        truncated: false,
        skipped: 0,
    };
    rt.update(|s, _| {
        crate::live::live_mut(s).apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::Search(results))),
        ))
    });
    advance(rt, 0.2);
    assert!(!element(rt, "completion-0").disabled);
}

#[test]
fn split_secondary_file_and_pr_choices_use_its_own_checkout() {
    use crate::live::{live, live_mut};
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    use caelum_protocol::{GitHubPullRequest, ProjectSearchMatch, ProjectSearchResults};

    let mut rt = live_runtime_size((1280., 900.));
    let other = "/other";
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "Other".into(),
            path: other.into(),
        });
        l.app.sessions[1].scope.project = other.into();
        let checkout = l.app.services.checkouts.entry(other.into()).or_default();
        checkout.pull_requests.push(GitHubPullRequest {
            number: 8,
            title: "Secondary pull request".into(),
            url: "https://github.com/example/other/pull/8".into(),
            is_draft: false,
            base_ref_name: "main".into(),
            review_decision: None,
            summary: None,
        });
        let primary = l
            .app
            .services
            .checkouts
            .entry("/project".into())
            .or_default();
        primary.completion_query = "secondary".into();
        primary.completions = Some(ProjectSearchResults {
            matches: vec![ProjectSearchMatch {
                path: "src/primary.rs".into(),
                line: None,
                column: None,
                preview: None,
            }],
            truncated: false,
            skipped: 0,
        });
        primary.pull_requests.push(GitHubPullRequest {
            number: 2,
            title: "Primary pull request".into(),
            url: "https://github.com/example/project/pull/2".into(),
            is_draft: false,
            base_ref_name: "main".into(),
            review_decision: None,
            summary: None,
        });
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.3);

    fill(&mut rt, "live-draft-1", "#");
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "completion-0").label.as_deref(),
        Some("#8"),
        "the secondary PR list must not come from the primary checkout"
    );
    key(&mut rt, Key::Escape, Mods::default());

    fill(&mut rt, "live-draft-1", "@secondary");
    complete_file_query(&mut rt, other, "secondary");
    assert_eq!(
        element(&rt, "completion-0").label.as_deref(),
        Some("src/secondary.rs")
    );
    click(&mut rt, "completion-0");
    let request = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(request, command)| {
            matches!(command, Command::Task(Task::File { project, .. }) if project == other)
                .then_some(request)
        })
        .expect("secondary checkout file read");
    assert!(live(&rt.state).drafts[0].text.is_empty());
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::File(
                caelum_protocol::ProjectFileContent {
                    path: "src/secondary.rs".into(),
                    content: "fn secondary() {}\n".into(),
                    size_bytes: 20,
                    truncated: false,
                },
            ))),
        ));
    });
    let l = live(&rt.state);
    assert_eq!(l.drafts[1].text, "@src/secondary.rs ");
    assert!(l.drafts[0].text.is_empty());
    assert_eq!(l.app.sessions[1].attachments[0].path, "src/secondary.rs");
    assert!(l.app.sessions[0].attachments.is_empty());
}

#[test]
fn stale_split_secondary_mention_returns_do_not_insert_into_the_previous_editor() {
    use crate::live::{live, live_mut};
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};

    let mut rt = live_runtime_size((1280., 900.));
    rt.update(|s, _| {
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.3);
    fill(&mut rt, "live-draft-1", "@stale");
    complete_file_query(&mut rt, "/project", "stale");
    click(&mut rt, "completion-0");
    let request = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(request, command)| {
            matches!(command, Command::Task(Task::File { .. })).then_some(request)
        })
        .expect("mention request");
    rt.update(|s, _| {
        crate::split::focus_pane(s, crate::split::ActivePane::Primary);
    });
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::File(
                caelum_protocol::ProjectFileContent {
                    path: "src/stale.rs".into(),
                    content: "fn stale() {}\n".into(),
                    size_bytes: 15,
                    truncated: false,
                },
            ))),
        ));
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.drafts[1].text, "@stale");
    assert!(l.app.sessions[1].attachments.is_empty());
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn command_completions_scroll_complete_run_and_dismiss_over_background_output() {
    let mut rt = design_runtime("shells-many", (800.0, 620.0));
    fill(&mut rt, "live-draft-0", "/");
    for _ in 0..8 {
        key(&mut rt, Key::Down, Mods::default());
    }
    advance(&mut rt, 0.2);
    let choice = element(&rt, "completion-8");
    assert_eq!(choice.label.as_deref(), Some("/settings"));
    assert!(
        choice
            .rect
            .iter()
            .zip(choice.visible)
            .all(|(a, b)| (*a - b).abs() < 1.0)
    );
    key(&mut rt, Key::Tab, Mods::default());
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text.trim(),
        "/settings"
    );

    fill(&mut rt, "live-draft-0", "/");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(rt.find("completion-menu").is_none());
    assert!(element(&rt, "live-draft-0").focused);
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, "/");

    fill(&mut rt, "live-draft-0", "/models");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let live = rt.state.live.as_ref().unwrap();
    assert!(live.models.is_open());
    assert_eq!(live.app.sessions[0].shells.len(), 8);
    assert!(!live.app.sessions[0].stopping());
}

#[test]
fn large_grouped_catalog_keeps_keyboard_focus_reachable_across_sections_and_at_the_end() {
    use crate::live::live;
    use caelum_core::templates::{Catalog, Target, Template};

    let mut rt = design_runtime("composer-empty", (800., 620.));
    let scope = live(&rt.state).app.sessions[0].scope.clone();
    fill(&mut rt, "live-draft-0", "/");
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.templates = Catalog::Ready {
            target: Target::Checkout(scope.project.clone()),
            items: (0..60)
                .map(|i| {
                    Template::parse(format!("template-{i:02}"), "Use $ARGUMENTS".into()).unwrap()
                })
                .collect(),
        };
        l.app.provider_commands.insert(
            scope.clone(),
            (0..40)
                .map(|i| caelum_protocol::OpenCodeCommandInfo {
                    name: format!("custom-{i:02}"),
                    description: Some("A large project command catalogue".into()),
                })
                .collect(),
        );
    });
    advance(&mut rt, 0.2);

    let first_custom = 60
        + caelum_core::application::commands::COMMANDS
            .iter()
            .filter(|(_, _, command)| command.available(scope.provider))
            .count();
    for _ in 0..first_custom {
        key(&mut rt, Key::Down, Mods::default());
    }
    let active = live(&rt.state).completion.active;
    assert_eq!(active, first_custom);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Custom") && e.visible[3] > 0.)
    );
    assert_choice_visible(&rt, active);

    for _ in 0..30 {
        key(&mut rt, Key::Down, Mods::default());
    }
    let active = live(&rt.state).completion.active;
    assert_eq!(active, first_custom + 30);
    assert_choice_visible(&rt, active);
    let mounted = rt
        .elements()
        .iter()
        .filter(|e| {
            e.key.as_deref().is_some_and(|key| {
                key.starts_with("completion-") && key[11..].parse::<usize>().is_ok()
            })
        })
        .count();
    assert!(
        mounted < 40,
        "the virtual window mounts only the visible rows and overscan, got {mounted}"
    );
}

fn assert_choice_visible(rt: &Runtime<Workspace>, active: usize) {
    let row = element(rt, &format!("completion-{active}"));
    let list = element(rt, "completion-list");
    assert!(
        row.visible[3] >= row.rect[3] - 1.0,
        "focused choice {active} clipped: {row:?}"
    );
    assert!(
        row.rect[1] >= list.rect[1] - 1.0
            && row.rect[1] + row.rect[3] <= list.rect[1] + list.rect[3] + 1.0,
        "focused choice {active} outside the list: {row:?}, list={list:?}"
    );
}

#[test]
fn long_unbroken_command_names_keep_the_hint_and_target_in_place_at_compact_width() {
    use crate::live::live_mut;

    let mut rt = design_runtime("composer-options", (800., 620.));
    let scope = live_mut(&mut rt.state).app.sessions[0].scope.clone();
    let name = "long-command-name".repeat(8);
    rt.update(|s, _| {
        live_mut(s).app.provider_commands.insert(
            scope,
            vec![caelum_protocol::OpenCodeCommandInfo {
                name: name.clone(),
                description: Some("A long unbroken command name".into()),
            }],
        );
    });
    fill(&mut rt, "live-draft-0", &format!("/{name}"));
    advance(&mut rt, 0.2);

    let menu = element(&rt, "completion-menu").rect;
    let row = element(&rt, "completion-0").rect;
    assert!(menu[0] >= 0.0 && menu[0] + menu[2] <= 800.0, "{menu:?}");
    assert!(
        row[0] >= menu[0] && row[0] + row[2] <= menu[0] + menu[2],
        "{row:?}"
    );
    let hint = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Run") && e.visible[3] > 0.)
        .expect("the row keeps its right-hand hint");
    assert!(
        hint.rect[0] + hint.rect[2] <= menu[0] + menu[2] - 6.0,
        "hint pushed outside the popover: {hint:?}"
    );
    let target = element(&rt, "composer-target");
    assert!(
        target.visible[3] >= target.rect[3] - 1.0 && target.rect[2] >= 42.0,
        "the compact composer keeps its target: {target:?}"
    );
}

#[test]
fn slash_in_a_side_question_leaves_escape_for_the_editor() {
    let mut rt = live_runtime();
    click(&mut rt, "live-session-1");
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[1].remote_id = Some("session".into());
    });
    fill(&mut rt, "live-draft-1", "/btw");
    key(&mut rt, Key::Enter, Mods::default());
    fill(&mut rt, "side-question-input", "/");
    assert!(rt.find("completion-menu").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("side-question").is_none());
}

#[test]
fn editing_home_reopens_a_previously_dismissed_query() {
    let mut rt = design_runtime("home", (800., 620.));
    fill(&mut rt, "home-draft", "/");
    assert!(rt.find("completion-menu").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("completion-menu").is_none());
    fill(&mut rt, "home-draft", "/x");
    fill(&mut rt, "home-draft", "/");
    assert!(rt.find("completion-menu").is_some());
}
