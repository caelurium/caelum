use super::*;
use rune::{
    Compositor as _, Env, Runtime,
    render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer},
};

const PIXEL_SIZE: (u32, u32) = (1600, 1240);

#[test]
fn supplied_grid_keeps_its_spacing_colours_and_bounded_atlas() {
    let rows: Vec<_> = SOURCE.lines().collect();
    assert!(rows.len() <= HEIGHT);
    assert_eq!(rows.iter().map(|row| row.len()).max(), Some(WIDTH));
    assert!(
        rows.iter()
            .all(|row| row.bytes().all(|g| GLYPHS.contains(&g)))
    );
    assert_eq!(COLOURS.len(), WIDTH * HEIGHT * 3);
    assert_eq!(ATLAS.len(), 160 * 28);
    let cells = cells();
    assert_eq!(cells.len(), WIDTH * HEIGHT * 4);
    for (y, row) in rows.iter().enumerate() {
        for (x, glyph) in row.bytes().enumerate() {
            let i = y * WIDTH + x;
            let cell = &cells[i * 4..i * 4 + 4];
            if glyph == b' ' {
                assert_eq!(cell, [0, 0, 0, 0]);
            } else {
                assert_eq!(GLYPHS[cell[3] as usize], glyph);
                assert_eq!(&cell[..3], &COLOURS[i * 3..i * 3 + 3]);
            }
        }
    }

    assert!(
        cells
            .as_chunks::<4>()
            .0
            .iter()
            .any(|c| c[2] > c[0].saturating_add(30))
    );
    assert!(
        cells
            .as_chunks::<4>()
            .0
            .iter()
            .any(|c| c[0] > 140 && c[2] > 140)
    );
    assert!(cells.len() + ATLAS.len() < 128 * 1024);
}

#[test]
fn motion_stops_at_rest_and_does_not_jump_after_a_hidden_window() {
    let mut motion = Motion::default();
    assert_eq!(motion.sample(1.0, true), 1.0);
    assert!((motion.sample(1.05, true) - 1.05).abs() < 0.0001);
    assert!((motion.sample(90.0, true) - 1.15).abs() < 0.0001);
    assert_eq!(motion.sample(91.0, false), 0.0);
    assert!(matches!(motion, Motion::Rest));
    assert_eq!(motion.sample(92.0, false), 0.0);
}

struct Draw {
    gpu: Gpu,
    renderer: Renderer,
    target: Offscreen,
    compositor: Compositor,
}

impl Draw {
    fn new() -> Self {
        let gpu = Gpu::headless();
        let renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, PIXEL_SIZE.0, PIXEL_SIZE.1);
        Self {
            gpu,
            renderer,
            target,
            compositor: Compositor::default(),
        }
    }

    fn render(&mut self, rt: &mut Runtime<Workspace>, readback: bool) {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.renderer
            .upload_images(&self.gpu.device, &self.gpu.queue, &mut rt.images);
        self.compositor.render(&mut Frame {
            device: &self.gpu.device,
            queue: &self.gpu.queue,
            encoder: &mut encoder,
            target: &self.target.view,
            format: OFFSCREEN_FORMAT,
            size: PIXEL_SIZE,
            dt: 1.0 / 60.0,
            update_ms: 0.0,
            rt,
            ui: &mut self.renderer,
        });
        if readback {
            self.target.copy(&mut encoder);
        }
        self.renderer.submit(&self.gpu.queue, encoder);
    }

    fn frame(&mut self, rt: &mut Runtime<Workspace>) -> Vec<u8> {
        self.render(rt, true);
        self.target.read(&self.gpu.device)
    }

    fn phase(&mut self, rt: &mut Runtime<Workspace>, phase: f64) -> Vec<u8> {
        self.compositor.motion = Motion::Orbit { phase, last: rt.t };
        self.frame(rt)
    }
}

