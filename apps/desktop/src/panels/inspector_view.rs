//! The docked Files/Changes/Terminal inspector and its shared surface.
use rune::{El, col, row};
use rune_kit::{Kit, glyphs};

use crate::{Workspace, live::live, quiet_button, ui};

use super::{Screen, changes, checkout_error, files, show, terminal};

/// The surface behind a docked Files/Changes inspector. Docked routes use the
/// same fill so a Vercel detail pane sits on the shell instead of a raised card.
pub(crate) fn surface(k: &Kit) -> rune::Color {
    k.c.bg_base.mix(k.c.bg_deep, 0.55)
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let remote = live(s).panels.screen == Screen::Remote;
    let mut tabs = row().w_full().h(44.0).px(8.0).center_y().gap(4.0);
    for (name, screen) in [
        ("Files", Screen::Files),
        ("Changes", Screen::Changes),
        ("Terminal", Screen::Terminal),
    ] {
        let selected = live(s).panels.inspector == screen;
        // Selecting Terminal is the explicit open/reuse action; Files and Changes
        // only choose their tab.
        let tab = ui::tab(name, selected, k)
            .on_press_tx(move |s: &mut Workspace, tx| {
                if screen == Screen::Terminal {
                    terminal::open(s, tx);
                } else {
                    show(s, screen);
                }
            })
            .h(30.0)
            .key(format!("nav-{}", name.to_lowercase()));
        tabs = tabs.child(tab);
    }
    let mut content = col()
        .key("inspector-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(surface(k))
        .border(1.0, k.c.border_base)
        .child(
            tabs.child(rune::el().grow(1.0)).child(
                quiet_button(&glyphs::CLOSE, "Hide inspector")
                    .on_press(|s: &mut Workspace| s.inspector.set_open(false))
                    .build(k)
                    .key("close-inspector"),
            ),
        )
        .child(rune::el().w_full().h(1.0).fill(k.c.border_base));
    let panel = live(s).panels.inspector;
    // Terminal shows its own spawn/connection errors; a checkout-wide Git
    // failure must not cover a working shell. Keep the banner on file surfaces.
    if !remote
        && matches!(panel, Screen::Files | Screen::Changes)
        && let Some(error) = checkout_error(s)
    {
        content = content.child(ui::caption(error, k).color(k.c.danger.fg).padding(12.0));
    }
    content.child(match (remote, panel) {
        (true, Screen::Changes) => crate::remote::inspector(s, k),
        (true, Screen::Files) => files::boat(s, k),
        (_, Screen::Changes) => changes::changes(s, k),
        (_, Screen::Terminal) => terminal::view(s, k),
        _ => files::files(s, k).padding(12.0),
    })
}
