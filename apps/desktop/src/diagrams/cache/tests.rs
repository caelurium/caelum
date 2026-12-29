use super::*;
use rune::ImageCache;
use rune_kit::Kit;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};

fn limits(entries: usize, bytes: usize, jobs: usize) -> Limits {
    Limits {
        entries,
        bytes,
        image_input: 1024,
        markdown_input: 16 * 1024,
        jobs,
    }
}

fn palette(dark: bool) -> Palette {
    Palette::from_kit(&Kit::neutral(dark))
}

fn solid(width: u32, height: u32) -> Rendered {
    let cache = ImageCache::new(Arc::new(|| {}));
    let image = cache.rgba(width, height, vec![255; (width * height * 4) as usize]);
    assert_eq!(image.wait().unwrap(), [width, height]);
    Rendered { image, scale: 1.0 }
}

fn none_images() -> Renderer {
    Arc::new(|_, _| None)
}

fn none_plans() -> Planner {
    Arc::new(|_| None)
}

struct Fixture {
    cache: Cache,
    wakes: Arc<AtomicUsize>,
}

fn fixture(renderer: Renderer, planner: Planner, limits: Limits) -> Fixture {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let wake: Waker = Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    Fixture {
        cache: Cache::build(wake, renderer, planner, limits),
        wakes,
    }
}

fn recv<T>(rx: &Receiver<T>) -> T {
    rx.recv_timeout(Duration::from_secs(5))
        .expect("diagram worker did not reach the gate")
}

fn wait<T>(rx: &Mutex<Receiver<T>>) -> T {
    recv(&rx.lock().unwrap())
}

fn assert_accounting(cache: &Cache) {
    let state = cache.inner.lock();
    let accounted: usize = state.entries.values().map(|entry| entry.bytes).sum();
    assert_eq!(state.bytes, accounted);
    assert!(state.bytes <= cache.inner.limits.bytes);
    assert!(state.entries.len() <= cache.inner.limits.entries);
}

#[test]
fn trimming_reclaims_offscreen_rasters_without_evicting_the_current_view() {
    let f = fixture(
        Arc::new(|_, _| Some(solid(8, 8))),
        none_plans(),
        limits(4, 4096, 4),
    );
    let color = palette(false);
    for (name, commit) in [("old", 1), ("recent", 2), ("visible", 3)] {
        f.cache.image_at(name, color, commit);
        f.cache.settle();
    }
    f.cache.trim(3, 0);
    assert_accounting(&f.cache);
    let state = f.cache.inner.lock();
    assert_eq!(state.entries.len(), 2);
    assert!(!state.entries.contains_key(&Key::image("old", color)));
}

