use super::{
    ActionTone, ModelTarget, PAUSE, PLAY, PLUS, STOP, Tab, Workspace, action_button, live, live_mut,
};
use crate::ui;
use caelum_core::application::{
    presentation::{duration, excerpt, now},
    swarm::{MailState, Phase, Recovery, Review, Run, Turn, Worker, WorkerState},
};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, glyphs};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Group {
    Queued,
    Running,
    Input,
    Done,
    Attention,
}
impl Group {
    const ALL: [Self; 5] = [
        Self::Queued,
        Self::Running,
        Self::Input,
        Self::Done,
        Self::Attention,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Running => "Running",
            Self::Input => "Needs input",
            Self::Done => "Complete",
            Self::Attention => "Attention",
        }
    }
    pub(super) fn ink(self, k: &Kit) -> Color {
        match self {
            Self::Queued => k.c.text_muted,
            Self::Running => k.c.text_accent,
            Self::Input => k.c.warning.fg,
            Self::Done => k.c.success.fg,
            Self::Attention => k.c.danger.fg,
        }
    }
}

fn state(w: &Worker, input: bool) -> (Group, &str) {
    if input {
        return (Group::Input, "Needs input");
    }
    match &w.state {
        WorkerState::Queued => (Group::Queued, "Queued"),
        WorkerState::Preparing => (Group::Queued, "Provisioning"),
        WorkerState::Child { turn, .. } => match turn {
            Turn::Assigned => (Group::Queued, "Sent"),
            Turn::Undelivered => (Group::Attention, "Not sent"),
            Turn::Running => (Group::Running, "Running"),
            Turn::Complete => w
                .evidence_blocker()
                .map_or((Group::Done, "Complete"), |reason| {
                    (Group::Attention, reason)
                }),
            Turn::Failed(_) => (Group::Attention, "Failed"),
            Turn::Interrupted => (Group::Attention, "Stopped"),
            Turn::Unconfirmed => (Group::Attention, "Unconfirmed"),
        },
        WorkerState::Failed(_) => (Group::Attention, "Failed"),
        WorkerState::Stopped => (Group::Attention, "Stopped"),
    }
}

pub(crate) fn summary(app: &caelum_core::application::Workspace, i: usize) -> Option<String> {
    let r = app.sessions.get(i)?.swarm.run.as_ref()?;
    if r.phase == Phase::Planning {
        return Some(format!("Swarm · planning for {} workers", r.setup.workers));
    }
    let input = app.swarm_input_count(i);
    let done = r
        .workers
        .iter()
        .filter(|w| state(w, false).0 == Group::Done)
        .count();
    Some(if input > 0 {
        format!(
            "Swarm · {input} need input · {done}/{} complete",
            r.setup.workers
        )
    } else if matches!(r.phase, Phase::Failed(_)) {
        "Swarm · planning failed".into()
    } else if matches!(r.phase, Phase::Stopped { .. }) {
        format!("Swarm stopped · {done}/{} complete", r.setup.workers)
    } else {
        format!("Swarm · {done}/{} complete", r.setup.workers)
    })
}

