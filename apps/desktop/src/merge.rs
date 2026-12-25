//! Review readiness, expandable checks and a joined merge action.
use crate::{
    Workspace,
    live::{live, live_mut},
    select::Select,
    ui,
};
use caelum_core::application::{
    Task,
    presentation::{Check, CheckSummary, MergeReadiness, Outcome, now},
};
use caelum_protocol::{GitHubMergeMethod, GitHubPullRequestDetails};
use rune::{El, col, row, text};
use rune_kit::{ButtonVariant, Kit, SelectAppearance, glyphs};

pub fn view(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    details: &GitHubPullRequestDetails,
    layers: &mut Vec<El>,
    stacked: bool,
) -> El {
    let l = live(s);
    let ready = MergeReadiness::new(details);
    let show_actions = details.state == "OPEN" && !details.pull_request.is_draft;
    let decision = match details.pull_request.review_decision.as_deref() {
        Some("APPROVED") => Some(("Approved", Outcome::Success)),
        Some("CHANGES_REQUESTED") => Some(("Changes requested", Outcome::Failure)),
        Some("REVIEW_REQUIRED") => Some(("Review required", Outcome::Interrupted)),
        _ => None,
    };
    let mut body = col().key("review-merge-box").w_full().gap(10.);
    if show_actions || ready.behind || decision.is_some() {
        let status = row()
            .center_y()
            .flex_wrap()
            .gap(12.)
            .children(show_actions.then(|| {
                let ink = match ready.outcome {
                    Outcome::Success => k.c.success.fg,
                    Outcome::Failure => k.c.danger.fg,
                    Outcome::Interrupted => k.c.warning.fg,
                    _ => k.c.icon_muted,
                };
                row()
                    .key("review-branch")
                    .center_y()
                    .gap(7.)
                    .help(ready.detail)
                    .description(ready.detail)
                    .child(rune::el().size(6., 6.).radius(3.).fill(ink).a11y_hidden())
                    .child(text(ready.title).font(k.ty.ui_medium).color(k.c.text_base))
            }))
            .children(decision.map(|(title, outcome)| {
                row()
                    .key("review-approval")
                    .center_y()
                    .gap(4.)
                    .child(ui::outcome(outcome, k))
                    .child(ui::caption(title, k))
            }))
            .children(ready.behind.then(|| {
                let task = Task::UpdateBranch {
                    project: project.into(),
                    url: url.into(),
                    head: details.head_ref_oid.clone(),
                };
                let busy = l.app.services.busy(&task);
                ui::Button::new(if busy { "Updating…" } else { "Update branch" })
                    .disabled(busy)
                    .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
                    .build(k)
                    .h(28.)
                    .key("update-review-branch")
            }));
        let bar = if stacked {
            col().gap(12.).child(status.w_full().justify_between())
        } else {
            row().center_y().gap(16.).child(status.min_w(0.).grow(1.))
        };
        body = body.child(bar.w_full().children(
            show_actions.then(|| controls(s, k, project, url, details, layers, ready.can_merge)),
        ));
        if let Some(request) = &details.auto_merge_request {
            let method = match request.merge_method {
                GitHubMergeMethod::Merge => "merge commit",
                GitHubMergeMethod::Squash => "squash",
                GitHubMergeMethod::Rebase => "rebase",
            };
            body = body.child(
                ui::caption(format!("Auto-merge enabled · {method}"), k).key("auto-merge-status"),
            );
        }
        body = body.child(ui::divider(k));
    }
    body.child(checks(s, k, project, url, details))
}

