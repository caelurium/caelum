//! Context compaction milestones with an optional streaming summary.
use super::toggle;
use crate::{
    Workspace, copy_feedback,
    live::{live, live_mut},
    panels, theme, ui,
};
use caelum_core::application::{
    Entry,
    presentation::{Outcome, entry_text, outcome},
};
use rune::{El, col, row, text};
use rune_kit::Kit;

pub fn compaction(
    s: &Workspace,
    k: &Kit,
    reduced: bool,
    index: usize,
    entry: &Entry,
    prefix: &str,
) -> El {
    let outcome = if entry.error.is_empty() {
        outcome(entry.status(), entry.complete())
    } else {
        Outcome::Failure
    };
    let title = match outcome {
        Outcome::Running => "Compacting context…",
        Outcome::Failure => "Context compaction failed",
        Outcome::Interrupted => "Context compaction interrupted",
        Outcome::Success => "Context compacted",
        _ => "Context compaction",
    };
    let summary = entry_text(entry);
    let has_summary = !summary.trim().is_empty();
    let owner = (
        index,
        live(s).app.sessions[index]
            .transcript_id(entry)
            .into_owned(),
    );
    let row_id = &owner.1;
    let expanded = has_summary && live(s).expanded.contains(&owner);
    let mut label = row()
        .gap(8.0)
        .center_y()
        .child(if outcome == Outcome::Running {
            ui::busy_text(title, k.ty.small_medium, k)
        } else {
            text(title)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
        });
    if outcome != Outcome::Running {
        label = label.child(ui::outcome(outcome, k));
    }
    if has_summary {
        label = label.child(ui::disclosure(expanded, k));
    }
    let key = format!("compaction-{index}-{row_id}");
    let label = if has_summary {
        let anchor = key.clone();
        let owner = owner.clone();
        ui::inline_action(label.px(8.0).py(6.0).radius(6.0), k)
            .label(title)
            .description("Compaction summary")
            .expanded(expanded)
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                tx.keep_on_screen(&anchor);
                toggle(&mut live_mut(s).expanded, &owner);
            })
    } else {
        label.px(8.0).py(6.0).role("status").label(title)
    };
    let line = || rune::el().grow(1.0).h(1.0).fill(k.c.border_muted);
    let mut body = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(line())
            .child(label.key(key))
            .child(line()),
    );
    if !entry.error.is_empty() {
        body = body.child(
            ui::caption(&entry.error, k)
                .color(k.c.danger.fg)
                .selectable(true),
        );
    }
    if expanded {
        let copy = summary.clone();
        let key = format!("copy-compaction-{index}-{row_id}");
        let feedback = key.clone();
        let button = copy_feedback::button(s, &key, "Copy context summary")
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                copy_feedback::text(s, tx, &feedback, &copy);
            })
            .build(k)
            .key(key);
        body = body.child(
            col()
                .w_full()
                .pl(14.0)
                .child(rune::el().w(1.0).fill(k.c.border_muted).pin(
                    Some(0.0),
                    Some(0.0),
                    None,
                    Some(0.0),
                ))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(ui::caption("Context summary", k).grow(1.0))
                        .child(button),
                )
                .child(
                    crate::diagrams::transcript(s, k, prefix, index, row_id, summary)
                        .selectable(true)
                        .streaming(!entry.complete())
                        .reveal(if reduced { 0.0 } else { 0.12 })
                        .on_link_tx(move |s: &mut Workspace, url, tx| {
                            panels::open_link(s, index, url, tx)
                        })
                        .render(&theme::markdown(k))
                        .key(format!("compaction-md-{index}-{row_id}")),
                ),
        );
    }
    body
}