#[test]
fn identical_requests_share_one_render_and_one_wake() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        entered_tx.send(()).unwrap();
        wait(&release_rx);
        Some(solid(2, 2))
    });
    let f = fixture(renderer, none_plans(), limits(4, 4096, 4));
    let source = "graph TD\nA-->B";
    let color = palette(false);

    assert!(f.cache.image_at(source, color, 1).is_none());
    recv(&entered_rx);
    assert!(f.cache.image_at(source, color, 1).is_none());
    assert!(f.cache.image_at(source, color, 1).is_none());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "pending requests deduplicate"
    );

    release_tx.send(()).unwrap();
    f.cache.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        f.cache.image_at(source, color, 1).unwrap().image.size(),
        Some([2, 2])
    );
    assert!(f.cache.poll());
    assert!(!f.cache.poll(), "one completion produces one redraw");
    assert_eq!(f.wakes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_second_burst_wakes_an_already_waiting_worker() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(solid(2, 2))
    });
    let f = fixture(renderer, none_plans(), limits(4, 4096, 4));
    let color = palette(false);

    assert!(f.cache.image_at("first", color, 1).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("first", color, 1).is_some());
    assert!(f.cache.image_at("second", color, 1).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("second", color, 1).is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_rejected_fence_wakes_waiting_work_when_the_queue_was_full() {
    let (entered, started) = mpsc::channel();
    let (release, wait_for_release) = mpsc::channel();
    let gate = Mutex::new(wait_for_release);
    let f = fixture(
        Arc::new(move |source, _| {
            if source == "invalid" {
                entered.send(()).unwrap();
                wait(&gate);
                None
            } else {
                Some(solid(2, 2))
            }
        }),
        none_plans(),
        limits(4, 4096, 1),
    );
    let color = palette(false);
    assert!(f.cache.image_at("invalid", color, 1).is_none());
    recv(&started);
    assert!(f.cache.image_at("diagram", color, 1).is_none());
    release.send(()).unwrap();
    f.cache.settle();
    assert!(
        f.cache.poll(),
        "capacity returned, even though the render failed"
    );
    assert!(f.cache.image_at("diagram", color, 2).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("diagram", color, 2).is_some());
}

#[test]
fn a_result_blocked_only_by_visible_entries_is_retried_after_the_view_changes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(solid(8, 8))
    });
    let f = fixture(renderer, none_plans(), limits(4, 700, 4));
    let color = palette(false);

    assert!(f.cache.image_at("A", color, 1).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("A", color, 1).is_some());
    assert!(f.cache.image_at("B", color, 1).is_none());
    f.cache.settle();
    {
        let state = f.cache.inner.lock();
        assert!(
            !state
                .entries
                .get(&Key::image("B", color))
                .is_some_and(|entry| matches!(entry.value, Value::Invalid)),
            "an over-budget success is not a syntax failure"
        );
    }
    assert!(f.cache.image_at("B", color, 2).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("B", color, 3).is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_accounting(&f.cache);
}

#[test]
fn themes_are_separate_keys_and_render_independently() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(solid(1, 1))
    });
    let f = fixture(renderer, none_plans(), limits(4, 4096, 4));
    let source = "flowchart LR\nA-->B";
    let light = palette(false);
    let dark = palette(true);
    assert_ne!(light, dark);

    assert!(f.cache.image_at(source, light, 1).is_none());
    f.cache.settle();
    assert!(f.cache.image_at(source, light, 2).is_some());
    assert!(
        f.cache.image_at(source, dark, 2).is_some(),
        "the old palette bridges the transition"
    );
    f.cache.settle();
    assert!(f.cache.image_at(source, dark, 3).is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(f.cache.inner.lock().entries.len(), 2);
}

#[test]
fn a_theme_switch_reclaims_the_previous_palette_in_the_same_commit() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(solid(8, 8))
    });
    let f = fixture(renderer, none_plans(), limits(2, 4096, 4));
    let dark = palette(true);
    let light = palette(false);

    assert!(f.cache.image_at("A", dark, 10).is_none());
    assert!(f.cache.image_at("B", dark, 10).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("A", dark, 10).is_some());
    assert!(f.cache.image_at("B", dark, 10).is_some());

    assert!(
        f.cache.image_at("A", light, 10).is_some(),
        "the dark bitmap bridges while light A is queued"
    );
    f.cache.settle();
    assert!(
        f.cache.image_at("A", light, 10).is_some(),
        "light A must not be refused behind protected dark entries"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_accounting(&f.cache);
}

#[test]
fn a_failed_palette_render_does_not_keep_using_the_old_bitmap() {
    let dark = palette(true);
    let light = palette(false);
    let renderer: Renderer = Arc::new(move |_, color| (color == dark).then(|| solid(2, 2)));
    let f = fixture(renderer, none_plans(), limits(4, 4096, 2));
    let source = "flowchart LR\n  A --> B";

    assert!(f.cache.image_at(source, dark, 1).is_none());
    f.cache.settle();
    assert!(f.cache.image_at(source, dark, 1).is_some());
    assert!(f.cache.poll());

    assert!(f.cache.image_at(source, light, 2).is_some());
    f.cache.settle();
    assert!(
        f.cache.image_at(source, light, 2).is_none(),
        "invalid is final; the old theme is not reused"
    );
}