fn checks(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    details: &GitHubPullRequestDetails,
) -> El {
    let l = live(s);
    let owner = (project.to_owned(), url.to_owned());
    let open = l.panels.expanded_checks.contains(&owner);
    let summary = CheckSummary::new(details.status_check_rollup.as_deref());
    let mut body = col().key("review-check-summary").w_full().gap(4.);
    let Some(list) = details
        .status_check_rollup
        .as_ref()
        .filter(|list| !list.is_empty())
    else {
        return body.child(
            row()
                .center_y()
                .gap(6.)
                .help(summary.detail)
                .child(ui::outcome(summary.outcome, k))
                .child(ui::caption(summary.title, k)),
        );
    };
    let summary_row = row()
        .w_full()
        .min_h(28.)
        .center_y()
        .gap(8.)
        .radius(5.)
        .child(ui::outcome(summary.outcome, k))
        .child(
            text(summary.title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        )
        .child(ui::caption(&summary.detail, k).grow(1.).min_w(0.))
        .child(ui::disclosure(open, k));
    body = body.child(
        ui::inline_action(
            col().w_full().radius(5.).child(summary_row).children(
                summary.first_failure.filter(|_| !open).map(|name| {
                    ui::caption(name, k)
                        .pl(22.)
                        .pb(4.)
                        .color(k.c.text_base)
                        .max_lines(2)
                        .wrap_anywhere()
                        .help_when_truncated(name)
                }),
            ),
            k,
        )
        .key("review-checks-toggle")
        .label(format!("{}: {}", summary.title, summary.detail))
        .description(summary.first_failure.unwrap_or_default())
        .expanded(open)
        .focus_ring(1.5, -1.5, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            let expanded = &mut live_mut(s).panels.expanded_checks;
            if !expanded.remove(&owner) {
                expanded.insert(owner.clone());
            }
        }),
    );
    if !open {
        return body;
    }
    body.child(check_list(
        s,
        k,
        list,
        Some((project, url, &details.head_ref_oid)),
    ))
}

/// Summary links to individual jobs; Checks and full Review also offer failure actions.
pub(crate) fn check_list(
    s: &Workspace,
    k: &Kit,
    list: &[caelum_protocol::GitHubStatusCheck],
    actions: Option<(&str, &str, &str)>,
) -> El {
    let timestamp = now();
    let mut reported: Vec<_> = list.iter().map(|c| Check::new(c, timestamp)).collect();
    reported.sort_by_key(|c| match c.outcome {
        Outcome::Failure => 0,
        Outcome::Running => 1,
        Outcome::Interrupted => 2,
        Outcome::Unknown => 3,
        Outcome::Neutral => 4,
        Outcome::Success => 5,
    });
    let mut list = col().w_full();
    for (i, check) in reported.into_iter().enumerate() {
        if i > 0 {
            list = list.child(ui::divider(k));
        }
        list = list.child(check_row(&check, i, k));
        if check.outcome == Outcome::Failure
            && let Some((project, url, head)) = actions
        {
            list = list.child(failure(s, k, project, url, head, &check, i));
        }
    }
    list
}

fn check_row(check: &Check<'_>, i: usize, k: &Kit) -> El {
    let status = ui::check_status(check);
    let timing = (check.timing != "—").then_some(check.timing.as_str());
    let line = row()
        .w_full()
        .radius(5.)
        .gap(8.)
        .py(7.)
        .center_y()
        .child(ui::outcome(check.outcome, k))
        .child(
            text(check.name)
                .font(k.ty.small_medium)
                .color(k.c.text_base)
                .min_w(0.)
                .grow(1.)
                .wrap_anywhere()
                .max_lines(2)
                .help_when_truncated(check.name)
                .key(format!("check-name-{i}")),
        )
        .children(timing.map(|time| ui::metadata(time, k)))
        .child(ui::caption(status, k).help(check.label))
        .key(format!("check-{i}"))
        .label(check.name)
        .description(timing.map_or_else(|| status.to_owned(), |time| format!("{status} · {time}")));
    let Some(link) = check.url.map(str::to_owned) else {
        return line;
    };
    ui::inline_action(
        line.child(
            rune::icon(&ui::EXTERNAL, 12.)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base),
        ),
        k,
    )
    .role("link")
    .focus_ring(1., -1., k.c.border_focus)
    .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| {
        let _ = tx.open_url(&link);
    })
}