pub(super) fn view(s: &Workspace, i: usize, width: f32, k: &Kit) -> El {
    let l = live(s);
    let Some(r) = l.app.sessions[i].swarm.run.as_deref() else {
        return ui::empty("No swarm yet", "Open the launcher to start a run.", k);
    };
    let compact = width < 700.0;
    let groups: Vec<_> = r
        .workers
        .iter()
        .zip(l.app.swarm_children(i))
        .enumerate()
        .map(|(slot, (w, child))| {
            let (mut g, mut label) = state(
                w,
                !matches!(r.phase, Phase::Stopped { .. })
                    && !r.worker_retired(slot)
                    && child.is_some_and(|j| l.app.needs_input(&l.app.sessions[j])),
            );
            if w.state == WorkerState::Queued
                && let Some(reason) = r.wait_reason(slot)
            {
                label = reason;
            }
            match w.recovery() {
                Some(Recovery::Queued) => {
                    label = l
                        .app
                        .swarm_followup_wait(i, slot)
                        .unwrap_or("Evidence request queued");
                    if g != Group::Input {
                        g = Group::Queued;
                    }
                }
                Some(Recovery::Checking) => {
                    g = Group::Running;
                    label = "Checking evidence";
                }
                _ => {}
            }
            if w.assignment_complete()
                && !r.worker_retired(slot)
                && matches!(r.phase, Phase::Ready { .. } | Phase::Paused { .. })
                && g != Group::Input
            {
                (g, label) = match r.mail_state(slot) {
                    Some(MailState::Claimed) => (Group::Running, "Handling messages"),
                    Some(MailState::Unconfirmed) => (Group::Attention, "Follow-up unconfirmed"),
                    Some(MailState::Queued) => (
                        Group::Queued,
                        l.app
                            .swarm_followup_wait(i, slot)
                            .unwrap_or("Messages queued"),
                    ),
                    _ => (Group::Done, "Available"),
                };
            }
            if g == Group::Running
                && child.is_some_and(|c| l.app.sessions[c].conversation.retrying())
            {
                g = Group::Queued;
                label = "Provider retry";
            }
            (child, g, label)
        })
        .collect();
    let total = r.setup.workers;
    let done = r.workers.iter().filter(|w| w.assignment_complete()).count();
    let phase = match &r.phase {
        Phase::Planning => "Planning",
        Phase::Verifying { .. } => "Verifying runners",
        Phase::Paused { .. } => "Scheduling paused",
        Phase::Failed(_) => "Launch failed",
        Phase::Stopped { .. } => "Stopped",
        Phase::Ready { .. } if r.active() => "Live run",
        Phase::Ready { .. } => "Run finished",
    };
    let mut counts = row().w_full().gap(if compact { 3.0 } else { 8.0 });
    for group in Group::ALL {
        let group_name = if group == Group::Done
            && matches!(r.phase, Phase::Ready { .. } | Phase::Paused { .. })
        {
            "Available"
        } else {
            group.name()
        };
        let n = groups.iter().filter(|(_, g, _)| *g == group).count();
        let active = l.swarm.filter == Some(group);
        let tone = group.ink(k);
        let card = col()
            .grow(1.0)
            .min_w(0.0)
            .px(if compact { 7.0 } else { 12.0 })
            .py(6.0)
            .gap(2.0)
            .radius(8.0)
            .fill(if active {
                k.alpha(tone, 0.13)
            } else {
                k.c.layer_01
            })
            .border(1.0, if active { tone } else { k.c.border_base })
            .child(
                row()
                    .center_y()
                    .gap(5.0)
                    .child(el().size(5.0, 5.0).radius(3.0).fill(tone))
                    .child(
                        text(group_name)
                            .font(k.ty.small)
                            .color(k.c.text_muted)
                            .truncate(),
                    ),
            )
            .child(
                text(n.to_string())
                    .font(TextStyle::new(20.0, 580.0))
                    .color(k.c.text_base),
            );
        counts = counts.child(
            k.interactive(card)
                .role("button")
                .focusable(true)
                .label(format!("Filter {group_name} workers: {n}"))
                .key(format!("swarm-metric-{group:?}"))
                .on_press(move |s: &mut Workspace| {
                    let st = &mut live_mut(s).swarm;
                    st.tab = Tab::Workers;
                    st.filter = if st.filter == Some(group) {
                        None
                    } else {
                        Some(group)
                    };
                }),
        );
    }
    let mut strip = row().w_full().gap(2.0);
    for (_, g, _) in &groups {
        strip = strip.child(
            el().grow(1.0)
                .min_w(0.0)
                .h(4.0)
                .radius(2.0)
                .fill(k.alpha(g.ink(k), 0.72)),
        );
    }
    let elapsed = duration(now().saturating_sub(r.started));
    let runners_summary = if r.setup.pool.is_empty() {
        String::new()
    } else {
        let names = r
            .setup
            .pool
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        format!("  ·  {names}")
    };
    let lead_options = &l.app.sessions[i].options;
    let lead_model = l
        .app
        .choices
        .get(&l.app.sessions[i].scope)
        .and_then(|c| {
            c.models
                .iter()
                .find(|m| Some(&m.id) == lead_options.model.as_ref())
        })
        .map(|m| m.name.as_str())
        .or(lead_options.model.as_deref())
        .unwrap_or("Default");
    let latest_activity = r.activity.last().map(|a| {
        let actor = a
            .worker
            .map_or_else(|| "Lead".to_owned(), |n| format!("#{:02}", n + 1));
        format!("{actor}: {}", excerpt(&a.text))
    });
    let mut head = col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(excerpt(r.display_title()))
                        .font(TextStyle::new(if compact { 18.0 } else { 23.0 }, 600.0))
                        .color(k.c.text_base)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0)
                        .help(&r.goal),
                )
                .child(
                    ui::caption(phase, k)
                        .color(if matches!(r.phase, Phase::Paused { .. }) {
                            k.c.warning.fg
                        } else {
                            k.c.text_accent
                        })
                        .px(7.0)
                        .py(3.0)
                        .radius(5.0)
                        .fill(k.alpha(
                            if matches!(r.phase, Phase::Paused { .. }) {
                                k.c.warning.fg
                            } else {
                                k.c.text_accent
                            },
                            0.11,
                        )),
                ),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .center_y()
                .gap(8.0)
                .child(
                    ui::caption(
                        format!(
                            "{elapsed}  ·  {total} workers ({} explorers / {} writers){runners_summary}",
                            total - r.setup.writers,
                            r.setup.writers
                        ),
                        k,
                    )
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
                )
                .child(
                    k.interactive(
                        row()
                            .h(24.0)
                            .px(7.0)
                            .gap(5.0)
                            .center_y()
                            .radius(6.0)
                            .child(ui::caption("Orchestrator", k))
                            .child(
                                text(lead_model)
                                    .font(k.ty.small_medium)
                                    .color(k.c.text_base),
                            )
                            .child(
                                icon(&glyphs::CHEVRON_DOWN, 11.0)
                                    .color(k.c.icon_muted)
                                    .a11y_hidden(),
                            ),
                    )
                    .role("button")
                    .label(format!("Orchestrator: {lead_model}"))
                    .focusable(true)
                    .focus_ring(1.5, 0.0, k.c.border_focus)
                    .on_press(move |s: &mut Workspace| {
                        crate::models::open_swarm(s, i, ModelTarget::Orchestrator)
                    })
                    .help("Change the lead orchestrator model")
                    .key(ModelTarget::Orchestrator.anchor()),
                ),
        )
        .child(counts)
        .child(strip)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .child(ui::caption(
                    format!("{done} of {total} assignments complete"),
                    k,
                ))
                .child(
                    latest_activity
                        .map(|line| {
                            ui::caption(format!("·  {line}"), k)
                                .truncate()
                                .grow(1.0)
                                .min_w(0.0)
                        })
                        .unwrap_or_else(|| el().grow(1.0)),
                )
                .children(r.active().then(|| {
                    super::concurrency_slider(
                        r.setup.concurrency,
                        true,
                        "swarm-board-concurrency",
                        move |s, n| live_mut(s).app.set_swarm_concurrency(i, n),
                        k,
                    )
                })),
        );
    if let Phase::Failed(e) = &r.phase {
        head = head.child(ui::notice("Planning failed", e, k));
    }
    let mut recovery = Vec::new();
    for project in &r.paused_runners {
        if let Some(runner) = r.setup.pool.iter().find(|r| &r.project == project) {
            let target = project.clone();
            recovery.push(
                action_button(
                    format!("Reconnect {}", runner.name),
                    Some(&ui::REFRESH),
                    ActionTone::Neutral,
                    false,
                    k,
                )
                .on_press(move |s: &mut Workspace| {
                    crate::remote::native::reconnect_runner(live_mut(s), &target)
                }),
            );
        }
    }
    if r.handoffs
        .iter()
        .any(|h| h.delivery == caelum_core::application::swarm::Delivery::Unconfirmed)
        || r.workers.iter().enumerate().any(|(slot, w)| {
            r.mail_state(slot) == Some(MailState::Unconfirmed)
                || matches!(
                    w.state,
                    WorkerState::Child {
                        turn: Turn::Unconfirmed,
                        ..
                    }
                )
        })
    {
        recovery.push(
            action_button(
                "Reconnect workers",
                Some(&ui::REFRESH),
                ActionTone::Neutral,
                false,
                k,
            )
            .on_press(move |s: &mut Workspace| live_mut(s).app.reconnect_swarm(i))
            .key("swarm-reconnect"),
        );
    }
    if !recovery.is_empty() && !matches!(r.phase, Phase::Stopped { .. }) {
        head = head.child(row().w_full().flex_wrap().gap(6.0).children(recovery));
    }
    let mut tabs = row().center_y().gap(2.0);
    for (tab, base, count) in [
        (Tab::Workers, "Workers", 0),
        (Tab::Orchestrator, "Orchestrator", 0),
        (Tab::Activity, "Activity", r.activity.len()),
        (Tab::Messages, "Messages", r.message_count()),
        (Tab::Changes, "Changes", 0),
    ] {
        tabs = tabs.child(
            board_tab(
                base,
                (count > 0).then_some(count),
                l.swarm.tab == tab,
                compact,
                k,
            )
            .key(format!("swarm-tab-{base}"))
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                l.swarm.tab = tab;
                if tab == Tab::Changes && matches!(l.app.sessions[i].swarm.review, Review::Idle) {
                    l.app.review_swarm(i);
                    l.swarm.diff_loaded = false;
                }
                if tab == Tab::Changes {
                    super::review::sync_diff(l);
                }
            }),
        );
    }
    let controls = col()
        .w_full()
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .pb(4.0)
                .child(tabs)
                .child(el().grow(1.0))
                .children((!r.workers.is_empty() && !r.active()).then(|| {
                    action_button("Send findings", None, ActionTone::Neutral, false, k)
                        .on_press(move |s: &mut Workspace| {
                            if live_mut(s).app.send_swarm_findings(i) {
                                super::chat(s);
                            }
                        })
                        .help("Send worker findings to the lead orchestrator")
                        .key("swarm-findings")
                }))
                .children(
                    (matches!(r.phase, Phase::Ready { .. }) && r.active()).then(|| {
                        action_button("Pause", Some(&PAUSE), ActionTone::Neutral, false, k)
                            .on_press(move |s: &mut Workspace| live_mut(s).app.pause_swarm(i))
                            .help("Pause scheduling new queued workers while active ones finish")
                            .key("swarm-pause")
                    }),
                )
                .children(matches!(r.phase, Phase::Paused { .. }).then(|| {
                    action_button("Resume", Some(&PLAY), ActionTone::Accent, false, k)
                        .on_press(move |s: &mut Workspace| live_mut(s).app.resume_swarm(i))
                        .help("Resume dispatching queued workers")
                        .key("swarm-resume-control")
                }))
                .child(if r.active() {
                    action_button("Stop", Some(&STOP), ActionTone::Danger, false, k)
                        .on_press(move |s: &mut Workspace| live_mut(s).app.stop_swarm(i))
                        .help("Stop swarm")
                        .key("swarm-stop")
                } else {
                    action_button("New run", Some(&PLUS), ActionTone::Neutral, false, k)
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            let session = &l.app.sessions[i];
                            let run = session.swarm.run.clone().unwrap();
                            let options = session.options.clone();
                            let next = l.app.new_session(session.scope.clone());
                            l.app.sessions[next].options = options;
                            l.sync_editors();
                            super::open(s, next);
                            let st = &mut live_mut(s).swarm;
                            st.setup = run.setup.clone();
                            st.count.replace_text(run.setup.workers.to_string());
                            st.writers.replace_text(run.setup.writers.to_string());
                            st.goal.replace_text(&run.goal);
                        })
                        .key("swarm-new")
                }),
        )
        .child(ui::divider(k));
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(head)
        .child(controls)
        .child(match l.swarm.tab {
            Tab::Workers => super::roster::view(s, i, r, &groups, compact, k),
            Tab::Orchestrator => crate::live::transcript_for(
                s,
                k,
                i,
                true,
                4.0,
                crate::live::TranscriptPane::Orchestrator,
            ),
            Tab::Activity => activity(s, i, r, k),
            Tab::Messages => super::messages::view(s, i, compact, k),
            Tab::Changes => super::review::changes(s, i, k),
        })
}

