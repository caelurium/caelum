use super::{Tab, Workspace, live_mut};
use crate::{live::TranscriptPane, ui};
use caelum_core::application::swarm::{Role, Run};
use rune::{El, ScrollPos, Tx, col, row, text};
use rune_kit::Kit;
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(crate) struct ChatReading {
    pub(crate) position: Rc<Cell<ScrollPos>>,
    anchor: Option<(String, f32)>,
}

fn park_chat(s: &mut Workspace, lead: usize, viewport: Option<[f32; 4]>, tx: &mut Tx) {
    let reading = &mut live_mut(s).swarm.chat_reading;
    reading.anchor = None;
    let position = reading.position.get();
    if position.offset[1] >= position.max[1] - 1.0 {
        return;
    }
    let Some([left, top, width, _]) = viewport else {
        return;
    };
    let stack = TranscriptPane::Orchestrator(None).rows_key(lead);
    tx.element_at_in(
        stack.clone(),
        left + width / 2.0,
        top + 1.0,
        move |s: &mut Workspace, hit, _| {
            let l = live_mut(s);
            if l.swarm.owner == Some(lead)
                && let Some(hit) = hit
                && let Some((_, row_path)) = hit.path().split_once(&format!("/{stack}/"))
            {
                l.swarm.chat_reading.anchor = Some((row_path.to_owned(), hit.rect()[1] - top));
            }
        },
    );
}

pub(crate) fn report(run: &Run, stage: Role) -> Option<&str> {
    match stage {
        Role::Explore => &run.explorer_confirmation,
        Role::Write => &run.writer_confirmation,
    }
    .as_deref()
    .map(str::trim)
    .filter(|body| !body.is_empty())
}

pub(super) fn select(s: &mut Workspace, lead: usize, stage: Option<Role>, tx: &mut Tx) {
    let l = live_mut(s);
    if l.swarm.owner != Some(lead) {
        return;
    }
    tx.instant();
    let viewport = TranscriptPane::Orchestrator(stage).scroll_key(lead);
    if stage.is_some() {
        tx.scroll_to_y(viewport, 0.0);
    } else if let Some((key, inset)) = l.swarm.chat_reading.anchor.take() {
        if let Some((row, _)) = key.split_once('/') {
            // Mount the virtual row before placing the element within it.
            tx.scroll_center_in_instant(&viewport, row);
        }
        tx.scroll_key_to(key, inset);
    } else {
        let chat = l.swarm.chat_reading.position.get();
        if chat.offset[1] >= chat.max[1] - 1.0 {
            tx.scroll_to_bottom_instant(viewport);
        } else {
            tx.scroll_to_y(viewport, chat.offset[1]);
        }
    }
    l.swarm.tab = Tab::Orchestrator(stage);
}

pub(super) fn orchestrator(
    s: &Workspace,
    lead: usize,
    run: &Run,
    expanded: Option<Role>,
    k: &Kit,
) -> El {
    let pane = TranscriptPane::Orchestrator(expanded);
    let viewport = rune::memo::window_layout(&pane.scroll_key(lead));
    let mut toggles = Vec::new();
    for (stage, key, label) in [
        (Role::Explore, "swarm-writer-brief", "Writer brief"),
        (Role::Write, "swarm-writer-review", "Writer review"),
    ] {
        if report(run, stage).is_none() {
            continue;
        }
        let open = expanded == Some(stage);
        toggles.push(
            k.interactive(
                row()
                    .h(26.0)
                    .px(6.0)
                    .gap(5.0)
                    .center_y()
                    .radius(6.0)
                    .child(ui::disclosure(open, k))
                    .child(text(label).font(k.ty.small_medium).color(if open {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    })),
            )
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .expanded(open)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press_tx(move |s: &mut Workspace, tx| {
                if expanded.is_none() {
                    park_chat(s, lead, viewport, tx);
                }
                select(s, lead, (!open).then_some(stage), tx)
            }),
        );
    }
    col()
        .key("swarm-orchestrator")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .children(
            (!toggles.is_empty()).then(|| row().w_full().max_w(840.0).gap(4.0).children(toggles)),
        )
        .child(crate::live::transcript_for(s, k, lead, true, 4.0, pane))
}
