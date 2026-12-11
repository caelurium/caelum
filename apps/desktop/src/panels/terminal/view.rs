//! Terminal pane drawing: header, tab strip, live screen and resize edge.
use rune::{Cursor, Drag, El, Phase, TextStyle, Tx, col, row, text};
use rune_kit::{Kit, ScrollBar, glyphs};

use crate::{Workspace, live::live_mut, quiet_button, ui};

use super::{
    SCREEN_PAD, active_id, availability, close_terminal, grid, hide, new_terminal, resize,
    scroll_terminal, select_terminal, terminal_key, terminal_owner,
};

const PANE_INSET: f32 = 8.0;
const HANDLE_W: f32 = 10.0;
const HEADER_H: f32 = 40.0;
const MIN_PANE_W: f32 = 300.0;
const MIN_WORKSPACE_W: f32 = 320.0;

/// Reserve a usable column on each side; share the space if neither minimum fits.
fn width_bounds(available_width: f32) -> (f32, f32) {
    let minimum = (available_width * 0.5).min(MIN_PANE_W);
    let maximum = (available_width - MIN_WORKSPACE_W).max(minimum);
    (minimum, maximum)
}

/// Keep the conversation wider on first open; dragging may give either side more room.
fn pane_width(chosen: f32, available_width: f32) -> f32 {
    let (minimum, maximum) = width_bounds(available_width);
    let width = if chosen > 0.0 {
        chosen
    } else {
        (available_width * 0.46).min(600.0)
    };
    width.clamp(minimum, maximum)
}

fn status_label(message: impl Into<String>, color: rune::Color, k: &Kit) -> El {
    ui::caption(message, k).color(color).padding(10.0).wrap()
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
    let single = tabs.len() == 1;
    let mut strip = row().center_y().role("tablist").label("Terminal sessions");
    for tab in &tabs {
        let id = tab.id;
        let tab_owner = tab.owner.clone();
        let selected = active.is_some_and(|active| active.id == id);
        let key = format!("terminal-tab-{}", id.0);
        let label = if single {
            project.as_str()
        } else {
            tab.title.strip_prefix("Terminal ").unwrap_or(&tab.title)
        };
        let mut button = ui::tab(label, selected, k)
            .fill(rune::Color::TRANSPARENT)
            .px(2.0)
            .gap(2.0)
            .min_w(if single { 0.0 } else { 24.0 })
            .shrink()
            .h(26.0)
            .label(&tab.title)
            .help(format!("{project} · {}", tab.title))
            .on_press_tx(move |s: &mut Workspace, tx| {
                select_terminal(s, tab_owner.clone(), id, tx);
            })
            .key(&key);
        if selected && tab.session.has_exited() {
            button = button
                .description("Shell exited")
                .help_row("Shell exited")
                .child(
                    rune::el()
                        .size(6.0, 6.0)
                        .radius(3.0)
                        .fill(k.c.text_muted)
                        .a11y_hidden(),
                );
        }
        let mut slot = row().center_y().hover_group().child(button);
        if single {
            slot = slot.shrink().min_w(0.0);
        }
        if selected {
            let owner = tab.owner.clone();
            let focused = l.focus_key.as_deref() == Some(&key)
                || l.focus_key.as_deref() == Some("terminal-close");
            if !single {
                slot = slot.fill(ui::tonal_fill(k)).radius(k.radius.md);
            }
            slot = slot.child(
                quiet_button(&glyphs::CLOSE, "Close terminal")
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        close_terminal(s, owner.clone(), id, tx)
                    })
                    .build(k)
                    .key("terminal-close")
                    .help("Close the selected shell")
                    .size(24.0, 24.0)
                    .group_opacity(if !single || focused { 1.0 } else { 0.0 }, 1.0),
            );
        }
        strip = strip.child(slot);
    }
    if single {
        strip = strip.shrink().min_w(0.0);
    }

    let spawn_owner = owner.clone();
    let header = row()
        .w_full()
        .h(HEADER_H)
        .pl(SCREEN_PAD)
        .pr(4.0)
        .gap(2.0)
        .center_y()
        .children((!single).then(|| {
            text(&project)
                .key("terminal-checkout")
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .help_when_truncated(&project)
        }))
        .child(strip)
        .children(single.then(|| rune::el().grow(1.0)))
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
            quiet_button(&rune_kit::shell::INSPECTOR, "Hide terminal")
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
        let mono = TextStyle {
            size: 13.0,
            line_height: crate::terminal::CELL_H,
            ..k.ty.mono
        };
        let cell_width = rune::text::measure("0", &[], mono, None).0;
        // Changing tabs or code fonts needs a fresh measurement even at the same pane width.
        col()
            .key(format!(
                "terminal-viewport-{}-{}",
                tab.id.0,
                cell_width.to_bits()
            ))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(terminal_screen(tab, &mono, cell_width, focused, k))
    } else {
        col().w_full().grow(1.0).min_h(0.0)
    };

    let mut surface = col()
        .key("terminal-surface")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .radius(k.radius.lg)
        .clip_rounded(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .focus_ring_for("terminal-screen", 1.5, 0.0, k.c.border_focus)
        .padding(1.0)
        .on_press(|_: &mut Workspace| {})
        .role("region")
        .label("Checkout terminal")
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
                .h(28.0)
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
        .py(PANE_INSET)
        .pr(PANE_INSET)
        .child(handle)
        .child(surface.child(screen))
}

fn terminal_screen(
    tab: &crate::terminal::Tab,
    mono: &TextStyle,
    cell_width: f32,
    focused: bool,
    k: &Kit,
) -> El {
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
        cursor_visible: scroll == 0 && !screen.hide_cursor() && !tab.session.has_exited(),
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
        .role("log")
        .label("Terminal output")
        .focusable(true)
        .no_focus_ring()
        .on_wheel(move |s: &mut Workspace, ev, _| scroll_terminal(s, &wheel_owner, id, ev.dy))
        .on_key(move |s: &mut Workspace, ev, tx| terminal_key(s, &key_owner, id, ev, tx))
        .on_layout_tx(move |s: &mut Workspace, rect, tx| {
            resize(s, &layout_owner, id, grid(rect, cell_width, tx.scale()));
        })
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
