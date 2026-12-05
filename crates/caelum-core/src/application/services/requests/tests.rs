use super::*;
use crate::application::TaskReply;

#[test]
fn vm_login_requests_are_scoped_to_their_checkout() {
    let mut services = Services::default();
    let first = Task::VmChatGptLoginStart {
        project: "/one/opencode".into(),
    };
    let second = Task::VmChatGptLoginStart {
        project: "/two/opencode".into(),
    };
    services.start(&first, 1);
    assert!(!services.busy(&second));
    services.start(&second, 2);
    assert!(services.busy(&first));
    assert!(services.busy(&second));

    let poll_one = Task::VmChatGptLoginPoll {
        project: "/one/opencode".into(),
        attempt_id: "con_0123456789ABCDEFGHIJKLMNOP".into(),
    };
    let poll_two = Task::VmChatGptLoginPoll {
        project: "/two/opencode".into(),
        attempt_id: "con_0123456789ABCDEFGHIJKLMNOP".into(),
    };
    services.start(&poll_one, 3);
    assert!(!services.busy(&poll_two));
}

#[test]
fn superseded_request_cannot_fail_or_unlock_the_newer_request() {
    let mut services = Services::default();
    let old = Task::Completions {
        project: "/checkout".into(),
        query: "old".into(),
    };
    let new = Task::Completions {
        project: "/checkout".into(),
        query: "new".into(),
    };
    services.start(&old, 1);
    services.start(&new, 2);
    services.complete(1, &old, Err("late failure".into()));
    assert!(services.busy(&new));
    assert!(services.error(&new).is_none());

    services.complete(2, &new, Err("current failure".into()));
    services.complete(2, &new, Ok(TaskReply::Done));
    assert!(!services.busy(&new));
    assert_eq!(services.error(&new), Some("current failure"));
}
