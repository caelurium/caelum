//! Live output tails and expandable sections. Copy always reads the current, full value.
use super::{detail::Part, toggle};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui::{self, Button},
};
use caelum_core::application::{
    Entry,
    presentation::{Outcome, Tool},
};
use rune::{El, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub(crate) fn output_font(k: &Kit) -> rune::TextStyle {
    rune::TextStyle {
        size: k.ty.small.size,
        line_height: k.ty.small.line_height + 2.,
        ..k.ty.mono
    }
}

pub(crate) fn output_rail(body: El, color: rune::Color) -> El {
    col().w_full().child(
        col()
            .w_full()
            .pl(10.0)
            .child(
                rune::el()
                    .w(1.0)
                    .fill(color)
                    .pin(Some(0.0), Some(0.0), None, Some(0.0)),
            )
            .child(body),
    )
}

pub(super) fn recent(tool: &Tool, k: &Kit) -> Option<El> {
    if tool.outcome != Outcome::Running
        || !matches!(tool.name.as_str(), "Run" | "Code")
        || tool.output.is_empty()
    {
        return None;
    }
    let mut tail = tool.output.lines().rev().take(3).collect::<Vec<_>>();
    tail.reverse();
    Some(
        output_rail(
            col().w_full().max_h(60.0).clip_rounded(0.0).child(
                text(tail.join("\n"))
                    .font(output_font(k))
                    .color(k.c.text_muted)
                    .wrap_anywhere(),
            ),
            k.c.border_muted,
        )
        .pl(27.0),
    )
}

pub(super) fn sections(
    s: &Workspace,
    k: &Kit,
    index: usize,
    row_id: &str,
    entry: &Entry,
    tool: &Tool,
) -> impl Iterator<Item = El> {
    [Part::Command, Part::Arguments, Part::Error, Part::Output]
        .into_iter()
        .filter_map(move |part| section(s, k, index, row_id, entry, tool, part))
}

fn section(
    s: &Workspace,
    k: &Kit,
    index: usize,
    row_id: &str,
    entry: &Entry,
    tool: &Tool,
    part: Part,
) -> Option<El> {
    let value = part.value(tool);
    if value.is_empty() {
        return None;
    }
    let name = part.name(tool);
    let error = part == Part::Error;
    let key = format!("tool-output-{index}-{row_id}-{name}");
    let cutoff = value.char_indices().nth(12_000).map(|(i, _)| i);
    let full_key = cutoff.map(|_| (index, format!("{row_id}:{name}")));
    let full = full_key
        .as_ref()
        .is_some_and(|key| live(s).expanded.contains(key));
    let displayed = if let Some(end) = cutoff.filter(|_| !full) {
        &value[..value[..end].rfind('\n').filter(|i| *i > 0).unwrap_or(end)]
    } else {
        value
    };
    let entry_id = entry.id.clone();
    let copy_key = format!("{key}-copy");
    let feedback_key = copy_key.clone();
    let mut body = col().w_full().gap(2.0).child(
        col()
            .w_full()
            .min_h(24.0)
            .pr(32.0)
            .children(error.then(|| ui::caption("Error", k).color(k.c.danger.fg)))
            .children(matches!(part, Part::Command | Part::Arguments).then(|| ui::caption(name, k)))
            .child(
                col()
                    .key(format!("{key}-scroll"))
                    .w_full()
                    .max_h(13. * output_font(k).line_height + 4.)
                    .scroll(rune::ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(
                        col().w_full().pr(8.0).py(2.0).child(
                            part.body(k, tool, displayed)
                                .key(format!("{key}-text"))
                                .w_full(),
                        ),
                    )
                    .scroll_bar(k),
            )
            .child(
                crate::copy_feedback::button(
                    s,
                    &copy_key,
                    &format!("Copy {}", name.to_lowercase()),
                )
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    let entries = &live(s).app.sessions[index].conversation.entries;
                    if let Some(entry) = entries.iter().rev().find(|e| e.id == entry_id) {
                        let value = part.latest(entry);
                        crate::copy_feedback::text(s, tx, &feedback_key, value);
                    }
                })
                .build(k)
                .key(copy_key)
                .pin(None, Some(0.0), Some(0.0), None),
            ),
    );
    let lines = value.lines().count();
    if cutoff.is_some() || lines > 13 {
        let count = format!("{lines} line{}", if lines == 1 { "" } else { "s" });
        let mut footer = row().w_full().center_y().gap(8.0).child(
            ui::caption(
                if cutoff.is_some() && !full {
                    format!("Preview · {count} total")
                } else {
                    count
                },
                k,
            )
            .grow(1.0),
        );
        if let Some(full_key) = full_key {
            let anchor = format!("{key}-expand");
            footer = footer.child(
                Button::new(if full {
                    "Show less"
                } else {
                    "Show full output"
                })
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    tx.keep_on_screen(&anchor);
                    toggle(&mut live_mut(s).expanded, full_key.clone());
                })
                .build(k)
                .h(24.0)
                .key(format!("{key}-expand")),
            );
        }
        body = body.child(footer);
    }
    Some(
        output_rail(
            body,
            if error {
                k.c.danger.fg
            } else {
                k.c.border_muted
            },
        )
        .pl(27.0)
        .role("group")
        .label(format!("Tool {}", name.to_lowercase()))
        .key(key),
    )
}
