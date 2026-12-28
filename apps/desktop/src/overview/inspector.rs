use super::{PreviewMode, Target};
use crate::{
    Workspace, checkouts,
    live::{Live, live_mut},
    ui,
};
use caelum_core::application::{FeedSession, Task};
use rune::{El, Tx, col, row, text};
use rune_kit::Kit;
use std::time::{Duration, Instant};

pub(super) struct Details {
    target: Target,
    due: Option<Instant>,
}

pub(super) fn request_details(l: &mut Live, tx: &mut rune::Tx) {
    let Some(target @ (Target::Session(FeedSession::Local(_)) | Target::PullRequest { .. })) =
        &l.overview.frame.get_mut().preview
    else {
        l.overview.details = None;
        return;
    };
    // Skip transient selections while the user types or moves through results.
    let now = Instant::now();
    let pending = &mut l.overview.details;
    if pending.as_ref().is_none_or(|p| p.target != *target) {
        *pending = Some(Details {
            target: target.clone(),
            due: Some(now + Duration::from_millis(300)),
        });
    }
    let Some(preview) = pending else { return };
    let Some(due) = preview.due else { return };
    if due > now {
        tx.wake_after(due - now);
        return;
    }
    preview.due = None;
    if let Target::Session(FeedSession::Local(index)) = target {
        let index = *index;
        if let Some(session) = l.app.sessions.get(index)
            && !session.loaded()
            && !session.loading()
            && session.conversation.entries.is_empty()
            && !session.working()
            && !session.disconnected
            && session.external().is_none()
            && session.error.is_none()
            && !l.app.needs_input(session)
            && crate::remote::native::project_ready(l, &session.scope.project)
        {
            l.app.refresh(index);
        }
        return;
    }
    let Target::PullRequest { project, url } = target else {
        return;
    };
    if l.app
        .services
        .reviews
        .get(&(project.clone(), url.clone()))
        .is_none_or(|r| r.details().is_none() || r.cached())
        && !l.app.services.busy(&Task::Details {
            project: project.clone(),
            url: url.clone(),
        })
    {
        l.app.open_review(project.clone(), url.clone());
    }
}

fn heading(value: &str, k: &Kit) -> El {
    text(value)
        .font(k.ty.body_medium)
        .color(k.c.text_base)
        .wrap_anywhere()
}

pub(super) fn dismiss(s: &mut Workspace, tx: &mut Tx) {
    let state = &mut live_mut(s).overview;
    // The narrow PR list remounts on Back. Return to the row that opened the detail.
    if state.frame.get_mut().side_by_side {
        state.cursor = None;
    }
    state.preview_mode = PreviewMode::Dismissed;
    state.frame.get_mut().preview = None;
    state.prs.reset_detail();
    state.resume_list(tx);
}

fn detail(value: impl Into<String>, k: &Kit) -> El {
    ui::caption(value, k).wrap_anywhere()
}

pub(super) fn close(k: &Kit) -> El {
    crate::quiet_button(&rune_kit::glyphs::CLOSE, "Close preview")
        .on_press(dismiss)
        .build(k)
        .key("overview-preview-close")
}

pub(super) fn worktree(l: &Live, project: &str, k: &Kit) -> Option<El> {
    l.overview.frame.borrow_mut().preview = l.overview.cursor.clone();
    let body = worktree_details(l, project, k)?;
    let path = project.to_owned();
    let open = ui::inline_action(
        text("Open")
            .font(k.ty.small_medium)
            .color(k.c.text_accent)
            .px(8.)
            .py(5.),
        k,
    )
    .key("overview-preview-open")
    .label("Open worktree")
    .on_press(move |s: &mut Workspace| checkouts::select(s, &path));
    Some(
        col()
            .key("overview-preview")
            .w_full()
            .gap(12.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(2.)
                    .child(ui::caption("Worktree", k).grow(1.))
                    .child(open)
                    .child(close(k)),
            )
            .child(ui::divider(k))
            .child(body),
    )
}

fn worktree_details(l: &Live, project: &str, k: &Kit) -> Option<El> {
    let app = &l.app;
    let tree = app
        .services
        .worktrees(app.group_path(project))?
        .worktrees
        .iter()
        .find(|t| t.project.path == project)?;
    let mut body = col()
        .w_full()
        .gap(10.)
        .child(heading(checkouts::worktree_branch(app, tree), k))
        .child(detail(&tree.path, k));
    if let Some(git) = app
        .services
        .checkouts
        .get(project)
        .and_then(|c| c.git.as_ref())
    {
        body = body.child(detail(
            if git.changes.is_empty() {
                "Clean working tree".into()
            } else {
                format!("{} changes", git.changes.len())
            },
            k,
        ));
        for file in git.changes.iter().take(8) {
            body = body.child(detail(&file.path, k));
        }
    }
    let mut sessions = app
        .sessions
        .iter()
        .filter(|s| s.scope.project == project && !s.archived() && !s.forgotten())
        .peekable();
    if sessions.peek().is_some() {
        body = body.child(ui::divider(k)).child(heading("Sessions", k));
    }
    for session in sessions {
        body = body.child(detail(session.display_title(), k));
    }
    Some(body)
}
