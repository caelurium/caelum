use super::*;
use caelum_core::application::{Command, Event, MonitorKind, Task};
use rune::{Env, Runtime};
use std::time::{Duration, Instant};

struct Probe(Workspace, usize, Option<u64>, bool); // state, requests, pending id, complete

#[test]
fn host_stats_wake_rearms_under_motion_and_retries_after_busy_deadline() {
    let mut state = Workspace::live(None);
    let l = state.live.as_mut().unwrap();
    l.app.preferences.monitor.visible = true;
    l.app.preferences.monitor.selected = MonitorKind::Workspace;
    let probe = Probe(state, 0, None, true);
    let mut rt = Runtime::new(probe, |_, _| rune::col(), (800., 620.), Env::default());
    rt.poll = Some(|Probe(state, requests, pending, complete), clock, tx| {
        let l = live_mut(state);
        // Headless frames don't advance Instant, so mirror the virtual step into host_poll_at.
        let step = Duration::from_secs_f64(clock - l.clock);
        l.clock = clock;
        if let Some(at) = l.overview.host_poll_at.as_mut() {
            *at = at.checked_sub(step).unwrap_or(*at);
        }
        let changed = sync(l, tx);
        for (id, command) in l.app.commands() {
            if matches!(command, Command::Task(Task::HostStats)) {
                *requests += 1;
                if *complete {
                    l.app.apply(Event::Completed(id, Err("done".into())));
                } else {
                    *pending = Some(id);
                }
            }
        }
        changed
    });
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    // Timer-wake polls in 10 virtual seconds after 120 motion polls (wake survives motion).
    let end = rt.clock() + 10.0;
    let mut wakes = 0;
    while wakes < 3
        && let Some(due) = rt.wake_deadline().filter(|due| *due <= end)
    {
        rt.frame((due - rt.clock()).max(0.0));
        wakes += 1;
    }
    assert!((1..=2).contains(&wakes), "timer wakes in 10s: {wakes}");
    // Backdate host_poll_at to simulate the deadline passing while a sample is in flight.
    rt.state.3 = false;
    let issued = rt.state.1;
    live_mut(&mut rt.state.0).overview.host_poll_at = Some(Instant::now() - Duration::from_secs(6));
    rt.frame(0.0);
    let pending = rt.state.2.take().expect("sample pending");
    live_mut(&mut rt.state.0).overview.host_poll_at = Some(Instant::now() - Duration::from_secs(6));
    rt.frame(0.0);
    let fallback = rt.wake_deadline().expect("fallback armed") - rt.clock();
    assert!((4.5..=5.1).contains(&fallback), "fallback {fallback}");
    assert_eq!(rt.state.1, issued + 1, "busy sample duplicated");
    // No backdating: completion must leave host_poll_at due for an immediate retry.
    let l = live_mut(&mut rt.state.0);
    l.app.apply(Event::Completed(pending, Err("done".into())));
    rt.frame(0.0);
    assert_eq!(rt.state.1, issued + 2, "missed retry after completion");
    rt.update(|s, _| live_mut(&mut s.0).app.window_background = true);
    rt.frame(1.0 / 120.0);
    assert_eq!(rt.wake_deadline(), None, "background kept host wake");
}
