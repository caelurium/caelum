use super::*;
use crate::{Workspace, live::live_mut};
use caelum_core::application::{Provider, Scope};
use std::{
    cell::RefCell,
    sync::mpsc::{self, Sender},
};

#[test]
fn spend_rows_deduplicate_batches_and_refresh_on_focus() {
    let mut state = Workspace::live(None);
    let live = live_mut(&mut state);
    let scope = Scope {
        project: "/repo".into(),
        provider: Provider::Codex,
    };
    let a = live.app.new_background_session(scope.clone());
    let b = live.app.new_background_session(scope);
    for i in [a, b] {
        live.app.sessions[i].remote_id = Some("thread".into());
    }
    let calls = RefCell::new(Vec::<Sender<SessionSpend>>::new());
    let mut request = |_| {
        let (tx, rx) = mpsc::channel();
        calls.borrow_mut().push(tx);
        rx
    };
    let (spend, app) = (&mut live.spend, &live.app);
    let visible = || [a, b].into_iter().map(|i| &app.sessions[i]);
    assert!(!spend.sync(visible(), 0., &mut request));
    spend.invalidate_where(|_| false);
    assert!(!spend.sync(visible(), 0., &mut request));
    assert_eq!(calls.borrow().len(), 1);
    spend.invalidate_where(|_| true);
    spend.invalidate_where(|_| true);
    assert!(!spend.sync(visible(), 0., &mut request));
    assert_eq!(calls.borrow().len(), 2);
    assert!(calls.borrow()[0].send(SessionSpend::default()).is_err());

    let mut total = SessionSpend {
        usd: Some(0.5),
        ..Default::default()
    };
    calls.borrow()[1].send(total).unwrap();
    assert!(spend.sync(visible(), 1., &mut request));
    spend.refresh();
    assert!(!spend.sync(visible(), 2., &mut request));
    assert_eq!(calls.borrow().len(), 3);
    assert_eq!(spend.0[0].value, total);
    total.usd = Some(1.5);
    calls.borrow()[2].send(total).unwrap();
    assert!(spend.sync(visible(), 2., &mut request));
    assert_eq!(live.session_spend(a), total);
    assert_eq!(live.session_spend(b), total);
}

#[test]
fn failed_spend_reads_keep_the_total_and_retry_once_then_wait_for_usage() {
    let total = SessionSpend {
        usd: Some(0.5),
        ..Default::default()
    };
    let mut state = State(vec![Snapshot {
        key: SessionKey {
            scope: Scope {
                project: "/repo".into(),
                provider: Provider::Codex,
            },
            id: "thread".into(),
        },
        value: total,
        read: Read::Dirty,
    }]);
    let mut attempts = 0;
    let mut unavailable = |_| {
        attempts += 1;
        mpsc::channel().1
    };
    for now in [0., 0.5, 1., 2., 60.] {
        assert!(!state.0[0].poll(now, &mut unavailable));
        assert_eq!(state.0[0].value, total);
    }
    assert_eq!(attempts, 2);
    state.invalidate_where(|_| false);
    assert!(state.0[0].poll(61., &mut |_| {
        let (tx, rx) = mpsc::channel();
        tx.send(SessionSpend::default()).unwrap();
        rx
    }));
    assert_eq!(state.0[0].value, SessionSpend::default());
}
