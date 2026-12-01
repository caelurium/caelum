use super::{Workspace, eyebrow, live, live_mut};
use crate::ui;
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
    let children = l.app.swarm_children(i);
    let prev = (0..slot).rev().find(|&n| children[n].is_some());
    let next = ((slot + 1)..children.len()).find(|&n| children[n].is_some());
    let writer_project = (run.workers[slot].role == caelum_core::application::swarm::Role::Write)
        .then(|| run.setup.placement(slot).map(|p| p.project.clone()));
    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(
            ui::Button::new("Back to board")
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| live_mut(s).swarm.inspecting = None)
                .build(k)
                .h(27.)
                .self_center()
                .key("swarm-inspect-back"),
        )
        .child(
            ui::Button::new("←")
                .variant(ButtonVariant::GhostMuted)
                .disabled(prev.is_none())
                .on_press(move |s: &mut Workspace| {
                    if let Some(target) = prev {
                        open(s, i, target);
                    }
                })
                .build(k)
                .size(27., 27.)
                .px(0.)
                .self_center()
                .help("Previous worker")
                .key("swarm-inspect-prev"),
        )
        .child(
            ui::Button::new("→")
                .variant(ButtonVariant::GhostMuted)
                .disabled(next.is_none())
                .on_press(move |s: &mut Workspace| {
                    if let Some(target) = next {
                        open(s, i, target);
                    }
                })
                .build(k)
                .size(27., 27.)
                .px(0.)
                .self_center()
                .help("Next worker")
                .key("swarm-inspect-next"),
        )
        .child(
            eyebrow(&format!("#{:02} · {host} · {}", slot + 1, session.title), k)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    if let Some(project) = writer_project {
        header = header.child(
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
                .build(k)
                .h(27.)
                .self_center(),
        );
    }
    header = header.child(
        ui::Button::new("Stop turn")
            .variant(ButtonVariant::Outline)
            .disabled(!session.working())
            .on_press(move |s: &mut Workspace| live_mut(s).app.cancel(c))
            .build(k)
            .h(27.)
            .self_center(),
    );
    let mut pane = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(8.)
        .child(header)
        .child(crate::live::transcript_for(s, k, c, true, 4., true));
    let approvals: Vec<_> = l
        .app
        .approvals
        .iter()
        .filter(|p| {
            p.provider == session.scope.provider.as_str()
                && p.project_path == session.scope.project
                && p.session_id.as_ref() == session.remote_id.as_ref()
        })
        .collect();
    if !approvals.is_empty() {
        let mut cards = col().w_full().max_w(840.).gap(8.);
        for p in approvals {
            cards = cards.child(
                ui::card(k)
                    .gap(6.)
                    .child(ui::caption(&p.summary, k).color(k.c.text_base))
                    .child(ui::caption(&p.description, k).wrap())
                    .child(crate::live::approval_actions(l, p, k)),
            );
        }
        pane = pane.child(col().w_full().items_center().child(cards));
    }
    pane
}
