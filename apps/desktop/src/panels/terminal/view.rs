//! Terminal pane drawing: header, tab strip, live screen and resize edge.
use rune::{Cursor, Drag, El, Phase, TextStyle, Tx, col, row};
use rune_kit::{Kit, ScrollBar, glyphs};

use crate::{Workspace, live::live_mut, quiet_button, ui};

use super::{
    SCREEN_PAD, active_id, availability, close_terminal, hide, new_terminal, resize,
    scroll_terminal, select_terminal, terminal_key, terminal_owner,
};

const PANE_INSET: f32 = 8.0;
const HANDLE_W: f32 = 8.0;
const HEADER_H: f32 = 34.0;
const CHECKOUT_W: f32 = 120.0;
const ACTION_W: f32 = 24.0;
const HEADER_GAP: f32 = 3.0;
const MAX_TAB_W: f32 = 132.0;
const NUMBERED_TAB_W: f32 = 20.0;
const TAB_GAP: f32 = 2.0;
const MIN_PANE_W: f32 = 300.0;
const MIN_WORKSPACE_W: f32 = 320.0;
const DEFAULT_WORKSPACE_W: f32 = 400.0;
const DEFAULT_SHELL_W: f32 = 600.0;
const DEFAULT_RATIO: f32 = 0.5;

/// Reserve a usable column on each side; share the space if neither minimum fits.
fn width_bounds(available_width: f32) -> (f32, f32) {
    let minimum = (available_width * DEFAULT_RATIO).min(MIN_PANE_W);
    let maximum = (available_width - MIN_WORKSPACE_W).max(minimum);
    (minimum, maximum)
}

/// Half the budget, or up to a readable 600-point shell while leaving a
/// conversation-sized workspace, whichever is wider.
fn pane_width(chosen: f32, available_width: f32) -> f32 {
    let (minimum, maximum) = width_bounds(available_width);
    let width = if chosen > 0.0 {
        chosen
    } else {
        let balanced = available_width * DEFAULT_RATIO;
        let readable = (available_width - DEFAULT_WORKSPACE_W).min(DEFAULT_SHELL_W);
        balanced.max(readable)
    };
    width.clamp(minimum, maximum)
}

fn status_label(message: impl Into<String>, color: rune::Color, k: &Kit) -> El {
    ui::caption(message, k).color(color).padding(10.0).wrap()
}

/// A narrow side pane cannot show every full title, but numbered shells must
/// stay distinguishable. "Terminal 3" becomes "3"; other titles keep their text.
fn compact_title(title: &str) -> &str {
    title.strip_prefix("Terminal ").unwrap_or(title)
}

pub(crate) fn pane(s: &Workspace, k: &Kit, available_width: f32) -> El {
    let Some(l) = s.live.as_ref() else {
        return rune::el();
    };
    let width = pane_width(l.panels.terminal.width, available_width);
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

    // Natural-width tabs keep one or two titles quiet. When the checkout label
    // and actions leave too little room, switch every label to its compact form
    // so all six remain reachable instead of later tabs falling off the strip.
    let header_inner = (width - PANE_INSET * 2.0 - HANDLE_W - 2.0 - 16.0).max(0.0);
    let exited = active.is_some_and(|tab| tab.session.has_exited());
    let status_width = if exited {
        rune::text::measure("Exited", &[], k.ty.small, None)
            .0
            .ceil()
            + HEADER_GAP
    } else {
        0.0
    };
    let controls = ACTION_W * 3.0 + 1.0 + HEADER_GAP * 5.0;
    let gaps = TAB_GAP * tabs.len().saturating_sub(1) as f32;
    let label_room = header_inner - controls - status_width - gaps;
    // Shorten the checkout before taking space from any numbered tab.
    let checkout_limit = (label_room - NUMBERED_TAB_W * tabs.len() as f32).clamp(0.0, CHECKOUT_W);
    let checkout = rune::text::measure(&project, &[], k.ty.small, None)
        .0
        .ceil()
        .min(checkout_limit);
    let natural = tabs
        .iter()
        .map(|tab| rune::text::measure(&tab.title, &[], k.ty.ui, None).0 + 16.0)
        .sum::<f32>();
    let compact = natural > label_room - checkout;

    let mut strip = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(TAB_GAP)
        .center_y()
        .role("tablist")
        .label("Terminal sessions");
    for tab in &tabs {
        let id = tab.id;
        let tab_owner = tab.owner.clone();
        let title = tab.title.clone();
        let selected = active.is_some_and(|active| active.id == id);
        let label = if compact {
            compact_title(&title)
        } else {
            &title
        };
        strip = strip.child(
            ui::tab(label, selected, k)
                .h(26.0)
                .px(if compact { 5.0 } else { 8.0 })
                .shrink()
                .min_w(0.0)
                .max_w(MAX_TAB_W)
                .label(title.clone())
                .help(title)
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
        .gap(HEADER_GAP)
        .center_y()
        .child(
            ui::caption(&project, k)
                .max_w(checkout_limit)
                .truncate()
                .shrink()
                .help(project),
        )
        .child(strip)
        .children(exited.then(|| ui::caption("Exited", k).color(k.c.text_faint)))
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
            quiet_button(&glyphs::CARET_RIGHT, "Hide terminal")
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
        .grow(1.0)
        .h_full()
        .min_w(0.0)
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

    let (minimum, maximum) = width_bounds(available_width);
    let handle = col()
        .key("terminal-resize")
        .w(HANDLE_W)
        .h_full()
        .justify_center()
        .items_center()
        .cursor(Cursor::ResizeColumn)
        .preserve_focus_on_press(true)
        .role("separator")
        .label("Resize terminal pane")
        .help("Drag to resize · Double-click to reset")
        .child(
            rune::el()
                .w(1.0)
                .h(32.0)
                .radius(0.5)
                .fill(k.c.border_strong)
                .a11y_hidden(),
        )
        .on_drag(move |s: &mut Workspace, drag: &mut Drag, tx: &mut Tx| {
            let l = live_mut(s);
            match drag.phase {
                Phase::Down => {
                    drag.data = l.panels.terminal.width;
                }
                Phase::Move => {
                    tx.instant();
                    let start = pane_width(drag.data, available_width);
                    l.panels.terminal.width = (start - drag.dx).clamp(minimum, maximum);
                }
                Phase::Up => {
                    if drag.cancelled() {
                        l.panels.terminal.width = drag.data;
                    }
                }
            }
        })
        .on_double_press(|s: &mut Workspace| {
            live_mut(s).panels.terminal.width = 0.0;
        });

    row()
        .key("terminal-pane")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_deep)
        .padding(PANE_INSET)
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
