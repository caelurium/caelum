use super::*;

#[test]
fn skill_completion_inserts_the_id_in_home_and_conversation_without_sending() {
    use crate::live::{live, live_mut};
    use caelum_core::application::{Command, Event, Provider, Reply};
    for (scene, field) in [("composer-empty", "live-draft-0"), ("home", "home-draft")] {
        let mut rt = design_runtime(scene, (800., 620.));
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            if scene == "home" {
                app.home_set_provider(Provider::OpenCode);
            } else {
                app.sessions[0].scope.provider = Provider::OpenCode;
            }
        });
        fill(&mut rt, field, "café $rev");
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            let (id, _) = app
                .commands()
                .into_iter()
                .find(|(_, cmd)| matches!(cmd, Command::Skills(_)))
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
fn template_badge_tab_and_arguments_use_the_editor_that_opened_the_menu() {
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
                .any(|e| e.text.as_deref() == Some("Template") && e.visible[3] > 0.),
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
        for scene in ["shells", "shells-many"] {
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
            assert!(live.shell_panel.is_none());
            assert!(rt.find("completion-menu").is_none());
            assert!(element(&rt, "live-draft-0").focused);
        }
    }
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
