use super::*;
use crate::terminal::{PtySession, Tab, TerminalId};
use rune::{
    Env, Runtime,
    render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer},
    text::TextSystem,
};

fn terminal(bytes: &str, cols: u16, rows: u16, scale: f32) -> (Runtime<Tab>, f32) {
    let app = crate::spec();
    let fonts = TextSystem::new(app.fonts, app.families);
    let width = Cells::new(&crate::theme::kit(true), scale).width;
    let tab = Tab {
        id: TerminalId(0),
        owner: String::new(),
        title: String::new(),
        scrollback_rows: 0.0,
        session: PtySession::fixture(cols, rows, bytes.as_bytes()),
        viewport: Default::default(),
    };
    let mut rt = Runtime::with_text(
        tab,
        |tab, cx| {
            let k = crate::theme::kit(true);
            screen(tab, Cells::new(&k, cx.env().scale), true, &k)
        },
        (320.0, 120.0),
        Env::new(true, scale),
        fonts,
    );
    rt.frame(0.0);
    (rt, width)
}

#[test]
fn alternate_screen_has_solid_backgrounds_and_connected_borders() {
    // Clear to a true-colour background, then overwrite just parts of it,
    // including wide cells and changes of foreground within the same row.
    let frame = "\x1b[?1049h\x1b[?25l\x1b[48;2;16;32;64m\x1b[2J\x1b[38;2;255;255;255m\
                 ┌──────────┐\r\n\
                 │\x1b[1;31m界e\u{301}\x1b[22;38;2;255;255;255m\x1b[12G│\r\n\
                 │\x1b[12G│\r\n\
                 └──────────┘\r\n\
                 \x1b[38;5;196;48;5;21m▀▀▄▄█\x1b[7m   \x1b[3;6H";
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    for scale in [1.0, 2.0] {
        let (mut rt, width) = terminal(frame, 12, 5, scale);
        let target = Offscreen::new(&gpu.device, (320.0 * scale) as u32, (120.0 * scale) as u32);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let rgba = target.read(&gpu.device);
        let pixel = |x: usize, y: usize| {
            let start = (y * target.width as usize + x) * 4;
            &rgba[start..start + 3]
        };
        let x = |col: f32| (col * width * scale).round() as usize;
        let y = |row: f32| (row * CELL_H * scale).round() as usize;
        for row in y(0.5)..y(3.5) {
            for col in [0., 11.] {
                assert!(
                    (x(col)..x(col + 1.)).any(|i| pixel(i, row)[0] > 200),
                    "broken border at {col}, pixel row {row} ({scale}x)"
                );
            }
        }
        for col in x(1.)..x(11.) {
            assert!((y(0.)..y(1.)).any(|j| pixel(col, j)[0] > 200));
        }
        for row in y(0.)..y(4.) {
            assert_eq!(pixel(0, row), [16, 32, 64]);
        }
        for row in y(1.)..y(3.) {
            for col in x(5.)..x(11.) {
                assert_eq!(pixel(col, row), [16, 32, 64], "gap at {col},{row}");
            }
        }
        // Indexed red on blue, then inverse spaces: each half-block meets
        // its neighbour and fills the entire corresponding half-row.
        for col in 0..x(8.) {
            let red = [255, 0, 0];
            let blue = [0, 0, 255];
            let upper = if (x(2.)..x(4.)).contains(&col) {
                blue
            } else {
                red
            };
            let lower = if col < x(2.) { blue } else { red };
            assert_eq!(pixel(col, y(4.)), upper);
            assert_eq!(pixel(col, y(5.) - 1), lower);
        }
    }
}

#[test]
fn selection_uses_terminal_columns_and_copies_the_original_unicode() {
    for prefix in ["⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿", "日本語日本語"] {
        let input = format!("│{prefix}e\u{301} result│\r\n└─────┘");
        let (mut rt, width) = terminal(&input, 28, 4, 1.);
        let start = 15. * width;
        rt.pointer_down(start, 10.);
        rt.pointer_move(start + 6. * width, 10.);
        rt.pointer_up(start + 6. * width, 10.);
        assert_eq!(rt.selected_text().as_deref(), Some("result"), "{prefix}");
        let frame = rt.frame_snapshot(0.);
        assert!(frame.snapshot.commands.iter().any(|paint| matches!(paint,
            rune::runtime::PaintCommand::Fill { role: "selection", color, .. }
                if *color == crate::theme::selection(&crate::theme::kit(true))
        )));
        rt.pointer_down(1., 10.);
        rt.pointer_move(150., 30.);
        rt.pointer_up(150., 30.);
        assert_eq!(rt.selected_text().unwrap(), input.replace('\r', ""));
    }
}

#[test]
fn cursor_covers_a_wide_character_and_disappears_in_scrollback() {
    let (mut rt, width) = terminal("old\r\nnew\r\n> 界\x1b[4G", 12, 2, 1.);
    let cursor = [
        (width * 2.).round(),
        CELL_H,
        (width * 4.).round() - (width * 2.).round(),
        CELL_H,
    ];
    assert!(rt.instances.iter().any(|i| i.rect == cursor));
    rt.update(|tab, _| tab.scrollback_rows = 1.);
    rt.frame(0.);
    assert!(!rt.instances.iter().any(|i| i.rect == cursor));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("old"))
    );
    rt.update(|tab, _| tab.scrollback_rows = 0.);
    rt.frame(0.);
    assert!(rt.instances.iter().any(|i| i.rect == cursor));
}
