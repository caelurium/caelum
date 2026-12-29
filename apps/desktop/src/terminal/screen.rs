//! Paint VT cells at the same pitch the PTY was sized for.
use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{Color, El, GridRow, Shape, Span, TextStyle, text};
use rune_kit::Kit;

mod graphics;
#[cfg(test)]
mod tests;
mod viewport;

pub(super) use viewport::Viewport;

pub(crate) const CELL_H: f32 = 20.0;

#[derive(Clone, Copy)]
pub(crate) struct Cells {
    font: TextStyle,
    pub width: f32,
    scale: f32,
}

impl Cells {
    pub(crate) fn new(k: &Kit, scale: f32) -> Self {
        let mut font = TextStyle {
            size: 13.0,
            line_height: CELL_H,
            features: "'kern' 0, 'liga' 0, 'clig' 0, 'calt' 0",
            ..k.ty.mono
        };
        // A proportional code font cannot define a terminal column.
        if !matches!(rune::text::ascii_metrics(font), Some((_, _, true))) {
            font.family = rune::Family::Named(crate::theme::families().1);
        }
        Self {
            font,
            width: rune::text::advance("0", font),
            scale,
        }
    }
}

pub(crate) fn screen(tab: &super::Tab, cells: Cells, focused: bool, k: &Kit) -> El {
    let scroll = tab.scrollback_rows.round() as usize;
    let exited = tab.session.has_exited();
    let mut appearance = DefaultHasher::new();
    (
        cells.font,
        cells.width.to_bits(),
        cells.scale.to_bits(),
        rune::text::font_epoch(),
        &k.c,
        k.selection(),
        k.alpha(k.c.text_base, 0.32),
    )
        .hash(&mut appearance);
    let appearance = appearance.finish();
    let version = (
        tab.id,
        tab.session.revision(),
        exited,
        scroll,
        focused,
        appearance,
    );
    rune::memo("terminal-grid", version, || {
        let mut viewport = tab.viewport.borrow_mut();
        // Release the parser before measuring text, building shapes or touching Rune.
        viewport.capture(tab.session.parser().screen_mut(), scroll, exited, focused);
        viewport.draw(cells, k, appearance)
    })
}

fn line(row: &[vt100::Cell], cells: Cells, cursor: Option<(u16, bool)>, k: &Kit) -> (GridRow, El) {
    let cols = row.len() as u16;
    let mut line = String::with_capacity(row.len());
    let mut source = SelectableLine::default();
    let mut spans: Vec<Span> = Vec::new();
    let mut fills: Vec<(u16, u16, Color)> = Vec::new();
    let mut pinned = Vec::new();
    let mut shape = Shape::new();
    let mut previous = None;
    for (col, cell) in row.iter().enumerate() {
        let col = col as u16;
        if cell.is_wide_continuation() {
            continue;
        }
        let end = (col + if cell.is_wide() { 2 } else { 1 }).min(cols);
        let caret = cursor
            .filter(|(x, _)| (col..end).contains(x))
            .map(|(_, focused)| focused);
        let (style, background) = style(cell, caret, k);
        // A background is a run of whole cells, independent of changes of ink
        // or font. This includes erased spaces and both halves of wide cells.
        if let Some(bg) = background {
            match fills.last_mut() {
                Some((_, to, color)) if *to == col && *color == bg => *to = end,
                _ => fills.push((col, end, bg)),
            }
        }
        let value = cell.contents();
        source.push(value, end - col, cells);
        // One ASCII byte per column. Fallback fonts and multi-codepoint cells
        // get their own origin and never change the advance of the next cell.
        if value.len() <= 1 {
            line.push_str(if value.is_empty() { " " } else { value });
        } else {
            line.push_str(if end - col == 2 { "  " } else { " " });
            if !graphics::draw(&mut shape, value, cells, col, style.fg) {
                pinned.push((col, end - col, value, style));
            }
        }
        if previous == Some(style)
            && let Some(span) = spans.last_mut()
        {
            span.end = end.into();
        } else {
            spans.push(style.span(col, end));
            previous = Some(style);
        }
    }
    let mut painted = GridRow::new(line, spans, cells.font).shape(shape);
    for (from, to, bg) in fills {
        painted = painted.fill(from, to, bg);
    }
    for (col, width, value, style) in pinned {
        let mut font = cells.font;
        if style.bold {
            font.weight = 600.0;
        }
        font.italic = style.italic;
        painted = painted.cell(col, width, value, font, style.fg);
    }
    (painted, source.view(cells, k))
}