fn failure(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    head: &str,
    check: &Check<'_>,
    i: usize,
) -> El {
    let l = live(s);
    let existing_child = l.app.ci_fix_child_session(url, head, check.name);
    let loaded_logs = l
        .app
        .services
        .reviews
        .get(&(project.into(), url.into()))
        .and_then(|r| r.check_logs.get(check.name));
    let log_task = check
        .url
        .filter(|u| caelum_core::github::parse_actions_run(u).is_some())
        .map(|details_url| Task::CheckLogs {
            project: project.into(),
            url: url.into(),
            head: head.into(),
            check_name: check.name.into(),
            details_url: details_url.into(),
        });
    let loading_logs = log_task
        .as_ref()
        .is_some_and(|task| l.app.services.busy(task));
    let fix_action = if let Some(child_index) = existing_child {
        let child = &l.app.sessions[child_index];
        let status_label = if l.app.needs_input(child) {
            "Fix · Needs input"
        } else if child.working() {
            "Fix · Working"
        } else {
            "Open fix session"
        };
        ui::Button::new(status_label)
            .variant(ButtonVariant::Neutral)
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                l.app.select(child_index);
                l.sync_editors();
                l.panels.screen = crate::panels::Screen::Conversation;
                l.panels.set_overlay(None);
            })
            .build(k)
            .h(24.0)
            .px(8.0)
            .key(format!("check-open-fix-{i}"))
    } else {
        let pending_worktree = l.app.ci_fix_pending(url, check.name);
        let pr_project = project.to_owned();
        let pr_url = url.to_owned();
        let name = check.name.to_owned();
        let details_link = check.url.map(str::to_owned);
        ui::Button::new(if pending_worktree {
            "Preparing worktree…"
        } else {
            "Fix in child session"
        })
        .variant(ButtonVariant::Neutral)
        .disabled(pending_worktree)
        .on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            if l.app
                .fix_failing_check(
                    pr_project.clone(),
                    pr_url.clone(),
                    name.clone(),
                    details_link.clone(),
                )
                .is_some()
            {
                l.sync_editors();
                l.panels.screen = crate::panels::Screen::Conversation;
                l.panels.set_overlay(None);
            }
        })
        .build(k)
        .h(24.0)
        .px(8.0)
        .key(format!("check-fix-{i}"))
    };
    let log_action = log_task.map(|task| {
        ui::Button::new(if loading_logs {
            "Loading…"
        } else if loaded_logs.is_some() {
            "Refresh logs"
        } else {
            "Logs"
        })
        .variant(ButtonVariant::GhostMuted)
        .disabled(loading_logs)
        .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
        .build(k)
        .h(24.0)
        .px(8.0)
        .key(format!("check-logs-{i}"))
    });
    let mut item = col().w_full().child(
        row()
            .pl(22.)
            .pb(8.)
            .gap(6.)
            .flex_wrap()
            .center_y()
            .child(fix_action)
            .children(log_action),
    );
    if let Some(logs) = loaded_logs {
        let copy_logs = logs.excerpt.clone();
        item = item.child(
            col()
                .w_full()
                .px(12.0)
                .pb(8.0)
                .gap(4.0)
                .key(format!("check-log-preview-{i}"))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(
                            ui::caption(
                                if logs.truncated {
                                    "Failure log (tail)"
                                } else {
                                    "Failure log"
                                },
                                k,
                            )
                            .grow(1.0),
                        )
                        .child({
                            let key = format!("copy-check-logs-{i}");
                            let feedback = key.clone();
                            let copied = s.copy_feedback.is_active(&key, s.clock);
                            ui::Button::new(if copied { "Copied" } else { "Copy logs" })
                                .variant(ButtonVariant::GhostMuted)
                                .on_press_tx(move |s: &mut Workspace, tx| {
                                    crate::copy_feedback::text(
                                        s,
                                        tx,
                                        feedback.clone(),
                                        copy_logs.clone(),
                                    );
                                })
                                .build(k)
                                .key(key)
                                .h(22.0)
                                .px(6.0)
                        }),
                )
                .child(
                    col()
                        .w_full()
                        .max_h(180.0)
                        .padding(8.0)
                        .radius(6.0)
                        .fill(k.c.layer_02)
                        .scroll(rune::ScrollSpec { stick_bottom: true })
                        .child(
                            text(&logs.excerpt)
                                .font(k.ty.mono)
                                .color(k.c.text_base)
                                .selectable(true)
                                .wrap_anywhere(),
                        ),
                ),
        );
    }
    item
}

