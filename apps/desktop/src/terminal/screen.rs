//! ANSI cell painting for the terminal grid.
use rune::{Color, El, Span, TextStyle, text};
use rune_kit::Kit;

pub(crate) const CELL_W: f32 = 6.9;
pub(crate) const CELL_H: f32 = 17.0;

pub(crate) struct ScreenView<'a> {
    pub screen: &'a vt100::Screen,
    pub cols: u16,
    pub cursor_row: u16,
    pub cursor_col: u16,
    pub cursor_visible: bool,
    pub focused: bool,
    pub mono: &'a TextStyle,
    pub k: &'a Kit,
}

impl ScreenView<'_> {
    pub(crate) fn line(&self, row: u16) -> El {
        let mut last = 0usize;
        for col in 0..self.cols {
            let Some(cell) = self.screen.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            if !cell.contents().trim().is_empty()
                || cell.bgcolor() != vt100::Color::Default
                || cell.inverse()
            {
                last = usize::from(col) + 1;
            }
        }
        if self.cursor_row == row && self.cursor_visible {
            last = last.max(usize::from(self.cursor_col) + 1);
        }
        let mut line = String::new();
        let mut spans: Vec<(usize, usize, CellStyle)> = Vec::new();
        for col in 0..last as u16 {
            let Some(cell) = self.screen.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let cursor = self.cursor_visible && self.cursor_row == row && self.cursor_col == col;
            let style = style(cell, cursor, self.focused, self.k);
            let start = line.len();
            if cell.contents().is_empty() {
                line.push(' ');
            } else {
                line.push_str(cell.contents());
            }
            match spans.last_mut() {
                Some((_, end, previous)) if *previous == style => *end = line.len(),
                _ => spans.push((start, line.len(), style)),
            }
        }
        let spans: Vec<Span> = spans
            .into_iter()
            .map(|(start, end, style)| {
                let mut span = Span::new(start, end).color(style.fg);
                if style.bold {
                    span = span.weight(600.0);
                }
                if style.italic {
                    span = span.italic();
                }
                if style.underline {
                    span = span.underline(style.fg);
                }
                if let Some(bg) = style.bg {
                    span = span.bg(bg, 0.0);
                }
                span
            })
            .collect();
        text(line)
            .font(*self.mono)
            .color(self.k.c.text_base)
            .nowrap()
            .spans(spans)
            .selectable(true)
            .w_full()
            .h(CELL_H)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CellStyle {
    fg: Color,
    bg: Option<Color>,
    bold: bool,
    italic: bool,
    underline: bool,
}

fn style(cell: &vt100::Cell, cursor: bool, focused: bool, k: &Kit) -> CellStyle {
    let mut fg = ansi(cell.fgcolor(), k).unwrap_or(k.c.text_base);
    let mut bg = ansi(cell.bgcolor(), k);
    if cell.inverse() {
        let inverse_bg = bg.unwrap_or(k.c.bg_base);
        bg = Some(fg);
        fg = inverse_bg;
    }
    if cell.dim() {
        fg = fg.mix(k.c.bg_base, 0.35);
    }
    if cursor {
        bg = Some(if focused {
            k.c.text_base
        } else {
            k.alpha(k.c.text_base, 0.32)
        });
        if focused {
            fg = k.c.bg_base;
        }
    }
    CellStyle {
        fg,
        bg,
        bold: cell.bold(),
        italic: cell.italic(),
        underline: cell.underline(),
    }
}

fn ansi(color: vt100::Color, k: &Kit) -> Option<Color> {
    Some(match color {
        vt100::Color::Default => return None,
        vt100::Color::Idx(0) => k.c.text_muted,
        vt100::Color::Idx(1) => k.c.danger.fg,
        vt100::Color::Idx(2) => k.c.success.fg,
        vt100::Color::Idx(3) => k.c.warning.fg,
        vt100::Color::Idx(4) => k.c.info.fg,
        vt100::Color::Idx(5) => k.c.danger.fg.mix(k.c.info.fg, 0.5),
        vt100::Color::Idx(6) => k.c.success.fg.mix(k.c.info.fg, 0.5),
        vt100::Color::Idx(7) => k.c.text_base,
        vt100::Color::Idx(8) => k.c.text_faint,
        vt100::Color::Idx(9) => k.c.danger.fg.mix(k.c.text_base, 0.25),
        vt100::Color::Idx(10) => k.c.success.fg.mix(k.c.text_base, 0.25),
        vt100::Color::Idx(11) => k.c.warning.fg.mix(k.c.text_base, 0.25),
        vt100::Color::Idx(12) => k.c.info.fg.mix(k.c.text_base, 0.25),
        vt100::Color::Idx(13) => k.c.danger.fg.mix(k.c.info.fg, 0.65),
        vt100::Color::Idx(14) => k.c.success.fg.mix(k.c.info.fg, 0.65),
        vt100::Color::Idx(15) => k.c.text_base,
        vt100::Color::Idx(index) => indexed(index),
        vt100::Color::Rgb(red, green, blue) => rgb(red, green, blue),
    })
}

fn indexed(index: u8) -> Color {
    let value = match index {
        16..=231 => {
            let index = index - 16;
            let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            [level(index / 36), level((index % 36) / 6), level(index % 6)]
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            [level, level, level]
        }
        _ => [128, 128, 128],
    };
    rgb(value[0], value[1], value[2])
}

fn rgb(red: u8, green: u8, blue: u8) -> Color {
    rune::color::hex(&format!("#{red:02x}{green:02x}{blue:02x}")).unwrap_or(Color::WHITE)
}