/// Rune's grid paints cells but doesn't provide native text selection. Keep
/// the original UTF-8 over it for hit testing, accessibility and copy.
#[derive(Default)]
struct SelectableLine {
    text: String,
    spaces: usize,
    spans: Vec<Span>,
}

impl SelectableLine {
    fn push(&mut self, value: &str, width: u16, cells: Cells) {
        // Preserve spaces written by the shell, but omit unused trailing cells.
        if value.is_empty() {
            self.spaces += 1;
            return;
        }
        self.text.extend(std::iter::repeat_n(' ', self.spaces));
        self.spaces = 0;
        let start = self.text.len();
        self.text.push_str(value);
        if value.len() <= 1 {
            return;
        }
        // Match hit targets to columns even where fallback glyphs (e.g. Braille
        // or CJK) have a different natural advance from the monospace face.
        let advance = rune::text::advance(value, cells.font);
        let target = f32::from(width) * cells.width;
        if advance > 0.0 && (advance - target).abs() > 0.001 {
            let size = cells.font.size * target / advance;
            if let Some(last) = self.spans.last_mut()
                && last.end as usize == start
                && last.size == Some(size)
            {
                last.end = self.text.len() as u32;
            } else {
                self.spans
                    .push(Span::new(start, self.text.len()).size(size));
            }
        }
    }

    fn view(self, cells: Cells, k: &Kit) -> El {
        text(self.text)
            .font(cells.font)
            .spans(self.spans)
            .color(Color::TRANSPARENT)
            .selection_color(k.selection())
            .nowrap()
            .selectable(true)
            .w_full()
            .h(CELL_H)
            .clip_rounded(0.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CellStyle {
    fg: Color,
    bold: bool,
    italic: bool,
    underline: bool,
}

impl CellStyle {
    fn span(self, col: u16, end: u16) -> Span {
        let mut span = Span::new(col.into(), end.into()).color(self.fg);
        if self.bold {
            span = span.bold();
        }
        if self.italic {
            span = span.italic();
        }
        if self.underline {
            span = span.underline(self.fg);
        }
        span
    }
}

fn style(cell: &vt100::Cell, cursor: Option<bool>, k: &Kit) -> (CellStyle, Option<Color>) {
    let mut fg = ansi(cell.fgcolor(), k).unwrap_or(k.c.text_base);
    let mut bg = ansi(cell.bgcolor(), k);
    if cell.inverse() {
        let inverse_bg = bg.unwrap_or(k.c.layer_01);
        bg = Some(fg);
        fg = inverse_bg;
    }
    if cell.dim() {
        fg = fg.mix(k.c.layer_01, 0.35);
    }
    if let Some(focused) = cursor {
        bg = Some(if focused {
            k.c.text_base
        } else {
            k.alpha(k.c.text_base, 0.32)
        });
        if focused {
            fg = k.c.layer_01;
        }
    }
    let ink = CellStyle {
        fg,
        bold: cell.bold(),
        italic: cell.italic(),
        underline: cell.underline(),
    };
    (ink, bg)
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
    let channel = |c: u8| rune::color::srgb_decode(f32::from(c) / 255.0);
    Color {
        r: channel(red),
        g: channel(green),
        b: channel(blue),
        a: 1.0,
    }
}