#[test]
fn a_theme_transition_keeps_the_old_bitmap_until_the_new_palette_is_ready() {
    let dark = palette(true);
    let light = palette(false);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let renderer: Renderer = Arc::new(move |_, color| {
        if color == dark {
            return Some(solid(2, 2));
        }
        entered_tx.send(()).unwrap();
        wait(&release_rx);
        Some(Rendered {
            scale: 2.0,
            ..solid(4, 4)
        })
    });
    let f = fixture(renderer, none_plans(), limits(4, 4096, 4));
    let source = "flowchart TD\n  A --> B";

    assert!(f.cache.image_at(source, dark, 1).is_none());
    f.cache.settle();
    assert_eq!(
        f.cache.image_at(source, dark, 1).unwrap().image.size(),
        Some([2, 2])
    );
    assert!(f.cache.poll());

    let fallback = f
        .cache
        .image_at(source, light, 2)
        .expect("the old theme stays visible while the new bitmap renders");
    assert_eq!(fallback.image.size(), Some([2, 2]));
    assert_eq!(fallback.scale, 1.0);
    recv(&entered_rx);
    assert!(!f.cache.poll(), "the transition itself is not a completion");

    release_tx.send(()).unwrap();
    f.cache.settle();
    assert!(f.cache.poll());
    let ready = f.cache.image_at(source, light, 2).unwrap();
    assert_eq!(ready.image.size(), Some([4, 4]));
    assert_eq!(ready.scale, 2.0);
    assert_eq!(f.cache.inner.lock().entries.len(), 2);
}

#[test]
fn invalid_and_oversized_inputs_are_negatively_cached_without_redraws() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        None
    });
    let f = fixture(
        renderer,
        none_plans(),
        Limits {
            image_input: 64,
            ..limits(4, 4096, 2)
        },
    );
    let color = palette(false);

    for _ in 0..2 {
        assert!(f.cache.image_at("not a diagram", color, 1).is_none());
        f.cache.settle();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(!f.cache.poll());
    assert_eq!(f.wakes.load(Ordering::SeqCst), 0);

    let huge = "x".repeat(65);
    for _ in 0..2 {
        assert!(f.cache.image_at(&huge, color, 1).is_none());
    }
    assert!(f.cache.image_at("", color, 1).is_none());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "invalid inputs never reach the renderer"
    );
    let state = f.cache.inner.lock();
    assert_eq!(state.entries.len(), 1, "oversized inputs are not retained");
    for entry in state.entries.values() {
        assert!(matches!(entry.value, Value::Invalid));
        assert!(entry.bytes >= entry.source.len() + ENTRY_OVERHEAD);
    }
    drop(state);
    assert_accounting(&f.cache);
}

#[test]
fn entry_and_decoded_bounds_produce_a_visible_working_set_not_thrashing() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(solid(8, 8))
    });
    let f = fixture(renderer, none_plans(), limits(2, 4096, 4));
    let color = palette(false);

    assert!(f.cache.image_at("A", color, 10).is_none());
    assert!(f.cache.image_at("B", color, 10).is_none());
    f.cache.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(f.cache.image_at("A", color, 10).is_some());
    assert!(f.cache.image_at("B", color, 10).is_some());
    for _ in 0..4 {
        assert!(f.cache.image_at("C", color, 10).is_none());
    }
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "extra visible requests must not churn A and B"
    );
    {
        let state = f.cache.inner.lock();
        assert_eq!(state.entries.len(), 2);
        assert!(state.entries.contains_key(&Key::image("A", color)));
        assert!(state.entries.contains_key(&Key::image("B", color)));
        assert!(!state.entries.contains_key(&Key::image("C", color)));
        assert!(
            state
                .entries
                .values()
                .filter(|entry| matches!(entry.value, Value::Ready(Ready::Image(_))))
                .all(|entry| entry.bytes >= 8 * 8 * 4)
        );
    }
    assert_accounting(&f.cache);

    assert!(f.cache.image_at("C", color, 12).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("C", color, 12).is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_accounting(&f.cache);
}

