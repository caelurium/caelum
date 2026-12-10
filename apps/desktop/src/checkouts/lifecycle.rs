//! Badges, captured prune previews and cleanup reports for managed worktrees.
use caelum_core::application::Workspace as Application;
use caelum_protocol::{
    WorktreeLifecycle, WorktreeLifecycleFlag, WorktreeLifecycleSnapshot, WorktreePruneReport,
};
use rune::{El, TextStyle, Tx, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    ui,
};

pub struct PrunePreview {
    pub project: String,
    pub targets: Vec<WorktreeLifecycle>,
    pub skipped: Vec<WorktreeLifecycle>,
}

impl PrunePreview {
    pub fn capture(project: &str, snapshot: &WorktreeLifecycleSnapshot) -> Option<Self> {
        let mut targets = Vec::new();
        let mut skipped = Vec::new();
        for worktree in &snapshot.worktrees {
            if worktree.eligible() {
                targets.push(worktree.clone());
            } else {
                skipped.push(worktree.clone());
            }
        }
        (!targets.is_empty()).then(|| Self {
            project: project.into(),
            targets,
            skipped,
        })
    }
}

pub(crate) fn poll(live: &mut Live, now: u64, tx: &mut Tx) -> bool {
    let (changed, deadline) = live.app.poll_worktree_cleanup(now);
    if changed {
        live.schedule();
    }
    if let Some(deadline) = deadline {
        tx.wake_after(std::time::Duration::from_millis(
            deadline.saturating_sub(now).max(1),
        ));
    }
    changed
}

pub(crate) fn refresh(app: &mut Application, project: &str) {
    app.refresh_worktree_lifecycle(project);
}

pub(crate) fn capture(s: &mut Workspace, project: &str) -> bool {
    let l = live_mut(s);
    let Some(snapshot) = l.app.worktree_lifecycle(project) else {
        return false;
    };
    let Some(preview) = PrunePreview::capture(project, snapshot) else {
        return false;
    };
    l.app.dismiss_worktree_prune_report(project);
    l.checkouts.prune = Some(preview);
    true
}

pub(crate) fn cancel(s: &mut Workspace) {
    live_mut(s).checkouts.prune = None;
}

pub(crate) fn confirm(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(preview) = l.checkouts.prune.take() else {
        return;
    };
    l.app
        .prune_merged_worktrees(&preview.project, preview.targets);
}

pub(crate) fn lifecycle<'a>(
    app: &'a Application,
    project: &str,
    path: &str,
) -> Option<&'a WorktreeLifecycle> {
    app.worktree_lifecycle(project)?
        .worktrees
        .iter()
        .find(|worktree| worktree.path == path)
}

pub(crate) fn badge_flags(worktree: &WorktreeLifecycle) -> Vec<WorktreeLifecycleFlag> {
    [
        WorktreeLifecycleFlag::Merged,
        WorktreeLifecycleFlag::Closed,
        WorktreeLifecycleFlag::CleanIdle,
    ]
    .into_iter()
    .filter(|flag| worktree.flags.contains(flag))
    .collect()
}

pub(crate) fn badge_label(flag: WorktreeLifecycleFlag) -> &'static str {
    match flag {
        WorktreeLifecycleFlag::Merged => "Merged",
        WorktreeLifecycleFlag::Closed => "Closed",
        WorktreeLifecycleFlag::CleanIdle => "Stale",
        WorktreeLifecycleFlag::Dirty => "Dirty",
        WorktreeLifecycleFlag::Ignored => "Ignored files",
        WorktreeLifecycleFlag::Unpushed => "Unpushed",
        WorktreeLifecycleFlag::Running => "Running",
        WorktreeLifecycleFlag::Queued => "Queued",
        WorktreeLifecycleFlag::Runner => "Command",
        WorktreeLifecycleFlag::Locked => "Locked",
        WorktreeLifecycleFlag::Unavailable => "Unavailable",
    }
}

fn tone(flag: WorktreeLifecycleFlag, k: &Kit) -> rune::Color {
    match flag {
        WorktreeLifecycleFlag::Merged => crate::theme::merged_pull_request(k),
        WorktreeLifecycleFlag::Closed
        | WorktreeLifecycleFlag::Ignored
        | WorktreeLifecycleFlag::Locked => k.c.text_muted,
        WorktreeLifecycleFlag::CleanIdle
        | WorktreeLifecycleFlag::Unpushed
        | WorktreeLifecycleFlag::Running
        | WorktreeLifecycleFlag::Queued
        | WorktreeLifecycleFlag::Runner => k.c.warning.fg,
        WorktreeLifecycleFlag::Dirty | WorktreeLifecycleFlag::Unavailable => k.c.danger.fg,
    }
}

