use super::{Block, render::Rendered};
use crate::{Workspace, live::live_mut, quiet_button, ui};
use rune::{El, ScrollSpec, SurfaceFit, col, el, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::rc::Rc;

pub(super) fn view(
    k: &Kit,
    block: Block,
    source: &str,
    rendered: Rendered,
    show_source: bool,
    copy: &crate::copy_feedback::CodeCopy,
) -> El {
    let Rendered { image, scale } = rendered;
    let source = Rc::<str>::from(source);
    let open = {
        let source = source.clone();
        move |s: &mut Workspace| {
            super::inspect(s, source.clone());
            live_mut(s)
                .panels
                .return_focus_to(format!("mermaid-inspect-{:x}-{}", block.0, block.1));
        }
    };
    let [w, h] = image
        .size()
        .expect("diagram cache publishes decoded images");
    let preview = if show_source {
        col()
            .w_full()
            .max_h(360.0)
            .px(12.0)
            .py(10.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                text(source.as_ref())
                    .font(k.ty.mono)
                    .color(k.c.text_base)
                    .wrap()
                    .selectable(true),
            )
            .scroll_bar(k)
    } else {
        col()
            .w_full()
            .items_center()
            .padding(4.0)
            .key(format!("mermaid-inspect-{:x}-{}", block.0, block.1))
            .role("button")
            .label("Inspect Mermaid diagram")
            .help("Inspect diagram")
            .focusable(true)
            .focus_ring(1.5, -1.5, k.c.border_focus)
            .on_press(open)
            .child(
                el().w_full()
                    .max_w(w as f32 / scale)
                    .max_h(400.0)
                    .aspect_ratio(w as f32 / h as f32)
                    .pixels_fit(image.pixels(), SurfaceFit::Fit)
                    .role("img")
                    .label("Mermaid diagram")
                    .description("Choose Source to read the diagram definition."),
            )
    };
    let picture = crate::media::Picture::new(
        "Mermaid diagram",
        image.clone(),
        Default::default(),
        scale,
        Some(source.clone()),
    );
    let actions = row()
        .center_y()
        .gap(2.0)
        .child(
            ui::Button::new(if show_source { "Rendered" } else { "Source" })
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| live_mut(s).diagrams.toggle(block))
                .build(k)
                .h(24.0)
                .px(6.0)
                .self_center()
                .label(if show_source {
                    "Show rendered diagram"
                } else {
                    "Show diagram source"
                }),
        )
        .child(copy.button(k, "block", block.1, &source, "Copy diagram source"))
        .child(copy.image_button(k, block.1, image, "Copy diagram image"))
        .child(
            quiet_button(&ui::EXPAND, "Expand diagram")
                .help("Expand to zoom and pan")
                .on_press(move |s: &mut Workspace| {
                    picture.expand(s, format!("mermaid-expand-{:x}-{}", block.0, block.1))
                })
                .build(k)
                .key(format!("mermaid-expand-{:x}-{}", block.0, block.1))
                .size(24.0, 24.0),
        );
    ui::markdown::frame(k, Some("Mermaid"), actions, preview)
        .key(format!("mermaid-{:x}-{}", block.0, block.1))
        .role("figure")
        .label("Mermaid")
}
