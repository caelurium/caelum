//! Keep one viewport per tab. Rune retains shaping and paint work on the GridRow itself.
use std::rc::Rc;

use rune::{El, GridRow, col, grid};
use rune_kit::Kit;

use super::{CELL_H, Cells, line};

#[derive(Default)]
pub(in crate::terminal) struct Viewport {
    rows: Vec<Row>,
    top: usize,
    cols: u16,
    appearance: u64,
}

#[derive(Default)]
struct Row {
    cells: Vec<vt100::Cell>,
    cursor: Option<(u16, bool)>,
    painted: Option<(Rc<GridRow>, El)>,
}

impl Viewport {
    pub(super) fn capture(
        &mut self,
        screen: &mut vt100::Screen,
        scroll: usize,
        exited: bool,
        focused: bool,
    ) {
        let (rows, cols) = screen.size();
        let (rows, cols) = (rows.get(), cols.get());
        if screen.scrollback() != scroll {
            screen.set_scrollback(scroll);
        }
        let cursor = (screen.scrollback() == 0 && !screen.hide_cursor() && !exited)
            .then(|| screen.cursor_position());

        // Align overlapping rows on a wheel step or new output. History can
        // wrap, clear or resize, so always verify the cells before reuse.
        let top = screen.scrollback_len() - screen.scrollback();
        self.rows.resize_with(rows.into(), Row::default);
        let shift = top.abs_diff(self.top).min(self.rows.len());
        if top > self.top {
            self.rows.rotate_left(shift);
        } else if top < self.top {
            self.rows.rotate_right(shift);
        }
        self.top = top;
        self.cols = cols;
        for (y, row) in self.rows.iter_mut().enumerate() {
            let y = y as u16;
            let caret = cursor
                .filter(|&(r, _)| r == y)
                .map(|(_, x)| (x.min(cols - 1), focused));
            let cells = (0..cols).map_while(|x| screen.cell(y, x));
            if !cells.clone().eq(&row.cells) {
                row.cells.clear();
                row.cells.reserve(cols.into());
                row.cells.extend(cells.cloned());
                row.painted = None;
            }
            if row.cursor != caret {
                row.cursor = caret;
                row.painted = None;
            }
        }
        // The tab owns the offset. Leaving vt100 scrolled makes the reader
        // maintain a historical viewport for every incoming line.
        if screen.scrollback() != 0 {
            screen.set_scrollback(0);
        }
    }

    pub(super) fn draw(&mut self, cells: Cells, k: &Kit, appearance: u64) -> El {
        let mut painted = Vec::with_capacity(self.rows.len());
        let mut lines = col().w_full().selection_group(true);
        for (y, row) in self.rows.iter_mut().enumerate() {
            if self.appearance != appearance {
                row.painted = None;
            }
            let (grid_row, source) = row.painted.get_or_insert_with(|| {
                let (paint, source) = line(&row.cells, cells, row.cursor, k);
                (Rc::new(paint), source)
            });
            painted.push(Rc::clone(grid_row));
            // Hit targets stay keyed to screen positions as content moves.
            lines = lines.child(source.clone().key(format!("terminal-line-{y}")));
        }
        self.appearance = appearance;
        col()
            .w_full()
            .child(
                grid(self.cols, cells.width, CELL_H, painted)
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .a11y_hidden(),
            )
            .child(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::PtySession;

    #[test]
    fn scrolling_reuses_shaped_rows_but_rechecks_ink_and_cursor() {
        let session = PtySession::fixture(16, 3, b"one\r\ntwo\r\nthree\r\nfour");
        let mut parser = session.parser();
        let k = crate::theme::kit(true);
        let cells = Cells::new(&k, 1.);
        let mut viewport = Viewport::default();
        let painted = |v: &Viewport, y: usize| Rc::clone(&v.rows[y].painted.as_ref().unwrap().0);
        viewport.capture(parser.screen_mut(), 0, false, true);
        viewport.draw(cells, &k, 1);
        let two = painted(&viewport, 0);
        let three = painted(&viewport, 1);
        viewport.capture(parser.screen_mut(), 1, false, true);
        viewport.draw(cells, &k, 1);
        assert!(Rc::ptr_eq(&two, &painted(&viewport, 1)));
        assert!(Rc::ptr_eq(&three, &painted(&viewport, 2)));
        assert_eq!(parser.screen().scrollback(), 0);

        // Same text, but the first line has new ink and the second a cursor.
        parser.process(b"\x1b[H\x1b[31mtwo\x1b[2;1H");
        viewport.capture(parser.screen_mut(), 0, false, true);
        viewport.draw(cells, &k, 1);
        assert!(!Rc::ptr_eq(&two, &painted(&viewport, 0)));
        assert!(!Rc::ptr_eq(&three, &painted(&viewport, 1)));
        let red = painted(&viewport, 0);
        viewport.draw(cells, &crate::theme::kit(false), 2);
        assert!(!Rc::ptr_eq(&red, &painted(&viewport, 0)));
    }
}
