//! Files/Changes content can occupy either the inspector dock or the main canvas.
use rune::{El, col, row};
use rune_kit::{Kit, glyphs};

use crate::{Workspace, live::live, quiet_button, ui};

use super::{Screen, changes, checkout_error, files, show};

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let remote = live(s).managed_thread();
    let mut tabs = ui::tab_list().label("Inspector");
    for (name, screen) in [("Files", Screen::Files), ("Changes", Screen::Changes)] {
        let selected = live(s).panels.inspector == screen;
        let tab = ui::segment(name, selected, k)
            .on_press(move |s: &mut Workspace| show(s, screen))
            .key(format!("nav-{}", name.to_lowercase()));
        tabs = tabs.child(tab);
    }
    let panel = live(s).panels.inspector;
    let mut header = row()
        .w_full()
        .h(48.)
        .px(10.)
        .center_y()
        .gap(2.)
        .child(tabs)
        .child(rune::el().grow(1.0));
    if panel == Screen::Files {
        header = header.children(files::controls(live(s), k));
    }
    let mut content = col()
        .key("inspector-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            header.child(
                quiet_button(&glyphs::CLOSE, "Hide inspector")
                    .on_press(|s: &mut Workspace| s.inspector.set_open(false))
                    .build(k)
                    .key("close-inspector"),
            ),
        )
        .children((panel == Screen::Changes).then(|| ui::divider(k)));
    if !remote && let Some(error) = checkout_error(s) {
        content = content.child(ui::caption(error, k).color(k.c.danger.fg).padding(12.0));
    }
    // The readers paint their own base, including the space below short files.
    let mut pane = k.clone();
    pane.c.bg_base = k.c.surface_base;
    let body = match (remote, panel) {
        (true, Screen::Changes) => crate::remote::inspector(s, &pane).padding(10.),
        (_, Screen::Changes) => changes::changes(s, &pane),
        _ => files::files(s, &pane).px(10.).pb(10.),
    };
    content.child(body)
}
