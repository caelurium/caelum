use crate::Workspace;
use rune::{Color, Cursor, Drag, El, Phase, Tx, col, el, row, text};
use rune_kit::Kit;

const THUMB: f32 = 16.;
const TRACK_HEIGHT: f32 = 24.;

fn label(value: &str, k: &Kit) -> El {
    text(value).font(k.ty.small_medium).color(k.c.text_base)
}

pub(crate) struct Stop<'a> {
    pub key: String,
    pub label: &'a str,
    pub description: Option<&'a str>,
}

pub(crate) fn stepped_slider(
    title: &'static str,
    readout: &str,
    track_key: &'static str,
    stops: &[Stop<'_>],
    position: usize,
    on_select: impl Fn(&mut Workspace, usize) + Clone + 'static,
    k: &Kit,
) -> El {
    let (track, labels) = slider_controls(title, track_key, stops, position, on_select, k);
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

fn track_part(x: f32, width: f32, height: f32) -> El {
    el().absolute(x, (TRACK_HEIGHT - height) / 2.)
        .size(width, height)
        .radius(height / 2.)
        .a11y_hidden()
}

fn slider_controls(
    title: &'static str,
    track_key: &'static str,
    stops: &[Stop<'_>],
    selected: usize,
    on_select: impl Fn(&mut Workspace, usize) + Clone + 'static,
    k: &Kit,
) -> (El, El) {
    let count = stops.len();
    let max_index = count.saturating_sub(1).max(1);
    let progress = selected as f32 / max_index as f32;
    let track_width = rune::memo::window_layout(track_key).map_or(320.0, |r| r[2].max(64.0));
    let inset = THUMB / 2.0;
    let usable = (track_width - THUMB).max(1.0);
    let filled = progress * usable;

    let mut track = el()
        .key(track_key)
        .w_full()
        .h(TRACK_HEIGHT)
        .role("slider")
        .label(title)
        .a11y_value(stops[selected].label)
        .cursor(Cursor::Pointer)
        .child(track_part(inset, usable, 4.).fill(k.c.border_base))
        .child(track_part(inset, filled, 4.).fill(k.c.text_accent));
    for i in 0..count {
        let t = i as f32 / max_index as f32;
        let center = inset + t * usable;
        track = track.child(track_part(center - 2.5, 5., 5.).fill(if i <= selected {
            k.c.text_accent
        } else {
            k.c.border_strong
        }));
    }
    let drag_select = on_select.clone();
    track = track
        .child(
            track_part(filled, THUMB, THUMB)
                .fill(k.c.layer_01)
                .border(2., k.c.text_accent)
                .shadow(0., 2., k.alpha(Color::BLACK, 0.25)),
        )
        .on_drag(
            move |s: &mut Workspace, d: &mut Drag, tx: &mut Tx| match d.phase {
                Phase::Down | Phase::Move => {
                    if d.phase == Phase::Down {
                        d.data = selected as f32;
                    }
                    tx.instant();
                    let next = (((d.x - inset) / (d.w - THUMB).max(1.)).clamp(0., 1.)
                        * count.saturating_sub(1) as f32)
                        .round() as usize;
                    drag_select(s, next);
                }
                Phase::Up => {
                    if d.cancelled() {
                        drag_select(s, d.data as usize);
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
        let is_selected = i == selected;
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
            .on_press(move |s: &mut Workspace| select(s, i));
        if let Some(description) = stop.description {
            item = item.description(description);
        }
        labels = labels.child(item);
    }

    (track, labels)
}
