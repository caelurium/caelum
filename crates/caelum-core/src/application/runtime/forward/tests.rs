use super::{with_branch, Event, Runtime, SessionBranchUpdate};
use crate::application::runtime::INBOX_CAPACITY;
use caelum_protocol::CodexEvent;
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};

#[test]
fn provider_event_wakes_the_consumer_before_its_branch_update_blocks() {
    let (wake, wakes) = mpsc::channel();
    let mut runtime = Runtime::with_executor(
        Arc::new(|_| unreachable!()),
        Arc::new(move || wake.send(()).unwrap()),
    );
    // Leave room for just the provider event. Only a wake can free the next slot.
    for _ in 1..INBOX_CAPACITY {
        runtime
            .sender
            .try_send(Event::Questions(Vec::new()))
            .unwrap();
    }
    let (sender, receiver) = mpsc::channel();
    runtime.forward(receiver, |(event, update)| {
        with_branch(Event::Codex(event), update)
    });
    sender
        .send((
            CodexEvent {
                project_path: "/project".into(),
                method: "turn/completed".into(),
                params: serde_json::Value::Null,
                request_id: None,
            },
            Some(SessionBranchUpdate {
                project_path: "/project".into(),
                provider: "codex".into(),
                session_id: "session".into(),
                branch: Some("main".into()),
                branches: vec![],
            }),
        ))
        .unwrap();
    drop(sender);

    let mut events = Vec::new();
    while events.len() <= INBOX_CAPACITY {
        wakes.recv_timeout(Duration::from_secs(2)).unwrap();
        events.extend(runtime.drain());
    }
    assert!(matches!(
        &events[INBOX_CAPACITY - 1..],
        [Event::Codex(_), Event::Branch(_)]
    ));
}