#[test]
fn a_bitmap_larger_than_the_budget_is_never_retained() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(solid(16, 16))
    });
    let f = fixture(renderer, none_plans(), limits(4, 300, 2));
    let color = palette(false);

    assert!(f.cache.image_at("H", color, 1).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("H", color, 1).is_none());
    f.cache.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let state = f.cache.inner.lock();
    let entry = state.entries.get(&Key::image("H", color)).unwrap();
    assert!(matches!(entry.value, Value::Invalid));
    assert!(entry.bytes < 16 * 16 * 4);
    drop(state);
    assert_accounting(&f.cache);
}

#[test]
fn decoded_cost_includes_every_mip_level() {
    let renderer: Renderer = Arc::new(|_, _| Some(solid(8, 8)));
    let f = fixture(renderer, none_plans(), limits(2, 4096, 2));
    let color = palette(false);

    assert!(f.cache.image_at("M", color, 1).is_none());
    f.cache.settle();
    let state = f.cache.inner.lock();
    let entry = state.entries.get(&Key::image("M", color)).unwrap();
    let mips = 256 + 64 + 16 + 4;
    assert_eq!(entry.bytes, Key::image("M", color).cost() + mips);
}

#[test]
fn a_stale_completion_is_discarded_and_retry_uses_a_new_attempt() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let a_calls = Arc::new(AtomicUsize::new(0));
    let a_seen = a_calls.clone();
    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_release_tx, a_release_rx) = mpsc::channel();
    let (b_entered_tx, b_entered_rx) = mpsc::channel();
    let (b_release_tx, b_release_rx) = mpsc::channel();
    let a_release_rx = Mutex::new(a_release_rx);
    let b_release_rx = Mutex::new(b_release_rx);
    let renderer: Renderer = Arc::new(move |source, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        match source {
            "A" if a_seen.fetch_add(1, Ordering::SeqCst) == 0 => {
                a_entered_tx.send(()).unwrap();
                wait(&a_release_rx);
            }
            "A" => {}
            "B" => {
                b_entered_tx.send(()).unwrap();
                wait(&b_release_rx);
            }
            _ => return None,
        }
        Some(solid(4, 4))
    });
    let f = fixture(renderer, none_plans(), limits(1, 4096, 2));
    let color = palette(false);

    assert!(f.cache.image_at("A", color, 1).is_none());
    recv(&a_entered_rx);
    assert!(f.cache.image_at("B", color, 3).is_none());
    a_release_tx.send(()).unwrap();
    recv(&b_entered_rx);
    assert!(!f.cache.poll(), "stale A must not request a redraw");
    assert_eq!(f.wakes.load(Ordering::SeqCst), 0);
    {
        let state = f.cache.inner.lock();
        assert_eq!(state.entries.len(), 1);
        assert!(state.entries.contains_key(&Key::image("B", color)));
        assert!(!state.entries.contains_key(&Key::image("A", color)));
    }

    b_release_tx.send(()).unwrap();
    f.cache.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(f.cache.poll());
    assert_eq!(f.wakes.load(Ordering::SeqCst), 1);
    assert!(f.cache.image_at("B", color, 3).is_some());

    assert!(f.cache.image_at("A", color, 5).is_none());
    f.cache.settle();
    assert!(f.cache.image_at("A", color, 5).is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 3, "retry is a fresh render");
    assert_accounting(&f.cache);
}

#[test]
fn an_evicted_render_cannot_publish_into_a_pending_retry_of_the_same_key() {
    let (started, entered) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let gate = Mutex::new(gate);
    let first = AtomicBool::new(true);
    let renderer: Renderer = Arc::new(move |source, _| {
        if first.swap(false, Ordering::SeqCst) {
            started.send(()).unwrap();
            wait(&gate);
            return Some(solid(1, 1));
        }
        (source == "A").then(|| solid(2, 2))
    });
    let f = fixture(renderer, none_plans(), limits(1, 4096, 3));
    let color = palette(false);
    assert!(f.cache.image_at("A", color, 1).is_none());
    recv(&entered);
    assert!(f.cache.image_at("B", color, 2).is_none());
    assert!(f.cache.image_at("A", color, 3).is_none());
    release.send(()).unwrap();
    f.cache.settle();
    let ready = f.cache.image_at("A", color, 3).unwrap();
    assert_eq!(ready.image.size(), Some([2, 2]));
    assert_accounting(&f.cache);
}