pub(crate) fn badges(worktree: &WorktreeLifecycle, key: &str, compact: bool, k: &Kit) -> El {
    let flags = if compact {
        badge_flags(worktree).into_iter().take(1).collect()
    } else {
        worktree.flags.clone()
    };
    let mut badges = row().gap(3.0).center_y();
    for flag in flags {
        let ink = tone(flag, k);
        badges = badges.child(
            text(badge_label(flag))
                .font(TextStyle::new(9.5, 600.0).lh(12.0))
                .color(ink)
                .px(5.0)
                .py(1.0)
                .radius(8.0)
                .fill(k.alpha(ink, 0.10))
                .border(1.0, k.alpha(ink, 0.24))
                .help(flag_help(worktree, flag))
                .key(format!("{key}-{}", badge_label(flag).to_lowercase())),
        );
    }
    badges
}

fn flag_help(worktree: &WorktreeLifecycle, flag: WorktreeLifecycleFlag) -> String {
    match flag {
        WorktreeLifecycleFlag::Merged => match worktree.pr_number {
            Some(number) => format!("Pull request #{number} was merged."),
            None => "The pull request was merged.".into(),
        },
        WorktreeLifecycleFlag::Closed => match worktree.pr_number {
            Some(number) => format!("Pull request #{number} was closed without merging."),
            None => "The pull request was closed without merging.".into(),
        },
        WorktreeLifecycleFlag::CleanIdle => {
            "Clean, with no recent session activity beyond the stale threshold.".into()
        }
        WorktreeLifecycleFlag::Dirty => "The checkout has uncommitted changes.".into(),
        WorktreeLifecycleFlag::Ignored => {
            "Contains gitignored files (such as build artifacts).".into()
        }
        WorktreeLifecycleFlag::Unpushed => "The branch has commits that are not pushed.".into(),
        WorktreeLifecycleFlag::Running => "An agent turn is currently running.".into(),
        WorktreeLifecycleFlag::Queued => "Queued work is waiting for an agent turn.".into(),
        WorktreeLifecycleFlag::Runner => "A checkout command is running.".into(),
        WorktreeLifecycleFlag::Locked => "Git has locked this worktree.".into(),
        WorktreeLifecycleFlag::Unavailable => "The checkout directory is missing.".into(),
    }
}

pub(crate) fn branch(worktree: &WorktreeLifecycle) -> &str {
    worktree.branch.as_deref().unwrap_or("Detached HEAD")
}

