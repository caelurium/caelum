use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    ui::{self, Button},
};
use caelum_core::application::{FilePreview, ForkBoundary};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub(crate) fn confirmation(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(picker) = l.app.fork_picker() else {
        return col();
    };
    let Some(point) = picker.confirmation() else {
        return col();
    };
    let n = point.newer_turns + 1;
    let mut body = col()
        .w_full()
        .gap(8.)
        .child(
            text(&point.label)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .wrap(),
        )
        .child(ui::caption(
            format!(
                "Remove {n} user turn{} from this prompt onward.",
                if n == 1 { "" } else { "s" }
            ),
            k,
        ));
    let owner = picker.token();
    let boundary = point.boundary.clone();
    let mut actions = row().w_full().flex_wrap().justify_end().gap(6.);
    match picker.file_preview() {
        Some(FilePreview::Available { paths, .. }) if !paths.is_empty() => {
            body = body
                .child(ui::divider(k))
                .child(ui::caption(format!("{} changed paths", paths.len()), k))
                .child(
                    text(paths.join("\n"))
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .wrap(),
                );
            let boundary = boundary.clone();
            actions = actions.child(
                Button::new("Rewind and restore files")
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |s: &mut Workspace| confirm(s, owner, &boundary, true))
                    .build(k)
                    .key("rewind-files"),
            );
        }
        Some(FilePreview::Unavailable(error)) => body = body.child(ui::caption(error, k).wrap()),
        Some(FilePreview::Loading(_)) => {
            body = body.child(ui::caption("Reading changed paths…", k))
        }
        Some(FilePreview::Available { .. }) => {
            body = body.child(ui::caption("No changed paths", k))
        }
        _ => {}
    }
    if let Some(error) = &picker.error {
        body = body.child(ui::caption(error, k).color(k.c.danger.fg).wrap());
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.)
        .gap(8.)
        .child(
            body.grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_bar(k),
        )
        .child(ui::divider(k))
        .child(
            actions.child(
                Button::new("Rewind conversation only")
                    .variant(ButtonVariant::Contrast)
                    .on_press(move |s: &mut Workspace| confirm(s, owner, &boundary, false))
                    .build(k)
                    .key("rewind-history"),
            ),
        )
}

fn confirm(s: &mut Workspace, owner: u64, boundary: &ForkBoundary, files: bool) {
    let l = live_mut(s);
    if l.panels.modal() == Some(Screen::Fork)
        && l.app.fork_picker().is_some_and(|p| {
            p.token() == owner
                && p.confirmation()
                    .is_some_and(|point| &point.boundary == boundary)
        })
    {
        l.app.confirm_rewind(files);
        if l.app.fork_picker().is_some_and(|p| p.creating()) {
            l.panels.set_overlay(None);
        }
    }
}