fn advance(rt: &mut Runtime<Workspace>, seconds: f64) {
    for _ in 0..(seconds * 60.0) as usize {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn gpu_home_animates_without_commits_and_stops_for_motion_theme_and_navigation() {
    let app = crate::spec();
    let mut state = crate::evaluation::design();
    crate::home::scene(&mut state, "home");
    let (wake, redraw) = mpsc::channel();
    state.live.as_mut().unwrap().media = crate::media::State::new(std::sync::Arc::new(move || {
        let _ = wake.send(());
    }));
    let mut rt = Runtime::new(state, app.view, (800.0, 620.0), Env::new(true, 2.0));
    rt.track_marks = true;
    rt.poll = app.poll;
    rt.frame(0.0);
    // Image::wait can return before the cache signals its final redraw.
    redraw
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    crate::live::live(&rt.state)
        .home
        .background
        .borrow()
        .as_ref()
        .unwrap()
        .image
        .wait()
        .unwrap();
    advance(&mut rt, 1.0);
    let mut draw = Draw::new();
    assert!(!draw.compositor.draws_own());
    let before = draw.frame(&mut rt);
    assert!(draw.compositor.draws_own());
    assert!(draw.compositor.animating());
    let commits = rt.stats.commits;

    // Motion caps steps at 100 ms. Sample 200 ms of movement, then keep
    // polling for the full three seconds without reading back unused frames.
    advance(&mut rt, 0.1);
    draw.render(&mut rt, false);
    advance(&mut rt, 0.1);
    let travelled = travelled_ink(&before, &draw.frame(&mut rt), PIXEL_SIZE.0 as usize);
    advance(&mut rt, 2.8);
    let after = draw.frame(&mut rt);
    assert_eq!(
        rt.stats.commits, commits,
        "animation must not rebuild the editor"
    );
    let changed = before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 200,
        "the actual shader must animate: {changed} pixels"
    );
    assert!(
        travelled > 100,
        "characters must visibly move within 200 ms, not just change brightness: {travelled}"
    );
    assert!(
        rt.elements().len() < 500,
        "characters must not become UI nodes"
    );

    rt.update(|s, _| crate::home::destination_picker(s));
    advance(&mut rt, 0.3);
    assert!(rt.find("project-picker").is_some());
    draw.render(&mut rt, false);
    assert!(
        draw.compositor.animating(),
        "opening the picker paused Home"
    );
    rt.update(|s, _| crate::home::destination_picker(s));

    rt.set_system_reduced_motion(true);
    advance(&mut rt, 1.0);
    let still = draw.frame(&mut rt);
    assert!(draw.compositor.draws_own());
    assert!(!draw.compositor.animating());
    advance(&mut rt, 1.0);
    assert_eq!(
        draw.frame(&mut rt),
        still,
        "Reduce Motion holds a static coloured frame"
    );

    rt.set_system_reduced_motion(false);
    rt.update(|s, _| s.live.as_mut().unwrap().app.preferences.theme = "light".into());
    advance(&mut rt, 1.0);
    draw.render(&mut rt, false);
    assert!(!draw.compositor.animating());
    assert!(!draw.compositor.draws_own());
    assert!(rt.find("home-ascii").is_none());
    assert!(
        !crate::live::live(&rt.state)
            .home
            .background
            .borrow()
            .as_ref()
            .unwrap()
            .dark
    );

    rt.update(|s, _| s.live.as_mut().unwrap().app.preferences.theme = "dark".into());
    advance(&mut rt, 1.0);
    draw.render(&mut rt, false);
    assert!(draw.compositor.animating());
    assert!(draw.compositor.draws_own());
    rt.update(|s, _| {
        s.live.as_mut().unwrap().panels.screen = crate::panels::Screen::Conversation;
    });
    advance(&mut rt, 1.0);
    draw.render(&mut rt, false);
    assert!(!draw.compositor.animating());
    assert!(!draw.compositor.draws_own());
    assert!(rt.find("home-ascii").is_none());
    assert!(
        crate::live::live(&rt.state)
            .home
            .background
            .borrow()
            .is_none()
    );
}

#[test]
fn gpu_art_keeps_its_shape_with_shimmer_stars_and_a_smooth_loop() {
    let mut rt = Runtime::new(
        crate::evaluation::design(),
        |_, cx| {
            rune::el()
                .w_full()
                .h_full()
                .child(view(cx.is_reduced_motion()))
        },
        (800.0, 620.0),
        Env::new(true, 2.0),
    );
    rt.track_marks = true;
    rt.set_system_reduced_motion(true);
    advance(&mut rt, 1.0);
    let mut draw = Draw::new();
    let still = draw.frame(&mut rt);
    rt.set_system_reduced_motion(false);
    advance(&mut rt, 0.1);
    let spinning = draw.phase(&mut rt, 3.25);

    let (blank_rows, displaced) = still
        .as_chunks::<{ PIXEL_SIZE.0 as usize * 4 }>()
        .0
        .iter()
        .zip(
            spinning
                .as_chunks::<{ PIXEL_SIZE.0 as usize * 4 }>()
                .0
                .iter(),
        )
        .filter(|(row, _)| {
            row.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|c| *c < 24))
        })
        .fold((0, 0), |(rows, ink), (_, row)| {
            let moved = row
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[..3].iter().any(|c| *c > 90))
                .count();
            (rows + 1, ink + moved)
        });
    assert!(
        blank_rows > 50,
        "the reference must include empty scanlines"
    );
    assert_eq!(displaced, 0, "the disc must keep its original row geometry");

    let sky = PIXEL_SIZE.0 as usize * 100 * 4;
    let stars = still[..sky]
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3].iter().any(|c| *c > 64))
        .count();
    assert!((8..1000).contains(&stars), "a sparse star field: {stars}");
    assert_eq!(
        travelled_ink(&still[..sky], &spinning[..sky], PIXEL_SIZE.0 as usize),
        0,
        "stars must not drift with the disc"
    );

    let before = draw.phase(&mut rt, 1.0);
    let after = draw.phase(&mut rt, 9.0);
    let (brighter, dimmer) = before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a[..3].iter().any(|c| *c > 90) && b[..3].iter().any(|c| *c > 90))
        .fold((0, 0), |(brighter, dimmer), (a, b)| {
            let delta =
                i16::from(*b[..3].iter().max().unwrap()) - i16::from(*a[..3].iter().max().unwrap());
            (
                brighter + usize::from(delta > 4),
                dimmer + usize::from(delta < -4),
            )
        });
    assert!(
        brighter > 500 && dimmer > 500,
        "individual characters must shimmer independently: {brighter} brighter, {dimmer} dimmer"
    );

    let end = draw.phase(&mut rt, PERIOD - 1.0 / 60.0);
    advance(&mut rt, 1.0 / 30.0);
    let start = draw.frame(&mut rt);
    let difference = end
        .iter()
        .zip(&start)
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum::<u64>();
    assert!(
        difference as f64 / (end.len() as f64) < 2.0,
        "the long cycle must wrap smoothly"
    );
}

fn travelled_ink(before: &[u8], after: &[u8], width: usize) -> usize {
    let height = after.len() / (width * 4);
    (1..height - 1)
        .flat_map(|y| (1..width - 1).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let at = (y * width + x) * 4;
            after[at..at + 3].iter().copied().max().unwrap() > 90
                && (y - 1..=y + 1).all(|row| {
                    (x - 1..=x + 1).all(|col| {
                        let old = (row * width + col) * 4;
                        before[old..old + 3].iter().copied().max().unwrap() < 24
                    })
                })
        })
        .count()
}
