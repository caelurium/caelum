use super::{ActionTone, STOP, Workspace, action_button, live, live_mut};
use crate::ui;
use rune::{El, Icon, col, el, icon, row, text};
use rune_kit::Kit;

static PREV: Icon = Icon {
    name: "swarm-prev",
    view: 16.0,
    body: r#"<path d="M10 3.5 5.5 8 10 12.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

static NEXT: Icon = Icon {
    name: "swarm-next",
    view: 16.0,
    body: r#"<path d="M6 3.5 10.5 8 6 12.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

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
    let stepper = row()
        .center_y()
        .gap(2.0)
        .child(
            k.interactive(
                row()
                    .size(26.0, 26.0)
                    .center()
                    .radius(6.0)
                    .opacity(if prev.is_some() { 1.0 } else { 0.30 })
                    .child(icon(&PREV, 12.0).color(k.c.icon_muted).a11y_hidden()),
            )
            .role("button")
            .label("Previous worker")
            .disabled(prev.is_none())
            .focusable(prev.is_some())
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                if let Some(target) = prev {
                    open(s, i, target);
                }
            })
            .help("Previous worker")
            .key("swarm-inspect-prev"),
        )
        .child(
            k.interactive(
                row()
                    .size(26.0, 26.0)
                    .center()
                    .radius(6.0)
                    .opacity(if next.is_some() { 1.0 } else { 0.30 })
                    .child(icon(&NEXT, 12.0).color(k.c.icon_muted).a11y_hidden()),
            )
            .role("button")
            .label("Next worker")
            .disabled(next.is_none())
            .focusable(next.is_some())
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                if let Some(target) = next {
                    open(s, i, target);
                }
            })
            .help("Next worker")
            .key("swarm-inspect-next"),
        );
    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            action_button("Board", Some(&ui::BACK), ActionTone::Neutral, false, k)
                .on_press(|s: &mut Workspace| live_mut(s).swarm.inspecting = None)
                .help("Back to board")
                .key("swarm-inspect-back"),
        )
        .child(el().size(1.0, 14.0).fill(k.c.border_base))
        .child(stepper)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .pl(4.0)
                .center_y()
                .gap(7.0)
                .child(
                    text(format!("#{:02}", slot + 1))
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted)
                        .px(5.5)
                        .py(1.5)
                        .radius(4.0)
                        .fill(k.c.layer_01),
                )
                .child(
                    text(&session.title)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .min_w(0.0)
                        .shrink(),
                )
                .child(ui::caption(format!("·  {host}"), k).truncate()),
        );
    header = header.child(
        action_button("Messages", None, ActionTone::Neutral, false, k)
            .on_press(move |s: &mut Workspace| super::messages::for_worker(s, slot))
            .help("Messages involving this worker")
            .key("swarm-inspect-messages"),
    );
    if let Some(project) = writer_project {
        header = header.child(
            action_button("Changes", Some(&ui::BRANCH), ActionTone::Neutral, false, k)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    l.swarm.inspecting = None;
                    l.swarm.tab = super::Tab::Changes;
                    l.swarm.review_runner = project.clone();
                    l.swarm.diff_loaded = false;
                    l.app.review_swarm(i);
                })
                .help("View runner changes"),
        );
    }
    header = header.child(
        action_button(
            "Stop",
            Some(&STOP),
            ActionTone::Danger,
            !session.working(),
            k,
        )
        .on_press(move |s: &mut Workspace| live_mut(s).app.cancel(c))
        .help("Stop current worker turn"),
    );
    let mut pane = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(header)
        .child(ui::divider(k))
        .child(crate::live::transcript_for(
            s,
            k,
            c,
            true,
            4.0,
            crate::live::TranscriptPane::Split,
        ));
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
        let mut cards = col().w_full().max_w(840.0).gap(8.0);
        for p in approvals {
            cards = cards.child(
                ui::card(k)
                    .gap(6.0)
                    .child(ui::caption(&p.summary, k).color(k.c.text_base))
                    .child(ui::caption(&p.description, k).wrap())
                    .child(crate::live::approval_actions(l, p, k)),
            );
        }
        pane = pane.child(
            col()
                .w_full()
                .items_center()
                .pb(crate::composer::clearance())
                .child(cards),
        );
    }
    pane
}
