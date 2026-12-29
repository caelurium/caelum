use rune::{Color, El, el, row, text};
use rune_kit::Kit;

pub(super) fn track(label: &str, k: &Kit) -> El {
    row()
        .w_full()
        .h(8.0)
        .radius(4.0)
        .fill(k.c.layer_03)
        .border(1.0, k.alpha(k.c.text_base, 0.05))
        .clip_rounded(4.0)
        .role("progressbar")
        .label(label)
}

pub(super) fn legend_row(label: &str, value: String, pct: u64, color: Color, k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(el().size(7.0, 7.0).radius(3.5).fill(color).a11y_hidden())
        .child(
            text(label)
                .font(k.ty.small)
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            row()
                .w(52.0)
                .justify_end()
                .child(text(value).font(k.ty.mono).color(k.c.text_muted)),
        )
        .child(
            row().w(32.0).justify_end().child(
                text(format!("{pct}%"))
                    .font(k.ty.mono)
                    .color(k.c.text_faint),
            ),
        )
}
