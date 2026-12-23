use crate::{Workspace, copy_feedback, theme, ui};
use rune::{El, col, row};
use rune_kit::{Kit, Markdown};

pub(crate) fn prompt(
    s: &Workspace,
    k: &Kit,
    density: theme::Density,
    id: &str,
    source: String,
    markdown: impl FnOnce(&str) -> Markdown,
    attachments: Option<El>,
) -> El {
    let has_text = !source.trim().is_empty();
    let mut bubble = col()
        .key(format!("user-bubble-{id}"))
        .shrink()
        .max_w(560.)
        .gap(density.bubble_gap)
        .px(density.bubble_px)
        .py(density.bubble_py)
        .radius(k.radius.lg + 5.)
        .fill(k.c.layer_01.mix(k.c.layer_03, 0.6))
        .children(has_text.then(|| {
            let style = theme::markdown(k)
                .inline_code_bg(ui::tonal_fill(k))
                .code_block(k.c.surface_base, rune::Color::TRANSPARENT)
                .code_block_padding(10., 10.)
                .code_margin(density.bubble_gap, density.bubble_gap)
                .paragraph_margin(0., density.bubble_gap);
            markdown(&source)
                .selectable(true)
                .hard_breaks(true)
                .wrap_anywhere(true)
                .render(&style)
                .min_w(0.)
        }));
    if let Some(files) = attachments {
        bubble = bubble
            .max_w(crate::media::THUMBNAIL_WIDTH + 2. * density.bubble_px)
            .child(files);
    }
    let mut line = row().shrink().items_start().gap(6.);
    if has_text && let Some(live) = &s.live {
        let key = format!("copy-user-{id}");
        let feedback_key = key.clone();
        let reveal = s.copy_feedback.is_active(&key, s.clock)
            || live.focus_key.as_ref().is_some_and(|k| k.ends_with(&key));
        let copy = copy_feedback::button(s, &key, "Copy message")
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                copy_feedback::text(s, tx, feedback_key.clone(), source.clone());
            })
            .build(k)
            .key(key)
            .mt(density.bubble_py + (k.ty.body.line_height - 24.) / 2.)
            .group_motion(k.motion.control, k.motion.control)
            .group_opacity(if reveal { 1.0 } else { 0.0 }, 1.0);
        line = line.hover_group().child(copy);
    }
    // Bound long file names to the column, but keep the hover target content-sized.
    row().w_full().justify_end().child(line.child(bubble))
}