fn board_tab(title: &str, count: Option<usize>, active: bool, compact: bool, k: &Kit) -> El {
    let body = row()
        .h(32.0)
        .px(if compact { 5.0 } else { 10.0 })
        .gap(if compact { 4.0 } else { 6.0 })
        .center_y()
        .radius(6.0)
        .child(
            text(title)
                .font(if active { k.ty.ui_medium } else { k.ty.ui })
                .color(if active {
                    k.c.text_base
                } else {
                    k.c.text_muted
                }),
        )
        .children(count.map(|n| {
            text(n.to_string())
                .font(TextStyle::new(10.5, 550.0))
                .color(if active {
                    k.c.text_base
                } else {
                    k.c.text_muted
                })
                .px(5.5)
                .py(1.0)
                .radius(9.0)
                .fill(if active {
                    k.c.layer_02
                } else {
                    k.alpha(k.c.text_muted, 0.12)
                })
        }))
        .children(active.then(|| {
            el().h(2.0)
                .radius(1.0)
                .fill(k.c.text_base)
                .pin(Some(8.0), None, Some(8.0), Some(0.0))
        }));
    k.interactive(body)
        .role("tab")
        .label(title)
        .focusable(true)
        .focus_selected(active)
        .focus_ring(1.5, 0.0, k.c.border_focus)
}

