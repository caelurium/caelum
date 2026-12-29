use super::*;
use caelum_core::application::{Command, Event, Reply};
use caelum_protocol::SessionHistoryPage;

#[test]
fn completed_response_has_quiet_copy_fork_bookmark_and_recorded_timestamp() {
    let mut rt = design_runtime("message-actions", (800.0, 620.0));
    let actions = "response-actions-0-opencode-action";
    let timestamp = "response-time-0-opencode-action";
    let details = "output-details-0-opencode-action";

    assert!(rt.find("copy-response-0-opencode-action").is_some());
    assert!(rt.find("fork-response-0-opencode-action").is_some());
    assert!(rt.find("bookmark-response-0-opencode-action").is_some());
    let time = element(&rt, timestamp);
    let timing = element(&rt, details);
    assert!(element(&rt, actions).opacity < 0.01);
    assert!(time.opacity > 0.99 && timing.opacity > 0.99);
    assert!(time.visible[3] > 0. && timing.visible[3] > 0.);
    assert_eq!(timing.text.unwrap().to_lowercase(), "build · 10.0s");
    assert!(
        time.text
            .as_deref()
            .is_some_and(|text| text.ends_with("m ago")),
        "{time:?}"
    );
    assert_eq!(
        rt.elements()
            .into_iter()
            .filter(|element| {
                element.key.as_deref() == Some("bookmark-response-0-opencode-action")
                    && !element.exiting
            })
            .count(),
        1
    );
    let (x, y) = rt.find(details).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.4);
    assert!(element(&rt, actions).opacity > 0.99);
    assert_eq!(element(&rt, timestamp).rect, time.rect);
    assert_eq!(element(&rt, details).rect, timing.rect);
    rt.pointer_move(0., 0.);
    advance(&mut rt, 0.4);
    assert!(element(&rt, actions).opacity < 0.01);
    assert!(element(&rt, timestamp).opacity > 0.99 && element(&rt, details).opacity > 0.99);
}

#[test]
fn bookmark_toggles_the_message_state_for_this_response_only() {
    let mut rt = design_runtime("message-actions", (1280.0, 900.0));
    assert_eq!(
        element(&rt, "bookmark-response-0-opencode-action")
            .label
            .as_deref(),
        Some("Bookmark message")
    );
    click(&mut rt, "bookmark-response-0-opencode-action");
    let live = crate::live::live(&rt.state);
    assert!(live.app.sessions[0].is_bookmarked("opencode-action"));
    assert_eq!(
        element(&rt, "bookmark-response-0-opencode-action")
            .label
            .as_deref(),
        Some("Remove bookmark")
    );
}

#[test]
fn fork_opens_history_at_the_turn_that_owns_the_response() {
    let mut rt = design_runtime("message-actions", (1280.0, 900.0));
    click(&mut rt, "fork-response-0-opencode-action");
    let command = crate::live::live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::History(..)))
        .expect("history request");
    rt.update(|s, _| {
        crate::live::live_mut(s).app.apply(Event::Completed(
            command.0,
            Ok(Reply::History(SessionHistoryPage {
                data: vec![
                    serde_json::json!({"id":"followup","type":"user","text":"Keep the thread toolbar quiet."}),
                    serde_json::json!({"id":"other","type":"user","text":"Another turn"}),
                ],
                next_cursor: None,
                is_working: Some(false),
                model: None,
                effort: None,
                agent: None,
            })),
        ));
    });
    advance(&mut rt, 0.2);
    let picker = crate::live::live(&rt.state)
        .app
        .fork_picker()
        .expect("targeted picker");
    assert_eq!(picker.points.len(), 1);
    assert_eq!(picker.points[0].label, "Keep the thread toolbar quiet.");
}

#[test]
fn old_histories_without_recorded_completion_show_no_timestamp() {
    let rt = design_runtime("messages", (1280.0, 900.0));
    assert!(rt.find("copy-response-0-opencode-reply").is_some());
    assert!(rt.find("response-time-0-opencode-reply").is_none());
}

#[test]
fn steering_label_is_only_shown_for_a_real_mid_turn_follow_up() {
    let rt = design_runtime("steering", (1280.0, 900.0));
    assert!(rt.find("steering-0-opencode-steer").is_some());
    assert_eq!(
        element(&rt, "steering-0-opencode-steer").text.as_deref(),
        Some("↳ Steering conversation")
    );

    let normal = design_runtime("messages", (1280.0, 900.0));
    assert_no_key_prefix(&normal, "steering-");
}

#[test]
fn fork_is_absent_when_the_turn_cannot_be_mapped_to_provider_history() {
    let rt = design_runtime("messages", (1280.0, 900.0));
    assert!(rt.find("copy-response-0-opencode-reply").is_some());
    assert!(rt.find("fork-response-0-opencode-reply").is_none());
}

#[test]
fn fork_waits_for_active_work_in_the_session() {
    let mut rt = design_runtime("message-actions", (1280.0, 900.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .set_working(true);
    });
    advance(&mut rt, 0.2);
    let fork = element(&rt, "fork-response-0-opencode-action");
    assert!(!fork.focusable);
    assert_eq!(fork.label.as_deref(), Some("Fork conversation"));
}