pub(crate) fn note(worktree: &WorktreeLifecycle, idle_days: u32) -> Option<String> {
    let merged = worktree.flags.contains(&WorktreeLifecycleFlag::Merged);
    let closed = worktree.flags.contains(&WorktreeLifecycleFlag::Closed);
    let stale = worktree.flags.contains(&WorktreeLifecycleFlag::CleanIdle);
    let mut parts = Vec::new();
    if merged || closed {
        let state = if merged { "Merged" } else { "Closed" };
        parts.push(match worktree.pr_number {
            Some(number) => format!("{state} PR #{number}"),
            None => state.into(),
        });
    }
    if stale {
        parts.push(format!("Idle for {idle_days}+ days"));
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Dirty) {
        parts.push("Uncommitted changes".into());
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Unpushed) {
        parts.push("Unpushed commits".into());
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Running) {
        parts.push("Agent running".into());
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Queued) {
        parts.push("Queued work".into());
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Runner) {
        parts.push("Checkout command running".into());
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub(crate) fn detail(worktree: &WorktreeLifecycle, idle_days: u32, status: &str) -> String {
    match note(worktree, idle_days) {
        Some(note) => format!("{} · {status} · {note}", branch(worktree)),
        None => format!("{} · {status}", branch(worktree)),
    }
}

pub(crate) fn skip_reason(worktree: &WorktreeLifecycle, idle_days: u32) -> Option<String> {
    if worktree.eligible() {
        return None;
    }
    let mut reasons = Vec::new();
    if worktree.flags.contains(&WorktreeLifecycleFlag::Unavailable) {
        reasons.push("The checkout is unavailable.");
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Locked) {
        reasons.push("The worktree is locked.");
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Running) {
        reasons.push("An agent turn is running.");
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Queued) {
        reasons.push("Queued work is waiting for an agent turn.");
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Runner) {
        reasons.push("A checkout command is running.");
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Dirty) {
        reasons.push("It has uncommitted changes.");
    }
    if worktree.flags.contains(&WorktreeLifecycleFlag::Unpushed) {
        reasons.push("It has unpushed commits.");
    }
    if reasons.is_empty() {
        return Some(if worktree.flags.contains(&WorktreeLifecycleFlag::Closed) {
            "Kept: the pull request was closed without merging.".into()
        } else if worktree.flags.contains(&WorktreeLifecycleFlag::CleanIdle) {
            "Kept: only clean worktrees with a merged pull request are pruned.".into()
        } else {
            format!("Kept: no merged pull request, and not clean-idle for {idle_days} days.")
        });
    }
    Some(format!("Kept: {}", reasons.join(" ")))
}

pub(crate) fn eligible_count(snapshot: Option<&WorktreeLifecycleSnapshot>) -> usize {
    snapshot.map_or(0, |snapshot| {
        snapshot
            .worktrees
            .iter()
            .filter(|worktree| worktree.eligible())
            .count()
    })
}

pub(crate) fn preview_view(s: &Workspace, project: &str, k: &Kit) -> Option<El> {
    let preview = live(s)
        .checkouts
        .prune
        .as_ref()
        .filter(|preview| preview.project == project)?;
    let idle = live(s).app.worktree_idle_days();
    let count = preview.targets.len();
    let mut rows = col().w_full().gap(6.0);
    for (index, worktree) in preview.targets.iter().enumerate() {
        if index > 0 {
            rows = rows.child(ui::divider(k));
        }
        rows = rows.child(
            col()
                .w_full()
                .gap(1.0)
                .py(2.0)
                .child(
                    text(&worktree.path)
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .truncate()
                        .selectable(true),
                )
                .child(
                    text(format!("{} · branch kept", branch(worktree)))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate(),
                ),
        );
    }
    let mut skipped = col().w_full().gap(3.0);
    for worktree in &preview.skipped {
        if let Some(reason) = skip_reason(worktree, idle) {
            skipped = skipped.child(
                col()
                    .w_full()
                    .gap(0.0)
                    .child(
                        text(&worktree.path)
                            .font(k.ty.small_medium)
                            .color(k.c.text_muted)
                            .truncate(),
                    )
                    .child(ui::caption(reason, k).wrap()),
            );
        }
    }
    Some(
        col()
            .w_full()
            .py(4.0)
            .gap(10.0)
            .child(
                col()
                    .w_full()
                    .gap(2.0)
                    .child(
                        text(format!(
                            "Prune {count} worktree{}?",
                            if count == 1 { "" } else { "s" }
                        ))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                    )
                    .child(
                        ui::caption(
                            "All branches and commits are kept; only these checkout directories are removed.",
                            k,
                        )
                        .wrap(),
                    ),
            )
            .child(rows)
            .children((!preview.skipped.is_empty()).then(|| {
                col()
                    .w_full()
                    .gap(5.0)
                    .pt(2.0)
                    .child(
                        text("Skipped")
                            .font(k.ty.small_medium)
                            .color(k.c.text_muted),
                    )
                    .child(skipped)
            }))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(
                        ui::Button::new("Cancel")
                            .variant(ButtonVariant::GhostMuted)
                            .on_press(cancel)
                            .build(k)
                            .key("prune-preview-cancel"),
                    )
                    .child(
                        ui::Button::new(format!(
                            "Remove {count} worktree{}",
                            if count == 1 { "" } else { "s" }
                        ))
                        .variant(ButtonVariant::Danger)
                        .on_press(confirm)
                        .build(k)
                        .key("prune-preview-confirm"),
                    ),
            )
            .child(ui::divider(k)),
    )
}

pub(crate) fn report_view(project: &str, report: &WorktreePruneReport, k: &Kit) -> Option<El> {
    if report.removed.is_empty() && report.skipped.is_empty() {
        return None;
    }
    let dismiss_project = project.to_owned();
    let dismiss_key = crate::code_view::source_key(project, "dismiss-cleanup-report");
    let mut removed = col().w_full().gap(2.0);
    for path in &report.removed {
        removed = removed.child(
            text(path)
                .font(k.ty.mono)
                .color(k.c.text_base)
                .truncate()
                .selectable(true),
        );
    }
    let mut skipped = col().w_full().gap(4.0);
    for (path, reason) in &report.skipped {
        skipped = skipped.child(
            col()
                .w_full()
                .gap(0.0)
                .child(
                    text(path)
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted)
                        .truncate(),
                )
                .child(ui::caption(reason, k).wrap()),
        );
    }
    let title = if report.automatic {
        "Automatic worktree cleanup"
    } else {
        "Worktree cleanup complete"
    };
    Some(
        col()
            .w_full()
            .py(4.0)
            .gap(7.0)
            .key("worktree-cleanup-report")
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(7.0)
                    .child(icon(&glyphs::CHECK, 13.0).color(k.c.success.fg))
                    .child(
                        text(title)
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        crate::quiet_button(&glyphs::CLOSE, "Dismiss cleanup report")
                            .on_press(move |s: &mut Workspace| {
                                live_mut(s)
                                    .app
                                    .dismiss_worktree_prune_report(&dismiss_project);
                            })
                            .build(k)
                            .size(24.0, 24.0)
                            .key(dismiss_key),
                    ),
            )
            .children((!report.removed.is_empty()).then(|| {
                col()
                    .w_full()
                    .gap(3.0)
                    .child(ui::caption(
                        format!("Removed {} · branches kept", report.removed.len()),
                        k,
                    ))
                    .child(removed)
            }))
            .children((!report.skipped.is_empty()).then(|| {
                col()
                    .w_full()
                    .gap(3.0)
                    .child(ui::caption("Skipped", k))
                    .child(skipped)
            }))
            .child(ui::divider(k)),
    )
}