fn activity(_: &Workspace, i: usize, r: &Run, k: &Kit) -> El {
    let kit = k.clone();
    let n = r.activity.len();
    let clearance = crate::composer::clearance();
    let rows = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            n + 1,
            36.0,
            move |_: &Workspace, j| {
                if j == n {
                    "swarm-activity-tail".into()
                } else {
                    format!("swarm-event-{}", n - j - 1).into()
                }
            },
            move |s: &Workspace, j| {
                if j == n {
                    return el().w_full().h(clearance);
                }
                let Some(run) = live(s).app.sessions[i].swarm.run.as_ref() else {
                    return el();
                };
                let Some(a) = run.activity.iter().rev().nth(j) else {
                    return el();
                };
                let child = a.worker.and_then(|slot| live(s).app.swarm_child(i, slot));
                let seconds = a.at.saturating_sub(run.started) / 1000;
                let body = row()
                    .w_full()
                    .h(36.0)
                    .center_y()
                    .gap(10.0)
                    .child(
                        ui::caption(format!("{:02}:{:02}", seconds / 60, seconds % 60), &kit)
                            .w(46.0),
                    )
                    .child(
                        text(a.worker.map_or_else(
                            || "Lead".to_string(),
                            |n| format!("Worker {:02}", n + 1),
                        ))
                        .font(kit.ty.small_medium)
                        .color(kit.c.text_accent)
                        .w(70.0),
                    )
                    .child(
                        ui::caption(excerpt(&a.text), &kit)
                            .truncate()
                            .grow(1.0)
                            .help(&a.text),
                    );
                if let Some(slot) = a.worker.filter(|_| child.is_some()) {
                    kit.interactive(body)
                        .focusable(true)
                        .role("button")
                        .on_press(move |s: &mut Workspace| super::inspect::open(s, i, slot))
                } else {
                    body
                }
            },
        )
        .virtual_rows_version((
            clearance.round() as u32,
            n,
            r.activity.last().map(|a| (&a.at, &a.text)),
        ));
    col()
        .key("swarm-activity")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows)
        .scroll_bar(k)
}
