use super::{with_branch, Event, Runtime};
use caelum_protocol::{CodexEvent, SessionBranchUpdate};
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
    // Fill the inbox, then leave room for just the provider event. Only a wake can free the next slot.
    let mut capacity = 0;
    while runtime
        .sender
        .try_send(Event::Questions(Vec::new()))
        .is_ok()
    {
        capacity += 1;
    }
    runtime.running.as_ref().unwrap().0.try_recv().unwrap();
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
    while events.len() <= capacity {
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        events.extend(runtime.drain());
    }
    assert!(matches!(
        &events[capacity - 1..],
        [Event::Codex(_), Event::Branch(_)]
    ));
}
