use super::*;

#[test]
#[ignore = "opt-in CPU measurement"]
fn monitor_cost_profile() {
    let mut s = crate::evaluation::workspace();
    s.performance.preview();
    let mut history = s.performance.history.borrow_mut();
    let h = history.as_mut().unwrap();
    let f = *h.frames.back().unwrap();
    h.frames.resize(600, f);
    let start = Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(Snapshot::new(h, Instant::now()));
    }
    eprintln!("snapshot {:?}", start.elapsed() / 1000);
    drop(history);
    let kit = crate::theme::kit(true);
    let prefs = MonitorPreferences::default();
    let start = Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(view(&s, &kit, 1280., &prefs));
    }
    eprintln!("dock view {:?}", start.elapsed() / 1000);
}

#[test]
fn idle_time_affects_fps_but_not_frame_work_or_spike_attribution() {
    let now = Instant::now();
    let mut h = History::default();
    for i in 0..FRAMES {
        let at = now - Duration::from_secs(u64::from(i < FRAMES - 1) * 5);
        h.frames.push_back(Frame {
            seq: i as u64,
            gpu_us: None,
            redraw: None,
            before: BetweenDraws::default(),
            at,
            started: at,
            target: None,
            commits: 0,
            update: if i == 17 { 20. } else { 2. },
            encode: if i == 18 { 4. } else { 1. },
        });
    }
    let snap = Snapshot::new(&h, now);
    assert_eq!(snap.fps, 1);
    assert_eq!(snap.gaps, [None; 2]);
    assert_eq!(snap.percentiles, [Some(3.); 3]);
    assert_eq!(snap.spike, [Some(20.), Some(1.)]);
    assert!(snap.bars.contains(&21.));
    assert!(snap.bars.len() <= 64);
}

#[test]
fn draw_cadence_is_independent_of_cpu_work_and_excludes_older_frames() {
    let now = Instant::now();
    let mut history = History {
        budget: Some(1000. / 120.),
        ..Default::default()
    };
    for (ago, work) in [(1200, 12), (100, 2), (92, 5), (84, 11), (51, 4)] {
        let started = now - Duration::from_millis(ago);
        history.frames.push_back(Frame {
            seq: 1200 - ago,
            gpu_us: None,
            redraw: Some(if ago >= 100 {
                Redraw::Whole("apple tbdr size")
            } else {
                Redraw::Partial
            }),
            before: BetweenDraws::default(),
            started,
            at: started + Duration::from_millis(work),
            target: (ago < 100).then_some(started),
            commits: 1200 - ago,
            update: work as f64,
            encode: 0.,
        });
    }
    history.frames[2].gpu_us = Some(2000);
    history.frames[3].gpu_us = Some(5400);
    history.presentations.extend([
        (
            now - Duration::from_secs(2),
            1108,
            Some(50_000),
            Some(20_000),
        ),
        (now, 1100, None, Some(-500)),
        (now, 1108, Some(8_300), None),
        (now, 1116, Some(16_700), Some(8_500)),
        (now, 1149, Some(16_700), None),
    ]);
    let snap = Snapshot::new(&history, now);
    assert_eq!(snap.gpu_p95, Some(5.4));
    assert_eq!((snap.exceeds, snap.timed), (2, 2));
    assert_eq!((snap.long_exceeds, snap.long_timed), (1, 1));
    assert_eq!((snap.partial, snap.gpu_frames), (3, 4));
    assert_eq!(snap.whole["apple tbdr size"], 1);
    assert_eq!((snap.present_p95, snap.lag_p95), (Some(16.7), Some(8.5)));
    assert_eq!((snap.fps, snap.paced, snap.over_budget), (4, 3, 1));
    assert_eq!(snap.gaps, [Some(8.), Some(33.)]);
    assert_eq!(snap.commits, 49);
    assert_eq!(snap.reasons, [0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(
        (snap.long_gaps, snap.spaced_targets, snap.after_overrun),
        (1, 1, 1)
    );

    // A delayed draw can still have consecutive targets and cheap CPU work.
    let prev = &mut history.frames[3];
    prev.update = 4.;
    prev.at = prev.started + Duration::from_millis(4);
    prev.target = Some(prev.at + Duration::from_micros(5400));
    history.frames[4].target = Some(prev.started + Duration::from_millis(8));
    history.frames[2].before.gate_skip("skip_stale");
    history.frames[4].before.gate_skip("skip_submit_gap");
    history.frames[4].before.gate_skip("skip_submit_gap");
    history.frames[4].before.unchanged = true;
    let snap = Snapshot::new(&history, now);
    assert_eq!((snap.long_exceeds, snap.long_timed), (0, 1));
    assert_eq!(snap.reasons, [0, 1, 0, 0, 1, 0, 0]);
    assert_eq!(
        (snap.long_gaps, snap.spaced_targets, snap.after_overrun),
        (1, 0, 0)
    );
}
