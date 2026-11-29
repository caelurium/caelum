use super::{ModelTarget, Tab, Workspace, eyebrow, live, live_mut};
use crate::{context::EditMenu, ui};
use caelum_core::application::{
    presentation::excerpt,
    swarm::{Phase, Review, Run, Turn, Worker, WorkerState},
};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{
    ButtonVariant, Kit, ScrollBar,
    diff::{self, DiffView},
};
use std::rc::Rc;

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
    fn ink(self, k: &Kit) -> Color {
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
            Turn::Complete => (Group::Done, "Complete"),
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
        .filter(|w| {
            matches!(
                w.state,
                WorkerState::Child {
                    turn: Turn::Complete,
                    ..
                }
            )
        })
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
        .map(|(w, child)| {
            let (mut g, mut label) = state(
                w,
                child.is_some_and(|j| l.app.needs_input(&l.app.sessions[j])),
            );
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
    let done = groups.iter().filter(|(_, g, _)| *g == Group::Done).count();
    let phase = match &r.phase {
        Phase::Planning => "Planning",
        Phase::Paused { .. } => "Scheduling paused",
        Phase::Failed(_) => "Launch failed",
        Phase::Stopped { .. } if r.active() => "Stopping",
        Phase::Stopped { .. } => "Stopped",
        Phase::Ready { .. } if r.active() => "Live run",
        Phase::Ready { .. } => "Run finished",
    };
    let mut counts = row().w_full().gap(if compact { 3.0 } else { 8.0 });
    for group in Group::ALL {
        let n = groups.iter().filter(|(_, g, _)| *g == group).count();
        let active = l.swarm.filter == Some(group);
        let tone = group.ink(k);
        let card = col()
            .grow(1.0)
            .min_w(0.0)
            .px(if compact { 7.0 } else { 12.0 })
            .py(8.0)
            .gap(3.0)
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
                        text(group.name())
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
                .label(format!("Filter {} workers: {n}", group.name()))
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
    let mut head = col()
        .w_full()
        .gap(9.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(&r.goal)
                        .font(TextStyle::new(if compact { 18.0 } else { 23.0 }, 600.0))
                        .color(k.c.text_base)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0)
                        .help(&r.goal),
                )
                .child(
                    ui::caption(phase, k)
                        .color(k.c.text_accent)
                        .px(7.0)
                        .py(3.0)
                        .radius(5.0)
                        .fill(k.alpha(k.c.text_accent, 0.09)),
                ),
        )
        .child(ui::caption(
            format!(
                "{total} workers  ·  {} explorers  /  {} writers",
                total - r.setup.writers,
                r.setup.writers
            ),
            k,
        ))
        .child(counts)
        .child(strip)
        .child(ui::caption(
            format!("{done} of {total} assignments complete"),
            k,
        ));
    if let Phase::Failed(e) = &r.phase {
        head = head.child(ui::notice("Planning failed", e, k));
    }
    if matches!(r.phase, Phase::Paused { .. }) {
        head = head.child(
            ui::Button::new("Resume queued assignments")
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| live_mut(s).app.resume_swarm(i))
                .build(k)
                .key("swarm-resume"),
        );
    }
    if r.workers.iter().any(|w| {
        matches!(
            w.state,
            WorkerState::Child {
                turn: Turn::Unconfirmed,
                ..
            }
        )
    }) {
        head = head.child(
            ui::Button::new("Reconnect workers")
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| live_mut(s).app.reconnect_swarm(i))
                .build(k)
                .key("swarm-reconnect"),
        );
    }
    let mut tabs = ui::segmented_track(k);
    for (tab, label) in [
        (Tab::Workers, "Workers"),
        (Tab::Activity, "Activity"),
        (Tab::Changes, "Changes"),
    ] {
        tabs = tabs.child(
            ui::segment(label, l.swarm.tab == tab, k)
                .key(format!("swarm-tab-{label}"))
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    l.swarm.tab = tab;
                    if tab == Tab::Changes && matches!(l.app.sessions[i].swarm.review, Review::Idle)
                    {
                        l.app.review_swarm(i);
                        l.swarm.diff_loaded = false;
                    }
                    if tab == Tab::Changes {
                        sync_diff(l);
                    }
                }),
        );
    }
    let controls = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(tabs)
        .child(el().grow(1.0))
        .children((!r.workers.is_empty() && !r.active()).then(|| {
            ui::Button::new("Send findings to lead")
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| {
                    if live_mut(s).app.send_swarm_findings(i) {
                        super::chat(s);
                    }
                })
                .build(k)
                .h(27.0)
                .self_center()
                .key("swarm-findings")
        }))
        .child(if r.active() {
            ui::Button::new("Stop swarm")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| live_mut(s).app.stop_swarm(i))
                .build(k)
                .h(27.0)
                .self_center()
                .key("swarm-stop")
        } else {
            ui::Button::new("New run")
                .variant(ButtonVariant::GhostMuted)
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
                .build(k)
                .h(27.0)
                .self_center()
                .key("swarm-new")
        });
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(head)
        .child(ui::divider(k))
        .child(controls)
        .child(match l.swarm.tab {
            Tab::Workers => workers(s, i, r, &groups, compact, k),
            Tab::Activity => activity(s, i, r, k),
            Tab::Changes => changes(s, i, k),
        })
}

