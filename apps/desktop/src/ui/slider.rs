use crate::Workspace;
use rune::{Cursor, Drag, El, Phase, Tx, col, el, row, text};
use rune_kit::Kit;

fn label(value: &str, k: &Kit) -> El {
    text(value).font(k.ty.small_medium).color(k.c.text_base)
}

pub(crate) struct Stop<'a> {
    pub key: String,
    pub label: &'a str,
    pub description: Option<&'a str>,
}

#[derive(Clone, Copy)]
pub(crate) enum Position {
    Explicit(usize),
    Default(Option<usize>),
}

pub(crate) fn stepped_slider(
    title: &'static str,
    readout: &str,
    track_key: &'static str,
    stops: &[Stop<'_>],
    position: Position,
    on_select: impl Fn(&mut Workspace, Option<usize>) + Clone + 'static,
    k: &Kit,
) -> El {
    let (track, labels) = slider_controls(title, track_key, stops, position, false, on_select, k);
    col()
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(label(title, k))
                .child(el().grow(1.0))
                .child(text(readout).font(k.ty.small_medium).color(k.c.text_accent)),
        )
        .child(track)
        .child(labels)
}

pub(crate) fn stepped_slider_compact(
    title: &'static str,
    track_key: &'static str,
    stops: &[Stop<'_>],
    position: Position,
    on_select: impl Fn(&mut Workspace, Option<usize>) + Clone + 'static,
    k: &Kit,
) -> El {
    let (track, labels) = slider_controls(title, track_key, stops, position, true, on_select, k);
    col().w_full().gap(2.0).child(track).child(labels)
}

fn slider_controls(
    title: &'static str,
    track_key: &'static str,
    stops: &[Stop<'_>],
    position: Position,
    autofocus_selected: bool,
    on_select: impl Fn(&mut Workspace, Option<usize>) + Clone + 'static,
    k: &Kit,
) -> (El, El) {
    let count = stops.len();
    let selected = match position {
        Position::Explicit(i) => Some(i),
        Position::Default(i) => i,
    };
    let max_index = count.saturating_sub(1).max(1);
    let progress = selected.unwrap_or(0) as f32 / max_index as f32;
    let track_width = rune::memo::window_layout(track_key).map_or(320.0, |r| r[2].max(64.0));
    let thumb = 16.0;
    let inset = thumb / 2.0;
    let usable = (track_width - thumb).max(1.0);
    let thumb_x = progress * usable;

    let mut track = el()
        .key(track_key)
        .w_full()
        .h(24.0)
        .role("slider")
        .label(title)
        .a11y_value(
            selected
                .and_then(|i| stops.get(i))
                .map_or("Default", |s| s.label),
        )
        .cursor(Cursor::Pointer)
        .child(
            el().absolute(inset, 10.0)
                .w(usable)
                .h(4.0)
                .radius(2.0)
                .fill(k.c.border_base)
                .a11y_hidden(),
        )
        .child(
            el().absolute(inset, 10.0)
                .w(thumb_x.max(0.0))
                .h(4.0)
                .radius(2.0)
                .fill(k.c.text_accent)
                .a11y_hidden(),
        );
    for i in 0..count {
        let x = inset + (i as f32 / max_index as f32) * usable - 2.5;
        track = track.child(
            el().absolute(x, 9.5)
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(if selected.is_some_and(|selected| i <= selected) {
                    k.c.text_accent
                } else {
                    k.c.border_strong
                })
                .a11y_hidden(),
        );
    }
    let drag_select = on_select.clone();
    track = track
        .children(selected.map(|_| {
            el().absolute(thumb_x, 4.0)
                .size(thumb, thumb)
                .radius(thumb / 2.0)
                .fill(k.c.layer_01)
                .border(2.0, k.c.text_accent)
                .shadow(0.0, 2.0, k.alpha(rune::Color::BLACK, 0.25))
                .a11y_hidden()
        }))
        .on_drag(
            move |s: &mut Workspace, d: &mut Drag, tx: &mut Tx| match d.phase {
                Phase::Down | Phase::Move => {
                    if d.phase == Phase::Down {
                        d.data = match position {
                            Position::Explicit(i) => i as f32,
                            Position::Default(_) => -1.,
                        };
                    }
                    tx.instant();
                    let next = (((d.x - inset) / (d.w - thumb).max(1.)).clamp(0., 1.)
                        * count.saturating_sub(1) as f32)
                        .round() as usize;
                    drag_select(s, Some(next));
                }
                Phase::Up => {
                    if d.cancelled() {
                        drag_select(s, (d.data >= 0.).then_some(d.data as usize));
                    }
                }
            },
        );

    let mut labels = row()
        .w_full()
        .justify_between()
        .center_y()
        .role("radiogroup")
        .label(title);
    for (i, stop) in stops.iter().enumerate() {
        let is_selected = Some(i) == selected;
        let select = on_select.clone();
        let mut item = k
            .interactive(
                row()
                    .min_w(0.)
                    .shrink()
                    .px(4.0)
                    .py(2.0)
                    .radius(4.0)
                    .center()
                    .child(
                        text(stop.label)
                            .min_w(0.)
                            .truncate()
                            .font(if is_selected {
                                k.ty.small_medium
                            } else {
                                k.ty.small
                            })
                            .color(if is_selected {
                                k.c.text_base
                            } else {
                                k.c.text_muted
                            }),
                    ),
            )
            .role("radio")
            .label(stop.label)
            .checked(is_selected)
            .focusable(true)
            .focus_selected(is_selected)
            .focus_ring(1.5, 1.0, k.c.border_focus)
            .key(&stop.key)
            .on_press(move |s: &mut Workspace| select(s, Some(i)));
        if let Some(description) = stop.description {
            item = item.description(description);
        }
        if autofocus_selected && (is_selected || (selected.is_none() && i == 0)) {
            item = item.autofocus();
        }
        labels = labels.child(item);
    }

    (track, labels)
}
