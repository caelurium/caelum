use super::*;

#[test]
fn archive_notice_motion_burst_leaves_one_hundred_ms_wake_cadence() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static POLLS: AtomicUsize = AtomicUsize::new(0);

    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| s.live.as_mut().unwrap().archive(1, true));
    assert_eq!(rt.state.live.as_ref().unwrap().app.last_archived(), Some(1));
    advance(&mut rt, 0.3);
    let toast = element(&rt, "archive-toast").rect;
    let x = toast[0] + toast[2] * 0.5;
    let y = toast[1] + toast[3] * 0.5;
    rt.pointer_move(x, y);
    advance(&mut rt, 0.1);
    assert!(rt.state.live.as_ref().unwrap().archive_hovered);

    for _ in 0..30 {
        rt.frame(1.0 / 120.0);
    }
    POLLS.store(0, Ordering::SeqCst);
    rt.poll = Some(|s, now, tx| {
        POLLS.fetch_add(1, Ordering::SeqCst);
        crate::state::poll(s, now, tx)
    });
    rt.frame(1.0);
    let polls = POLLS.load(Ordering::SeqCst);
    assert!(
        (9..=11).contains(&polls),
        "expected about ten 100 ms archive-notice wakes, got {polls}"
    );
    assert_eq!(rt.state.live.as_ref().unwrap().app.last_archived(), Some(1));
}