fn controls(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    details: &GitHubPullRequestDetails,
    layers: &mut Vec<El>,
    ready: bool,
) -> El {
    let l = live(s);
    let methods = [
        ("Squash and merge", GitHubMergeMethod::Squash),
        ("Create merge commit", GitHubMergeMethod::Merge),
        ("Rebase and merge", GitHubMergeMethod::Rebase),
    ];
    let (name, method) = methods[l.panels.merge_method];
    let task = Task::Merge {
        project: project.into(),
        url: url.into(),
        head: details.head_ref_oid.clone(),
        method,
    };
    let busy = l.app.services.busy(&task);
    let mut merge_kit = k.clone();
    merge_kit.c.icon_muted = if ready { k.c.submit_fg } else { k.c.icon_base };
    let selector_fill = if l.panels.merge_menu {
        k.alpha(merge_kit.c.icon_muted, 0.12)
    } else {
        rune::Color::TRANSPARENT
    };
    let names: Vec<_> = methods.iter().map(|m| m.0).collect();
    let selector = Select::new("merge-method", &names)
        .current(Some(name))
        .display("")
        .label("Merge method")
        .appearance(SelectAppearance::Field)
        .width(34.0)
        .indicator(&glyphs::CHEVRON_DOWN)
        .disabled(busy)
        .open(l.panels.merge_menu)
        .on_toggle(|s: &mut Workspace| live_mut(s).panels.merge_menu = !live(s).panels.merge_menu)
        .on_close(|s: &mut Workspace| live_mut(s).panels.merge_menu = false)
        .on_choose(move |s: &mut Workspace, value, _| {
            let p = &mut live_mut(s).panels;
            p.merge_method = methods.iter().position(|m| m.0 == value).unwrap_or(0);
            p.merge_menu = false;
        })
        .build(&merge_kit, layers)
        .h(34.0)
        .radius(0.0)
        .fill(selector_fill)
        .border(0.0, rune::Color::TRANSPARENT);
    let auto_merge = Task::SetAutoMerge {
        project: project.into(),
        url: url.into(),
        head: details.head_ref_oid.clone(),
        method: details.auto_merge_request.is_none().then_some(method),
    };
    let auto_label = if details.auto_merge_request.is_some() {
        "Disable auto-merge"
    } else {
        "Enable auto-merge"
    };
    let merge_action = ui::Button::new(if busy { "Working…" } else { name })
        .variant(if ready {
            ButtonVariant::Contrast
        } else {
            ButtonVariant::Neutral
        })
        .disabled(busy || !ready)
        .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
        .build(k)
        .key("merge-pull-request")
        .h(34.0)
        .radius(0.0)
        .border(0.0, rune::Color::TRANSPARENT);
    let split = row()
        .key("merge-controls")
        .h(34.0)
        .radius(k.radius.md)
        .clip_rounded(k.radius.md)
        .fill(if ready {
            k.c.bg_accent
        } else {
            ui::tonal_fill(k)
        })
        .child(merge_action)
        .child(rune::el().w(1.0).h_full().fill(if ready {
            k.alpha(k.c.submit_fg, 0.25)
        } else {
            k.c.border_base
        }))
        .child(selector);
    row().flex_wrap().gap(8.0).center_y().child(split).child(
        ui::Button::new(auto_label)
            .variant(ButtonVariant::GhostMuted)
            .disabled(busy)
            .on_press(move |s: &mut Workspace| live_mut(s).app.task(auto_merge.clone()))
            .build(k)
            .key("set-auto-merge")
            .label(auto_label)
            .help("Auto-merge uses the selected merge method once GitHub's requirements are met.")
            .h(34.0),
    )
}