#[test]
fn fence_plans_are_deduplicated_and_a_complete_prefix_keeps_the_old_plan() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let planner: Planner = Arc::new(move |markdown| {
        counted.fetch_add(1, Ordering::SeqCst);
        super::plan(markdown)
    });
    let f = fixture(none_images(), planner, limits(4, 16 * 1024, 4));
    let old = "intro\n\n```mermaid\nflowchart TD\n  A --> B\n```\n";
    let new = "intro\n\n```mermaid\nflowchart TD\n  A --> B\n```\n\noutro\n";

    assert!(f.cache.fences_at(old, 1).is_none());
    let _ = f.cache.fences_at(old, 1);
    f.cache.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(f.cache.poll());
    let old_plan = f.cache.fences_at(old, 1).expect("plan is ready");
    assert!(old_plan.bytes() > 0);
    assert!(!f.cache.poll());

    let fallback = f
        .cache
        .fences_at(new, 2)
        .expect("a strict complete-line prefix returns its old plan");
    assert_eq!(fallback.bytes(), old_plan.bytes());
    f.cache.settle();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(f.cache.poll());
    let new_plan = f.cache.fences_at(new, 2).expect("new plan is ready");
    assert!(new_plan.bytes() >= old_plan.bytes());
    assert_eq!(
        f.cache.fences_at(old, 2).expect("old stays cached").bytes(),
        old_plan.bytes()
    );
    assert_eq!(f.cache.fences_at(new, 2).unwrap().bytes(), new_plan.bytes());
}

#[test]
fn markdown_and_individual_diagram_limits_are_independent() {
    let image_calls = Arc::new(AtomicUsize::new(0));
    let counted = image_calls.clone();
    let renderer: Renderer = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(solid(1, 1))
    });
    let f = fixture(
        renderer,
        Arc::new(super::plan),
        Limits {
            image_input: 32,
            markdown_input: 4096,
            ..limits(4, 16 * 1024, 2)
        },
    );
    let markdown = format!(
        "{}\n\n```mermaid\nflowchart TD\n  A --> B\n```\n",
        "x".repeat(80)
    );

    assert!(f.cache.image_at(&markdown, palette(false), 1).is_none());
    assert!(f.cache.fences_at(&markdown, 1).is_none());
    f.cache.settle();
    assert_eq!(image_calls.load(Ordering::SeqCst), 0);
    assert!(f.cache.fences_at(&markdown, 1).is_some());
}

#[test]
fn plain_markdown_negative_is_cached_and_does_not_wake() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let planner: Planner = Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        None
    });
    let f = fixture(none_images(), planner, limits(4, 16 * 1024, 2));

    for _ in 0..3 {
        assert!(
            f.cache
                .fences_at("plain prose without diagrams\n", 1)
                .is_none()
        );
        f.cache.settle();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(!f.cache.poll());
    assert_eq!(f.wakes.load(Ordering::SeqCst), 0);
    assert_accounting(&f.cache);
}

#[test]
fn wakes_are_coalesced_until_the_ui_polls() {
    let f = fixture(none_images(), none_plans(), Limits::default());
    f.cache.inner.signal();
    f.cache.inner.signal();
    assert_eq!(f.wakes.load(Ordering::SeqCst), 1);
    assert!(f.cache.poll());
    assert!(!f.cache.poll());
    f.cache.inner.signal();
    assert_eq!(f.wakes.load(Ordering::SeqCst), 2);
    assert!(f.cache.poll());
}