fn workers(
    s: &Workspace,
    i: usize,
    r: &Run,
    groups: &[(Option<usize>, Group, &str)],
    compact: bool,
    k: &Kit,
) -> El {
    let l = live(s);
    l.swarm.visible_turns.borrow_mut().clear();
    let search = ui::field(
        &l.swarm.search,
        "Find a worker",
        "Find a worker, assignment or worktree…",
        k,
    )
    .edit_menu("swarm-search", |s| Some(&mut live_mut(s).swarm.search))
    .min_w(0.0)
    .grow(1.0);
    let query = l.swarm.search.text.trim().to_lowercase();
    let mut list = Vec::new();
    for (slot, (w, &(child, group, label))) in r.workers.iter().zip(groups).enumerate() {
        if l.swarm.filter.is_some_and(|g| g != group) {
            continue;
        }
        let detail = match &w.state {
            WorkerState::Failed(e)
            | WorkerState::Child {
                turn: Turn::Failed(e),
                ..
            } => e.clone(),
            _ if group == Group::Input => child
                .and_then(|c| crate::questions::preview(l, c))
                .unwrap_or_else(|| "Permission requested · open worker".into()),
            _ if group == Group::Running => child
                .and_then(|c| l.app.turn_preview(&l.app.sessions[c]).text)
                .unwrap_or_else(|| w.brief.clone()),
            _ if !w.report.is_empty() => excerpt(&w.report),
            _ => w.brief.clone(),
        };
        let actual = model_label(w.model.id.as_deref(), w.model.effort.as_deref());
        let id = child
            .map(|c| &l.app.sessions[c].options)
            .filter(|o| o.model.is_some())
            .map(|o| model_label(o.model.as_deref(), o.effort.as_deref()))
            .filter(|next| next != &actual)
            .map(|next| format!("{actual} → {next} next"))
            .unwrap_or(actual);
        let path = w.state.key().map_or("", |k| k.scope.project.as_str());
        if !query.is_empty()
            && !format!(
                "{} {} {} {detail} {id} {path} {label} {}",
                w.title,
                w.brief,
                w.role.label(),
                slot + 1
            )
            .to_lowercase()
            .contains(&query)
        {
            continue;
        }
        list.push((
            slot,
            child,
            group,
            label.to_string(),
            w.title.clone(),
            detail,
            id,
            w.role,
            l.swarm.selection.contains(&slot),
            matches!(r.phase, Phase::Ready { .. })
                && matches!(
                    w.state,
                    WorkerState::Failed(_)
                        | WorkerState::Child {
                            turn: Turn::Failed(_) | Turn::Interrupted | Turn::Undelivered,
                            ..
                        }
                )
                && child.is_none_or(|c| l.app.sessions[c].can_send()),
        ));
    }
    let list = Rc::new(list);
    let keys = list.clone();
    let rows = list.clone();
    let kit = k.clone();
    let mut toolbar = row().w_full().gap(8.0).center_y().child(search);
    if l.swarm.filter.is_some() {
        toolbar = toolbar.child(
            ui::Button::new("Clear filter")
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| live_mut(s).swarm.filter = None)
                .build(k)
                .h(26.0)
                .self_center(),
        );
    }
    if !l.swarm.selection.is_empty() {
        toolbar = toolbar.child(
            ui::Button::new(format!("Next model · {}", l.swarm.selection.len()))
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| {
                    crate::models::open_swarm(s, i, ModelTarget::Selected)
                })
                .build(k)
                .key(ModelTarget::Selected.anchor())
                .h(28.0)
                .self_center(),
        );
    }
    let roster = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            list.len(),
            55.0,
            move |_: &Workspace, j| format!("swarm-row-{}", keys[j].0).into(),
            move |s: &Workspace, j| {
                let (slot, child, group, label, title, detail, model, role, selected, retry) =
                    &rows[j];
                let (slot, child) = (*slot, *child);
                if *group == Group::Running
                    && let Some(c) = child
                {
                    live(s).swarm.visible_turns.borrow_mut().insert(c);
                }
                let k = &kit;
                let number = ui::Button::new(if *selected {
                    "✓".to_string()
                } else {
                    format!("{:02}", slot + 1)
                })
                .variant(if *selected {
                    ButtonVariant::Outline
                } else {
                    ButtonVariant::GhostMuted
                })
                .disabled(child.is_none())
                .on_press(move |s: &mut Workspace| {
                    let st = &mut live_mut(s).swarm;
                    if !st.selection.remove(&slot) {
                        st.selection.insert(slot);
                    }
                })
                .build(k)
                .size(30.0, 26.0)
                .px(0.0)
                .self_center()
                .key(format!("swarm-select-{slot}"))
                .help("Select for a next-turn model change");
                let main = row()
                    .grow(1.0)
                    .min_w(0.0)
                    .h(48.0)
                    .center_y()
                    .gap(8.0)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(
                                text(title)
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .truncate(),
                            )
                            .child(
                                ui::caption(
                                    if compact {
                                        format!("{} · {model} · {detail}", role.label())
                                    } else {
                                        detail.clone()
                                    },
                                    k,
                                )
                                .truncate(),
                            ),
                    )
                    .children((!compact).then(|| {
                        col()
                            .w(138.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(ui::caption(role.label(), k))
                            .child(ui::caption(model, k).truncate().help(model))
                    }))
                    .child(
                        text(label)
                            .font(k.ty.small_medium)
                            .color(group.ink(k))
                            .px(7.0)
                            .py(3.0)
                            .radius(5.0)
                            .fill(k.alpha(group.ink(k), 0.10)),
                    );
                col()
                    .w_full()
                    .h(55.0)
                    .justify_center()
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(6.0)
                            .child(number)
                            .children(retry.then(|| {
                                ui::Button::new("Retry")
                                    .variant(ButtonVariant::Outline)
                                    .on_press(move |s: &mut Workspace| {
                                        live_mut(s).app.retry_swarm_worker(i, slot);
                                    })
                                    .build(k)
                                    .h(24.0)
                                    .self_center()
                                    .key(format!("swarm-retry-{slot}"))
                            }))
                            .child(
                                k.interactive(main)
                                    .role("button")
                                    .focusable(child.is_some())
                                    .disabled(child.is_none())
                                    .label(format!("Open worker {}: {title}, {label}", slot + 1))
                                    .help(format!("{detail}\n{model}"))
                                    .key(format!("swarm-open-{slot}"))
                                    .on_press(move |s: &mut Workspace| {
                                        if let Some(c) = child {
                                            crate::live::select_session(s, c);
                                        }
                                    }),
                            ),
                    )
                    .child(ui::divider(k))
            },
        )
        .virtual_rows_version((compact, list.as_ref()));
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(toolbar)
        .child(if list.is_empty() {
            ui::empty(
                if r.phase == Phase::Planning {
                    "Preparing assignments"
                } else {
                    "No workers to show"
                },
                if r.phase == Phase::Planning {
                    "The lead is planning this run."
                } else {
                    "Try another filter or inspect Activity."
                },
                k,
            )
        } else {
            col()
                .key("swarm-roster")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(roster)
                .scroll_bar(k)
        })
}

