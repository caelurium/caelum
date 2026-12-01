use super::{ModelTarget, Workspace, board::Group, live, live_mut};
use crate::{context::EditMenu, ui};
use caelum_core::application::{
    presentation::excerpt,
    swarm::{Phase, Run, Turn, WorkerAction, WorkerState},
};
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::rc::Rc;

pub(super) fn view(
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
            _ if group == Group::Running => {
                let live_activity = child
                    .and_then(|c| crate::activity::session_activity(s, c))
                    .map(|a| a.label);
                let preview = child.and_then(|c| l.app.turn_preview(&l.app.sessions[c]).text);
                match (live_activity, preview) {
                    (Some(act), Some(text)) if !text.trim().is_empty() => {
                        format!("{act} · {}", excerpt(&text))
                    }
                    (Some(act), _) => format!("{act} · {}", excerpt(&w.brief)),
                    (None, Some(text)) if !text.trim().is_empty() => text,
                    _ => w.brief.clone(),
                }
            }
            _ if let Some(detail) = w.evidence_detail() => excerpt(detail),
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
            r.setup
                .placement(slot)
                .map_or_else(|| w.title.clone(), |p| format!("{} · {}", p.name, w.title)),
            detail,
            id,
            w.role,
            l.swarm.selection.contains(&slot),
            l.app.swarm_worker_action(i, slot),
        ));
    }
    let list = Rc::new(list);
    let keys = list.clone();
    let rows = list.clone();
    let kit = k.clone();
    let clearance = crate::composer::clearance();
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
        toolbar = toolbar
            .child(
                ui::Button::new(format!("Next model · {}", l.swarm.selection.len()))
                    .variant(ButtonVariant::Outline)
                    .on_press(move |s: &mut Workspace| {
                        crate::models::open_swarm(s, i, ModelTarget::Selected)
                    })
                    .build(k)
                    .key(ModelTarget::Selected.anchor())
                    .h(28.0)
                    .self_center(),
            )
            .child(
                ui::Button::new("Clear")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(|s: &mut Workspace| live_mut(s).swarm.selection.clear())
                    .build(k)
                    .h(26.0)
                    .self_center()
                    .key("swarm-clear-selection"),
            );
    }
    let roster = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            list.len() + 1,
            55.0,
            move |_: &Workspace, j| {
                if j == keys.len() {
                    "swarm-roster-tail".into()
                } else {
                    format!("swarm-row-{}", keys[j].0).into()
                }
            },
            move |s: &Workspace, j| {
                if j == rows.len() {
                    return el().w_full().h(clearance);
                }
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
                                        format!("{} · {model} · {}", role.label(), excerpt(detail))
                                    } else {
                                        excerpt(detail)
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
                    .child(if *group == Group::Running {
                        row()
                            .center_y()
                            .gap(5.0)
                            .px(7.0)
                            .py(3.0)
                            .radius(5.0)
                            .fill(k.alpha(group.ink(k), 0.10))
                            .child(
                                el().size(5.0, 5.0)
                                    .radius(2.5)
                                    .fill(group.ink(k))
                                    .a11y_hidden(),
                            )
                            .child(ui::busy_text(label, k.ty.small_medium, k))
                    } else {
                        text(label)
                            .font(k.ty.small_medium)
                            .color(group.ink(k))
                            .px(7.0)
                            .py(3.0)
                            .radius(5.0)
                            .fill(k.alpha(group.ink(k), 0.10))
                    });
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
                            .children(retry.map(|action| {
                                let label = match action {
                                    WorkerAction::Recover => "Recover evidence",
                                    WorkerAction::Retry => "Retry",
                                    WorkerAction::Wait(reason) => reason,
                                };
                                ui::Button::new(label)
                                    .variant(ButtonVariant::Outline)
                                    .disabled(matches!(action, WorkerAction::Wait(_)))
                                    .on_press(move |s: &mut Workspace| {
                                        let l = live_mut(s);
                                        l.swarm.worker_notice = (!l
                                            .app
                                            .retry_swarm_worker(i, slot))
                                        .then(|| {
                                            let reason = match l.app.swarm_worker_action(i, slot) {
                                                Some(WorkerAction::Wait(reason)) => reason,
                                                _ => {
                                                    "Worker state changed; check its current status"
                                                }
                                            };
                                            format!("Worker #{}: {reason}", slot + 1)
                                        });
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
                                        super::inspect::open(s, i, slot);
                                    }),
                            ),
                    )
                    .child(ui::divider(k))
            },
        )
        .virtual_rows_version((compact, clearance.round() as u32, list.as_ref()));
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(toolbar)
        .children(
            l.swarm
                .worker_notice
                .as_ref()
                .map(|line| ui::caption(line, k)),
        )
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
