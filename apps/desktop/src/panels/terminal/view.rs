//! Terminal pane drawing: header, tab strip, live screen and resize edge.
use rune::{Cursor, Drag, El, Phase, TextStyle, Tx, col, row};
use rune_kit::{Kit, ScrollBar, glyphs};

use crate::{Workspace, live::live_mut, quiet_button, ui};

use super::{
    SCREEN_PAD, State, active_id, availability, close_terminal, hide, new_terminal, resize,
    scroll_terminal, select_terminal, terminal_key, terminal_owner,
};

const PANE_INSET: f32 = 10.0;
const HANDLE_H: f32 = 8.0;
const HEADER_H: f32 = 34.0;
const MIN_PANE_H: f32 = 148.0;
const MIN_WORKING_H: f32 = 300.0;
const DEFAULT_RATIO: f32 = 1.0 / 3.0;
const MAX_RATIO: f32 = 0.55;

fn window_height(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        720.0
    }
}

fn height_bounds(value: f32) -> (f32, f32) {
    let window = window_height(value);
    let maximum = (window * MAX_RATIO)
        .min(window - MIN_WORKING_H)
        .max(MIN_PANE_H);
    (MIN_PANE_H, maximum)
}

fn pane_height(state: &State, value: f32) -> f32 {
    let (minimum, maximum) = height_bounds(value);
    let height = if state.height.is_finite() && state.height > 0.0 {
        state.height
    } else {
        window_height(value) * DEFAULT_RATIO
    };
    height.clamp(minimum, maximum)
}

fn status_label(message: impl Into<String>, color: rune::Color, k: &Kit) -> El {
    ui::caption(message, k).color(color).padding(10.0).wrap()
}

pub(crate) fn pane(s: &Workspace, k: &Kit, window_height: f32) -> El {
    let Some(l) = s.live.as_ref() else {
        return rune::el();
    };
    let height = pane_height(&l.panels.terminal, window_height);
    let owner = terminal_owner(l);
    let project = owner.as_deref().map_or_else(
        || "Terminal".into(),
        |owner| match caelum_core::remote::native::checkout_id(owner) {
            Some(id) => l
                .app
                .remote
                .saved
                .checkouts
                .get(id)
                .map_or_else(|| id.to_owned(), |checkout| checkout.title().to_owned()),
            None => crate::checkouts::checkout_label(&l.app, owner),
        },
    );
    let available = availability(l, owner.as_deref());
    let tabs: Vec<&crate::terminal::Tab> = match owner.as_deref() {
        Some(owner) => l.panels.terminals.tabs_for(owner).collect(),
        None => Vec::new(),
    };
    let active = owner
        .as_deref()
        .and_then(|owner| l.panels.terminals.get(active_id(l, owner)?));
    let mono = TextStyle {
        size: 11.5,
        line_height: crate::terminal::CELL_H,
        ..k.ty.mono
    };
    let close = active.map(|tab| (tab.owner.clone(), tab.id));

    let mut strip = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .center_y()
        .clip_rounded(0.0)
        .role("tablist")
        .label("Terminal sessions");
    for tab in &tabs {
        let id = tab.id;
        let tab_owner = tab.owner.clone();
        let selected = active.is_some_and(|active| active.id == id);
        strip = strip.child(
            ui::tab(&tab.title, selected, k)
                .h(26.0)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    select_terminal(s, tab_owner.clone(), id, tx);
                })
                .key(format!("terminal-tab-{}", id.0)),
        );
    }

    let spawn_owner = owner.clone();
    let header = row()
        .w_full()
        .h(HEADER_H)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .child(ui::caption(project, k).max_w(150.0).truncate().shrink())
        .child(strip)
        .children(
            active
                .filter(|tab| tab.session.has_exited())
                .map(|_| ui::caption("Exited", k).color(k.c.text_faint)),
        )
        .child(
            quiet_button(&crate::PLUS, "New terminal")
                .disabled(available.is_err() || tabs.len() >= crate::terminal::MAX_TABS)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    if let Some(owner) = spawn_owner.clone() {
                        new_terminal(s, owner, tx);
                    }
                })
                .build(k)
                .key("terminal-new")
                .help("Open another shell in this checkout"),
        )
        .child(
            quiet_button(&glyphs::CLOSE, "Close terminal")
                .disabled(close.is_none())
                .on_press_tx(move |s: &mut Workspace, tx| {
                    if let Some((owner, id)) = close.clone() {
                        close_terminal(s, owner, id, tx);
                    }
                })
                .build(k)
                .key("terminal-close")
                .help("Close this shell"),
        )
        .child(
            rune::el()
                .w(1.0)
                .h(16.0)
                .fill(k.c.border_weak)
                .a11y_hidden(),
        )
        .child(
            quiet_button(&glyphs::CHEVRON_DOWN, "Hide terminal")
                .on_press_tx(hide)
                .build(k)
                .key("terminal-hide")
                .help("Hide the terminal pane; the shell keeps running"),
        );

    let pending = owner
        .as_deref()
        .is_some_and(|owner| l.panels.terminal.pending.as_deref() == Some(owner));
    let status = if let Some(notice) = &l.panels.terminal.notice
        && owner.as_deref() == Some(notice.owner.as_str())
    {
        Some(status_label(&notice.message, k.c.danger.fg, k))
    } else if pending {
        Some(status_label("Connecting to the VM…", k.c.text_muted, k))
    } else if let Err(reason) = &available {
        Some(status_label(reason, k.c.text_faint, k))
    } else {
        None
    };

    let focused = l.focus_key.as_deref() == Some("terminal-screen");
    let screen = if let Some(tab) = active {
        // Each PTY needs its own layout watch, including when navigation changes
        // the displayed checkout without changing the pane's dimensions.
        col()
            .key(format!("terminal-viewport-{}", tab.id.0))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(terminal_screen(tab, &mono, focused, k))
    } else {
        col().w_full().grow(1.0).min_h(0.0)
    };

    let rim = if k.dark {
        k.c.border_strong.mix(k.c.bg_base, 0.25)
    } else {
        k.c.border_base
    };
    let mut surface = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(k.radius.lg)
        .clip_rounded(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, rim)
        .padding(1.0)
        .on_press(|_: &mut Workspace| {})
        .child(header)
        .child(ui::divider(k));
    if let Some(status) = status {
        surface = surface.child(status);
    }

    let (minimum, maximum) = height_bounds(window_height);
    let handle = row()
        .key("terminal-resize")
        .w_full()
        .h(HANDLE_H)
        .justify_center()
        .cursor(Cursor::ResizeRow)
        .preserve_focus_on_press(true)
        .role("separator")
        .label("Resize terminal pane")
        .help("Drag to resize · Double-click to reset")
        .child(
            rune::el()
                .w(32.0)
                .h(1.0)
                .radius(0.5)
                .fill(k.c.border_strong)
                .a11y_hidden(),
        )
        .on_drag(move |s: &mut Workspace, drag: &mut Drag, tx: &mut Tx| {
            let l = live_mut(s);
            match drag.phase {
                Phase::Down => {
                    drag.data = pane_height(&l.panels.terminal, window_height);
                }
                Phase::Move => {
                    tx.instant();
                    l.panels.terminal.height = (drag.data - drag.dy).clamp(minimum, maximum);
                }
                Phase::Up => {
                    if drag.cancelled() {
                        l.panels.terminal.height = drag.data;
                    }
                }
            }
        })
        .on_double_press(|s: &mut Workspace| {
            live_mut(s).panels.terminal.height = 0.0;
        });

    col()
        .key("terminal-pane")
        .w_full()
        .h(height)
        .min_h(0.0)
        .fill(k.c.bg_deep)
        .px(PANE_INSET)
        .pb(PANE_INSET)
        .child(handle)
        .child(surface.child(screen))
}

