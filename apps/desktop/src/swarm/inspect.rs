use super::{Workspace, eyebrow, live, live_mut};
use crate::{context::EditMenu, ui};
use rune::{El, col, row};
use rune_kit::{ButtonVariant, Kit};

pub(super) fn open(s: &mut Workspace, lead: usize, slot: usize) {
    let l = live_mut(s);
    if l.app.selected != Some(lead) {
        return;
    }
    if let Some(c) = l.app.swarm_child(lead, slot) {
        l.swarm.inspecting = Some(slot);
        l.app.refresh(c);
    }
}

pub(super) fn composer(s: &Workspace, i: usize, k: &Kit) -> El {
    let l = live(s);
    row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(
            ui::field(
                &l.drafts[i],
                "Message orchestrator",
                "Message the orchestrator…",
                k,
            )
            .grow(1.)
            .min_w(0.)
            .edit_menu("swarm-orchestrator-draft", move |s| {
                live_mut(s).drafts.get_mut(i)
            }),
        )
        .child(
            ui::Button::new("Send to orchestrator")
                .variant(ButtonVariant::Outline)
                .disabled(l.drafts[i].text.trim().is_empty())
                .on_press_tx(move |s: &mut Workspace, tx| {
                    let l = live_mut(s);
                    if l.app.selected == Some(i) {
                        l.send_to(i, tx);
                    }
                })
                .build(k)
                .key("swarm-orchestrator-send"),
        )
}

pub(super) fn view(s: &Workspace, i: usize, slot: usize, k: &Kit) -> El {
    let l = live(s);
    let Some(c) = l.app.swarm_child(i, slot) else {
        return ui::empty("Worker unavailable", "Return to the roster.", k);
    };
    let session = &l.app.sessions[c];
    let run = l.app.sessions[i].swarm.run.as_ref().unwrap();
    let host = run
        .setup
        .placement(slot)
        .map_or("Worker", |r| r.name.as_str());
    let mut pane = col().w_full().grow(1.).min_h(0.).gap(6.).child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(
                ui::Button::new("Back to board")
                    .on_press(|s: &mut Workspace| live_mut(s).swarm.inspecting = None)
                    .build(k)
                    .key("swarm-inspect-back"),
            )
            .child(
                eyebrow(&format!("#{:02} · {host} · {}", slot + 1, session.title), k)
                    .grow(1.)
                    .truncate(),
            )
            .child(
                ui::Button::new("Stop turn")
                    .disabled(!session.working())
                    .on_press(move |s: &mut Workspace| live_mut(s).app.cancel(c))
                    .build(k),
            ),
    );
    if run.workers[slot].role == caelum_core::application::swarm::Role::Write {
        let project = run.setup.placement(slot).map(|p| p.project.clone());
        pane = pane.child(
            ui::Button::new("View runner changes")
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    l.swarm.inspecting = None;
                    l.swarm.tab = super::Tab::Changes;
                    l.swarm.review_runner = project.clone();
                    l.swarm.diff_loaded = false;
                    l.app.review_swarm(i);
                })
                .build(k),
        );
    }
    if let Some(p) = crate::questions::active(l, c) {
        pane = pane.child(crate::questions::view(s, k, c, p, 0.));
    }
    for p in l.app.approvals.iter().filter(|p| {
        p.provider == session.scope.provider.as_str()
            && p.project_path == session.scope.project
            && p.session_id.as_ref() == session.remote_id.as_ref()
    }) {
        pane = pane
            .child(ui::caption(&p.summary, k))
            .child(ui::caption(&p.description, k).wrap())
            .child(crate::live::approval_actions(l, p, k));
    }
    pane.child(crate::live::transcript_for(s, k, c, true, 4., true))
}
