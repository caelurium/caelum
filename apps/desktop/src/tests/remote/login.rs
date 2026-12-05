use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
use caelum_protocol::{VmChatGptLoginAttempt, VmChatGptLoginStatus, VmChatGptLoginTime};

fn attempt() -> VmChatGptLoginAttempt {
    VmChatGptLoginAttempt {
        attempt_id: "con_0123456789ABCDEFGHIJKLMNOPQR".into(),
        url: "https://auth.openai.com/codex/device".into(),
        instructions: "Enter code: ABCD-EFGH".into(),
        mode: "auto".into(),
        paste: false,
        time: VmChatGptLoginTime {
            created: 1,
            expires: 9_999_999_999_999,
        },
    }
}

#[test]
fn runner_chatgpt_login_shows_a_device_code_and_refreshes_models_on_success() {
    let mut rt = design_runtime("", (1280., 1000.));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
    let id = "checkout-example";
    advance(&mut rt, 0.2);
    click(&mut rt, "runner-chatgpt-login");
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::VmLogin));

    let (request, command) = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| {
            matches!(
                command,
                Command::Task(Task::VmChatGptLoginStart { project })
                    if project.as_str() == format!("boat://checkout/{id}/opencode")
            )
        })
        .expect("login command");
    assert!(matches!(
        command,
        Command::Task(Task::VmChatGptLoginStart { .. })
    ));
    rt.update(|s, _| {
        let l = live_mut(s);
        crate::remote::login::observe_command(l, request, &command);
        assert!(crate::remote::login::events(
            l,
            &[Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::VmChatGptLogin(attempt()))),
            )],
        ));
    });
    advance(&mut rt, 0.2);
    assert!(element(&rt, "vm-login-copy-code").visible[3] > 0.);
    assert!(element(&rt, "vm-login-open").visible[3] > 0.);

    let project = format!("boat://checkout/{id}/opencode");
    let poll = Command::Task(Task::VmChatGptLoginPoll {
        project: project.clone(),
        attempt_id: attempt().attempt_id,
    });
    let poll_request = 700;
    rt.update(|s, _| {
        let l = live_mut(s);
        crate::remote::login::observe_command(l, poll_request, &poll);
        assert!(crate::remote::login::events(
            l,
            &[Event::Completed(
                poll_request,
                Ok(Reply::Task(TaskReply::VmChatGptLoginStatus(
                    VmChatGptLoginStatus::Complete {
                        time: VmChatGptLoginTime {
                            created: 1,
                            expires: 9_999_999_999_999,
                        },
                    },
                ))),
            )],
        ));
        assert!(l.app.commands().iter().any(|(_, command)| matches!(
            command,
            Command::Choices(scope)
                if scope.project == project
                    && scope.provider == caelum_core::application::Provider::OpenCode
        )));
    });
    advance(&mut rt, 0.2);
    assert!(element(&rt, "vm-login-dismiss").visible[3] > 0.);
    assert!(rt.find("vm-login-copy-code").is_none());
}

#[test]
fn expired_codes_offer_a_fresh_attempt() {
    let mut rt = design_runtime("", (1280., 1000.));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
    advance(&mut rt, 0.2);
    click(&mut rt, "runner-chatgpt-login");
    advance(&mut rt, 0.2);
    let (request, command) = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Task(Task::VmChatGptLoginStart { .. })))
        .expect("login command");
    rt.update(|s, _| {
        let l = live_mut(s);
        crate::remote::login::observe_command(l, request, &command);
        let event = Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::VmChatGptLogin(attempt()))),
        );
        assert!(crate::remote::login::events(
            l,
            std::slice::from_ref(&event)
        ));
        l.apply(event);
    });
    let poll = Command::Task(Task::VmChatGptLoginPoll {
        project: "boat://checkout/checkout-example/opencode".into(),
        attempt_id: attempt().attempt_id,
    });
    rt.update(|s, _| {
        let l = live_mut(s);
        crate::remote::login::observe_command(l, 701, &poll);
        assert!(crate::remote::login::events(
            l,
            &[Event::Completed(
                701,
                Ok(Reply::Task(TaskReply::VmChatGptLoginStatus(
                    VmChatGptLoginStatus::Expired {
                        time: VmChatGptLoginTime {
                            created: 1,
                            expires: 2,
                        },
                    },
                ))),
            )],
        ));
    });
    advance(&mut rt, 0.2);
    assert!(element(&rt, "vm-login-retry").visible[3] > 0.);
    click(&mut rt, "vm-login-retry");
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::VmLogin));
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(command, Command::Task(Task::VmChatGptLoginStart { .. })))
    );
}

#[test]
fn cancelling_a_runner_login_ignores_late_responses() {
    let mut rt = design_runtime("", (1280., 1000.));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
    advance(&mut rt, 0.2);
    click(&mut rt, "runner-chatgpt-login");
    advance(&mut rt, 0.2);
    let (request, command) = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Task(Task::VmChatGptLoginStart { .. })))
        .expect("login command");
    rt.update(|s, _| {
        let l = live_mut(s);
        crate::remote::login::observe_command(l, request, &command);
        assert!(crate::remote::login::events(
            l,
            &[Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::VmChatGptLogin(attempt()))),
            )],
        ));
    });
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.1);
    assert_eq!(live(&rt.state).panels.overlay(), None);
    rt.update(|s, _| {
        let l = live_mut(s);
        assert!(!crate::remote::login::events(
            l,
            &[Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::VmChatGptLoginStatus(
                    VmChatGptLoginStatus::Complete {
                        time: VmChatGptLoginTime {
                            created: 1,
                            expires: 9_999_999_999_999,
                        },
                    },
                ))),
            )],
        ));
    });
    assert_eq!(live(&rt.state).panels.overlay(), None);
}