fn terminal_screen(tab: &crate::terminal::Tab, mono: &TextStyle, focused: bool, k: &Kit) -> El {
    let mut parser = tab.session.parser();
    let max_scroll = parser.screen().scrollback_len();
    let scroll = tab.scrollback_rows.round().clamp(0.0, max_scroll as f32) as usize;
    parser.screen_mut().set_scrollback(scroll);
    let screen = parser.screen();
    let (rows, cols) = screen.size();
    let (cursor_row, cursor_col) = screen.cursor_position();
    let view = crate::terminal::ScreenView {
        screen,
        cols: cols.get(),
        cursor_row,
        cursor_col,
        cursor_visible: scroll == 0 && !screen.hide_cursor(),
        focused,
        mono,
        k,
    };
    let mut lines = col().w_full().gap(0.0);
    for row in 0..rows.get() {
        lines = lines.child(view.line(row).key(format!("terminal-line-{row}")));
    }
    drop(parser);
    let owner = tab.owner.clone();
    let id = tab.id;
    let key_owner = owner.clone();
    let layout_owner = owner.clone();
    let focus_owner = owner.clone();
    let press_owner = owner.clone();
    let wheel_owner = owner.clone();
    col()
        .key("terminal-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(SCREEN_PAD)
        .fill(k.c.bg_base)
        .role("log")
        .label("Terminal output")
        .focusable(true)
        .focus_ring(1.0, -1.0, k.c.border_focus)
        .on_wheel(move |s: &mut Workspace, ev, _| scroll_terminal(s, &wheel_owner, id, ev.dy))
        .on_key(move |s: &mut Workspace, ev, tx| terminal_key(s, &key_owner, id, ev, tx))
        .on_layout_tx(move |s: &mut Workspace, rect, _| resize(s, &layout_owner, id, rect))
        .on_focus_change(move |s: &mut Workspace, focused, _| {
            let state = &mut live_mut(s).panels.terminal;
            if focused {
                state.focused = Some((focus_owner.clone(), id));
            } else if state
                .focused
                .as_ref()
                .is_some_and(|(owner, focused)| owner == &focus_owner && *focused == id)
            {
                state.focused = None;
            }
        })
        .on_press_tx(move |s: &mut Workspace, _| {
            live_mut(s).panels.terminal.focused = Some((press_owner.clone(), id));
        })
        .scroll(rune::ScrollSpec { stick_bottom: true })
        .child(lines)
        .scroll_bar(k)
}
