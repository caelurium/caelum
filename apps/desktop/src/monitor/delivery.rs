use super::{Live, MonitorPreferences, Workspace, detail, group, section, value};
use crate::{checkouts, panels, ui};
use caelum_core::application::{
    MonitorKind,
    presentation::{Check, CheckSummary, MergeReadiness, Outcome, now},
};
use caelum_protocol::GitHubPullRequest;
use rune::{El, row};
use rune_kit::Kit;

fn pull_request<'a>(l: &'a Live, project: &str) -> Option<&'a GitHubPullRequest> {
    let branch = checkouts::branch_label(&l.app, project)?;
    l.app.services.branch_pull_request(project, branch)
}

pub(crate) fn delivery_review(l: &Live) -> Option<(&str, &str)> {
    let prefs = &l.app.preferences.monitor;
    if !prefs.visible
        || prefs.selected != MonitorKind::Delivery
        || l.app.window_background
        || prefs.hidden_sections.contains("Checks")
    {
        return None;
    }
    let project = checkouts::displayed_project(l)?;
    let pr = pull_request(l, project)?;
    Some((project, &pr.url))
}

pub(super) fn view(l: &Live, k: &Kit, prefs: &MonitorPreferences) -> El {
    let Some(project) = checkouts::displayed_project(l) else {
        return value("No checkout selected", k);
    };
    let services = &l.app.services;
    let git = services.checkouts.get(project).and_then(|c| c.git.as_ref());
    let branch = checkouts::branch_label(&l.app, project).unwrap_or("No branch");
    let linked = pull_request(l, project);
    let changes = git.map_or_else(
        || "Git status unavailable".into(),
        |g| match g.changes.len() {
            0 => "Clean working tree".into(),
            1 => "1 changed file".into(),
            n => format!("{n} changed files"),
        },
    );
    let summary = if l.window_width.get() >= 1000. {
        rune::col().gap(4.).max_w(220.)
    } else {
        group()
    };
    let summary = ui::inline_action(
        summary
            .child(value(branch, k).help_when_truncated(branch))
            .child(detail(changes, k).group_color(k.c.text_base))
            .children(
                linked
                    .filter(|pr| {
                        !pr.base_ref_name.is_empty()
                            && !prefs.hidden_sections.contains("Pull request")
                    })
                    .map(|pr| detail(format!("Base · {}", pr.base_ref_name), k)),
            ),
        k,
    )
    .key("monitor-changes")
    .label("View changes")
    .on_press(|s: &mut Workspace| panels::show(s, panels::Screen::Changes));
    let mut dock = row().gap(16.).items_center().child(summary);
    if let Some(git) = git.filter(|g| !g.changes.is_empty()) {
        dock = dock.children(section(prefs, "Files", || {
            let mut files = group();
            for (i, file) in git.changes.iter().take(3).enumerate() {
                let path = file.path.clone();
                let project = project.to_owned();
                let (code, ink) =
                    panels::status_badge(&file.index_status, &file.worktree_status, k);
                let stage = match (file.index_status.trim(), file.worktree_status.trim()) {
                    ("?", "?") => "Untracked",
                    ("U", _) | (_, "U") | ("A", "A") | ("D", "D") => "Conflict",
                    ("", _) => "Unstaged",
                    (_, "") => "Staged",
                    _ => "Partial",
                };
                let (dir, name) = path.rsplit_once('/').unwrap_or(("", &path));
                let wide = l.window_width.get() >= 1050.;
                let name_el = if wide {
                    value(name, k).min_w(0.)
                } else {
                    value(name, k).min_w(0.).grow(1.)
                };
                files =
                    files.child(
                        ui::inline_action(
                            row()
                                .w_full()
                                .gap(6.)
                                .items_center()
                                .child(ui::metadata(code, k).w(15.).color(ink))
                                .child(name_el)
                                .children(wide.then(|| {
                                    detail(dir, k).w(0.).grow(1.).group_color(k.c.text_base)
                                }))
                                .children(wide.then(|| detail(stage, k))),
                            k,
                        )
                        .help(format!("{path} · {stage}"))
                        .label(format!("Open diff for {path}"))
                        .key(format!("monitor-file-{i}"))
                        .on_press(move |s: &mut Workspace| {
                            panels::show(s, panels::Screen::Changes);
                            panels::select_change(s, project.clone(), path.clone());
                        }),
                    );
            }
            files
        }));
    }
    let Some(pr) = linked else {
        return dock.children(section(prefs, "Pull request", || {
            group().child(detail("No linked pull request", k))
        }));
    };
    let key = (project.to_owned(), pr.url.clone());
    let details = services.reviews.get(&key).and_then(|r| r.details());
    dock.children(section(prefs, "Pull request", || {
        let (state, ink) = if pr.is_draft {
            ("Draft", k.c.text_muted)
        } else {
            match pr.review_decision.as_deref() {
                Some("APPROVED") => ("Approved", k.c.success.fg),
                Some("CHANGES_REQUESTED") => ("Changes requested", k.c.warning.fg),
                Some("REVIEW_REQUIRED") => ("Review required", k.c.text_muted),
                _ => ("Open", k.c.text_muted),
            }
        };
        let title = format!("#{} {}", pr.number, pr.title);
        ui::inline_action(
            group()
                .grow(1.25)
                .child(value(&title, k).help_when_truncated(&title))
                .child(
                    row()
                        .gap(8.)
                        .items_center()
                        .child(detail(state, k).color(ink))
                        .children(
                            details
                                .filter(|d| {
                                    !d.head_ref_oid.is_empty() && l.window_width.get() >= 1000.
                                })
                                .map(|d| {
                                    ui::metadata(
                                        format!(
                                            "· {}",
                                            d.head_ref_oid.chars().take(7).collect::<String>()
                                        ),
                                        k,
                                    )
                                    .help(format!("PR head · {}", d.head_ref_oid))
                                }),
                        ),
                )
                .children(details.map(|d| {
                    row()
                        .gap(6.)
                        .items_center()
                        .child(detail(
                            match d.changed_files {
                                1 => "1 file".into(),
                                n => format!("{n} files"),
                            },
                            k,
                        ))
                        .child(ui::metadata(format!("+{}", d.additions), k).color(k.c.success.fg))
                        .child(ui::metadata(format!("−{}", d.deletions), k).color(k.c.danger.fg))
                        .children(
                            d.author
                                .as_ref()
                                .filter(|_| l.window_width.get() >= 1050.)
                                .map(|author| {
                                    let handle = format!("@{}", author.login);
                                    detail(&handle, k).help_when_truncated(handle)
                                }),
                        )
                })),
            k,
        )
        .key("monitor-pr")
        .label(title)
        .on_press(move |s: &mut Workspace| panels::open_review(s, key.0.clone(), key.1.clone()))
    }))
    .children(section(prefs, "Checks", || {
        let Some(details) = details else {
            return group().child(detail("Checks unavailable", k));
        };
        let summary = CheckSummary::new(details.status_check_rollup.as_deref());
        let readiness = MergeReadiness::new(details);
        let ink = check_color(summary.outcome, k);
        let at = now();
        let mut checks: Vec<_> = details
            .status_check_rollup
            .iter()
            .flatten()
            .map(|c| Check::new(c, at))
            .collect();
        checks.sort_by_key(|c| match c.outcome {
            Outcome::Failure => 0,
            Outcome::Running => 1,
            Outcome::Interrupted => 2,
            _ => 3,
        });
        let wide = l.window_width.get() >= 1150. && !checks.is_empty();
        let mut status = group()
            .max_w(240.)
            .child(
                row()
                    .items_center()
                    .gap(6.)
                    .child(ui::status_dot(ink))
                    .child(value(summary.title, k))
                    .children(
                        details
                            .status_check_rollup
                            .as_ref()
                            .filter(|checks| !checks.is_empty())
                            .map(|checks| {
                                ui::metadata(format!("{}/{}", summary.finished, checks.len()), k)
                                    .help("Checks with a final result")
                            }),
                    ),
            )
            .child(detail(&summary.detail, k).help_when_truncated(summary.detail));
        if !wide
            && let Some(check) = checks
                .first()
                .filter(|c| matches!(c.outcome, Outcome::Failure | Outcome::Running))
        {
            return status.child(check_line(check, k));
        }
        if !pr.is_draft {
            let ink = match readiness.outcome {
                Outcome::Failure | Outcome::Interrupted => k.c.warning.fg,
                _ => k.c.text_muted,
            };
            status = status.child(detail(readiness.title, k).color(ink).help(readiness.detail));
        }
        if !wide {
            return status;
        }
        let mut list = group();
        for check in checks.iter().take(3) {
            list = list.child(check_line(check, k));
        }
        row()
            .w(0.)
            .grow(1.9)
            .gap(16.)
            .items_center()
            .child(status)
            .child(list)
    }))
}

fn check_color(outcome: Outcome, k: &Kit) -> rune::Color {
    match outcome {
        Outcome::Success => k.c.success.fg,
        Outcome::Failure => k.c.danger.fg,
        Outcome::Running => k.c.warning.fg,
        _ => k.c.icon_muted,
    }
}

fn check_line(check: &Check<'_>, k: &Kit) -> El {
    let ink = check_color(check.outcome, k);
    row()
        .w_full()
        .gap(6.)
        .items_center()
        .child(ui::status_dot(ink))
        .child(detail(check.name, k).w(0.).grow(1.))
        .children((check.timing != "—").then(|| ui::metadata(&check.timing, k)))
        .help(format!("{} · {}", check.name, check.label))
}
