use super::{ActionTone, Tab, Workspace, action_button, eyebrow, live, live_mut};
use crate::ui;
use caelum_core::application::swarm::Review;
use rune::{El, col, row};
use rune_kit::{
    ButtonVariant, Kit,
    diff::{self, DiffView},
};

pub(super) fn changes(s: &Workspace, i: usize, k: &Kit) -> El {
    let l = live(s);
    let review = &l.app.sessions[i].swarm.review;
    let mut pane = col().w_full().grow(1.0).min_h(0.0).gap(8.0);
    pane = pane.child(
        row()
            .w_full()
            .center_y()
            .child(eyebrow("WRITER CHANGES", k).grow(1.0))
            .child(
                action_button(
                    "Refresh",
                    Some(&ui::REFRESH),
                    ActionTone::Neutral,
                    review.loading(),
                    k,
                )
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    l.app.review_swarm(i);
                    l.swarm.diff_loaded = false;
                })
                .help("Refresh combined diff")
                .key("swarm-review-refresh"),
            ),
    );
    match review {
        Review::Idle => pane.child(ui::caption(
            "Writer changes appear after assignments are prepared.",
            k,
        )),
        Review::Loading(_) | Review::Gathering(_) => {
            pane.child(ui::skeleton("Comparing worker snapshots", 3, k))
        }
        Review::Failed(e) => pane.child(ui::notice("Couldn’t compare worktrees", e, k)),
        Review::Loaded(c) => {
            if c.runners.len() > 1 {
                let mut choices = row().flex_wrap().gap(4.);
                for (owner, label) in
                    std::iter::once((None, "All runners".into())).chain(c.runners.iter().map(|r| {
                        (
                            Some(r.project.clone()),
                            format!(
                                "{} · {}",
                                r.name,
                                r.slots
                                    .iter()
                                    .map(|n| format!("#{:02}", n + 1))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        )
                    }))
                {
                    let selected = owner == l.swarm.review_runner;
                    choices = choices.child(
                        ui::Button::new(label)
                            .variant(if selected {
                                ButtonVariant::Contrast
                            } else {
                                ButtonVariant::GhostMuted
                            })
                            .on_press(move |s: &mut Workspace| {
                                let l = live_mut(s);
                                l.swarm.review_runner = owner.clone();
                                l.swarm.diff_loaded = false;
                                sync_diff(l);
                            })
                            .build(k),
                    );
                }
                pane = pane.child(choices);
            }
            let contributors = c
                .contributors
                .iter()
                .filter(|(_, n)| *n > 0)
                .map(|(slot, n)| {
                    let host = l.app.sessions[i]
                        .swarm
                        .run
                        .as_ref()
                        .and_then(|r| r.setup.placement(*slot))
                        .map_or("", |r| r.name.as_str());
                    format!("{host} #{:02} · {n} files", slot + 1)
                })
                .collect::<Vec<_>>();
            if !contributors.is_empty() {
                pane = pane.child(ui::caption(contributors.join("    /    "), k).wrap());
            }
            for conflict in &c.conflicts {
                pane = pane.child(ui::notice("Review needs attention", conflict, k));
            }
            if c.truncated {
                pane = pane.child(ui::caption(
                    "Showing the first 256 KiB of the combined diff.",
                    k,
                ));
            }
            if selected_patch(c, l.swarm.review_runner.as_deref()).is_empty() {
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
        l.swarm.diff = diff::DiffState::new(diff::parse(selected_patch(
            c,
            l.swarm.review_runner.as_deref(),
        )));
        l.swarm.diff_loaded = true;
    }
}

fn selected_patch<'a>(
    changes: &'a caelum_core::application::swarm::Changes,
    project: Option<&str>,
) -> &'a str {
    project
        .and_then(|p| changes.runners.iter().find(|r| r.project == p))
        .map_or(&changes.patch, |r| &r.patch)
}
