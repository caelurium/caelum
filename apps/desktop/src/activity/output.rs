//! Tool output, bounded live tails and expandable full transcripts.
use super::{detail::Part, invocation::Invocation, toggle, tool::Row};
use crate::{
    Workspace, copy_feedback,
    live::{live, live_mut},
    ui,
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

fn last_three(value: &str) -> String {
    let mut lines = value.lines().rev();
    let last = lines.next().unwrap_or_default();
    match (lines.next(), lines.next()) {
        (Some(b), Some(a)) => format!("{a}\n{b}\n{last}"),
        (Some(b), None) => format!("{b}\n{last}"),
        _ => last.into(),
    }
}

pub(super) fn recent(value: &str, k: &Kit) -> El {
    output_rail(
        col().w_full().max_h(60.0).clip_rounded(0.0).child(
            text(last_three(value))
                .font(output_font(k))
                .color(k.c.text_muted)
                .wrap_anywhere(),
        ),
        k.c.border_muted,
    )
    .pl(27.0)
}

pub(super) fn section(s: &Workspace, k: &Kit, tool: &Row<'_>, part: Part) -> Option<El> {
    let call = &tool.invocation.call;
    let value = part.value(call, &tool.result);
    if value.is_empty() {
        return None;
    }
    let (name, copy_label, label) = part.labels(call);
    let error = part == Part::Error;
    let index = tool.invocation.owner.0;
    let row_id = &tool.invocation.owner.1;
    let key = format!("tool-output-{index}-{row_id}-{name}");
    let cutoff = (value.len() > 12_000)
        .then(|| value.char_indices().nth(12_000))
        .flatten()
        .map(|(i, _)| i);
    let full_key = cutoff.map(|_| (index, format!("{row_id}:{name}")));
    let full = full_key
        .as_ref()
        .is_some_and(|key| live(s).expanded.contains(key));
    let displayed = if let Some(end) = cutoff.filter(|_| !full) {
        &value[..value[..end].rfind('\n').filter(|i| *i > 0).unwrap_or(end)]
    } else {
        value
    };
    let entry_id = tool.entry.id.clone();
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
                            part.body(k, call, displayed)
                                .key(format!("{key}-text"))
                                .w_full(),
                        ),
                    )
                    .scroll_bar(k),
            )
            .child(
                copy_feedback::button(s, &copy_key, copy_label)
                    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                        // Copy the latest complete value, even when the preview is clipped.
                        let session = &live(s).app.sessions[index];
                        let entries = &session.conversation.entries;
                        if let Some(entry) = entries.iter().rev().find(|e| e.id == entry_id) {
                            let invocation =
                                Invocation::for_entry(index, session.transcript_id(entry), entry);
                            let result = invocation.call.result(entry, 0);
                            let value = part.value(&invocation.call, &result).to_owned();
                            copy_feedback::text(s, tx, &feedback_key, value);
                        }
                    })
                    .build(k)
                    .key(copy_key)
                    .pin(None, Some(0.0), Some(0.0), None),
            ),
    );
    let lines = value.lines().count();
    if full_key.is_some() || lines > 13 {
        let plural = if lines == 1 { "" } else { "s" };
        let count = if full_key.is_some() && !full {
            format!("Preview · {lines} line{plural} total")
        } else {
            format!("{lines} line{plural}")
        };
        let mut footer = row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(ui::caption(count, k).grow(1.0));
        if let Some(full_key) = full_key {
            let anchor = format!("{key}-expand");
            footer = footer.child(
                ui::Button::new(if full {
                    "Show less"
                } else {
                    "Show full output"
                })
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx({
                    let anchor = anchor.clone();
                    move |s: &mut Workspace, tx| {
                        tx.keep_on_screen(&anchor);
                        toggle(&mut live_mut(s).expanded, &full_key);
                    }
                })
                .build(k)
                .h(24.0)
                .key(anchor),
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
        .label(label)
        .key(key),
    )
}

#[cfg(test)]
mod tests {
    use super::last_three;

    #[test]
    fn live_tail_normalizes_crlf_and_keeps_empty_lines() {
        assert_eq!(last_three("first\r\né\r\n\r\nlast\r\n"), "é\n\nlast");
        assert_eq!(last_three("\nlast"), "\nlast");
        assert_eq!(last_three("done\r"), "done\r");
    }
}