fn model_label(id: Option<&str>, effort: Option<&str>) -> String {
    let id = id.unwrap_or("Agent default");
    match effort.filter(|e| !e.is_empty() && *e != "default") {
        Some(e) => format!("{id} · {e}"),
        None => id.to_owned(),
    }
}

fn activity(_: &Workspace, i: usize, r: &Run, k: &Kit) -> El {
    let kit = k.clone();
    let n = r.activity.len();
    let rows = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            n,
            36.0,
            move |_: &Workspace, j| format!("swarm-event-{}", n - j - 1).into(),
            move |s: &Workspace, j| {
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
                    .child(ui::caption(&a.text, &kit).truncate().grow(1.0));
                if let Some(child) = child {
                    kit.interactive(body)
                        .focusable(true)
                        .role("button")
                        .on_press(move |s: &mut Workspace| crate::live::select_session(s, child))
                } else {
                    body
                }
            },
        )
        .virtual_rows_version((n, r.activity.last().map(|a| (&a.at, &a.text))));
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

fn changes(s: &Workspace, i: usize, k: &Kit) -> El {
    let l = live(s);
    let review = &l.app.sessions[i].swarm.review;
    let mut pane = col().w_full().grow(1.0).min_h(0.0).gap(8.0);
    pane = pane.child(
        row()
            .w_full()
            .center_y()
            .child(eyebrow("COMBINED WORKTREE DIFF", k).grow(1.0))
            .child(
                ui::Button::new("Refresh diff")
                    .variant(ButtonVariant::Outline)
                    .disabled(matches!(review, Review::Loading(_)))
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.review_swarm(i);
                        l.swarm.diff_loaded = false;
                    })
                    .build(k)
                    .h(26.0)
                    .self_center()
                    .key("swarm-review-refresh"),
            ),
    );
    match review {
        Review::Idle => pane.child(ui::caption(
            "Writer changes appear after assignments are prepared.",
            k,
        )),
        Review::Loading(_) => pane.child(ui::skeleton("Comparing worker snapshots", 3, k)),
        Review::Failed(e) => pane.child(ui::notice("Couldn’t compare worktrees", e, k)),
        Review::Loaded(c) => {
            let contributors = c
                .contributors
                .iter()
                .filter(|(_, n)| *n > 0)
                .map(|(slot, n)| format!("#{:02} · {n} files", slot + 1))
                .collect::<Vec<_>>();
            if !contributors.is_empty() {
                pane = pane.child(ui::caption(contributors.join("    /    "), k).wrap());
            }
            for conflict in &c.conflicts {
                pane = pane.child(ui::notice("Excluded from combined diff", conflict, k));
            }
            if c.truncated {
                pane = pane.child(ui::caption(
                    "Showing the first 256 KiB of the combined diff.",
                    k,
                ));
            }
            if c.patch.is_empty() {
                pane.child(ui::empty(
                    "No combined changes",
                    "Open a writer to inspect its worktree.",
                    k,
                ))
            } else {
                pane.child(
                    DiffView::new(
                        |s: &Workspace| &live(s).swarm.diff,
                        |s| &mut live_mut(s).swarm.diff,
                    )
                    .key("swarm-diff")
                    .build(s, k),
                )
            }
        }
    }
}

pub(super) fn sync_diff(l: &mut crate::live::Live) {
    if !l.swarm.diff_loaded
        && l.swarm.tab == Tab::Changes
        && let Some(i) = l.swarm.owner
        && let Review::Loaded(c) = &l.app.sessions[i].swarm.review
    {
        l.swarm.diff = diff::DiffState::new(diff::parse(&c.patch));
        l.swarm.diff_loaded = true;
    }
}
