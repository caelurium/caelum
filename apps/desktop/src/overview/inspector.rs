use super::{Target, navigation, pull_requests, sessions};
use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    panels, ui,
};
use caelum_core::application::{
    FeedSession, Task,
    presentation::{
        Check, CheckSummary, Outcome, TurnPreview, excerpt, latest_assistant_message,
        latest_message, turn_start,
    },
};
use caelum_core::remote::Speaker;
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::time::{Duration, Instant};

pub(super) struct ReviewPreview {
    key: (String, String),
    due: Option<Instant>,
}

pub(super) fn request_details(l: &mut Live, tx: &mut rune::Tx) {
    let frame = l.overview.frame.get_mut();
    let Some(Target::PullRequest { project, url }) = &l.overview.cursor else {
        l.overview.review_preview = None;
        return;
    };
    if !frame.preview {
        l.overview.review_preview = None;
        return;
    }
    // A details lookup also fetches files and feedback. Skip transient
    // selections while the user types or moves through results.
    let now = Instant::now();
    let pending = &mut l.overview.review_preview;
    if pending
        .as_ref()
        .is_none_or(|p| p.key.0 != *project || p.key.1 != *url)
    {
        *pending = Some(ReviewPreview {
            key: (project.clone(), url.clone()),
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
    let task = Task::Details {
        project: project.clone(),
        url: url.clone(),
    };
    if l.app
        .services
        .reviews
        .get(&preview.key)
        .is_none_or(|r| r.details().is_none() || r.cached())
        && !l.app.services.busy(&task)
    {
        l.app.task(task);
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
    state.cursor = None;
    state.preview_requested = false;
    tx.focus_when_shown("overview-search", false);
}

fn detail(value: impl Into<String>, k: &Kit) -> El {
    ui::caption(value, k).wrap_anywhere()
}

pub(super) fn view(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live(s);
    let target = l.overview.cursor.as_ref()?;
    // Live updates may have removed, archived or disabled the selected row.
    if !navigation::targets(l).contains(target) {
        return None;
    }
    let close = crate::quiet_button(&rune_kit::glyphs::CLOSE, "Close preview")
        .on_press(dismiss)
        .build(k)
        .key("overview-preview-close");
    let (label, body) = match target {
        Target::Session(id) => ("Session", session(s, id, k)?),
        Target::PullRequest { project, url } => return review(s, project, url, close, k),
        Target::Worktree { project, .. } => ("Worktree", worktree(l, project, k)?),
    };
    let unread_index = match target {
        Target::Session(FeedSession::Local(index))
            if l.app.sessions.get(*index).is_some_and(|s| s.unread) =>
        {
            Some(*index)
        }
        _ => None,
    };
    let target = target.clone();
    let mark_read = unread_index.map(|index| {
        ui::inline_action(
            text("Mark read")
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
                .px(8.)
                .py(5.),
            k,
        )
        .key("overview-preview-mark-read")
        .label("Mark session read")
        .on_press(move |s: &mut Workspace| {
            if let Some(session) = crate::live::live_mut(s).app.sessions.get_mut(index) {
                session.unread = false;
            }
        })
    });
    let open = ui::inline_action(
        text("Open")
            .font(k.ty.small_medium)
            .color(k.c.text_accent)
            .px(8.)
            .py(5.),
        k,
    )
    .key("overview-preview-open")
    .label(format!("Open {}", label.to_lowercase()))
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| target.clone().open(s, false, tx));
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
                    .child(ui::caption(label, k).grow(1.))
                    .children(mark_read)
                    .child(open)
                    .child(close),
            )
            .child(ui::divider(k))
            .child(body),
    )
}

fn session(s: &Workspace, id: &FeedSession, k: &Kit) -> Option<El> {
    let l = live(s);
    let mut body = col().w_full().gap(10.);
    let reply = match id {
        FeedSession::Local(index) => {
            let session = l.app.sessions.get(*index)?;
            body = body
                .child(heading(session.display_title(), k))
                .child(detail(
                    format!(
                        "{} · {}",
                        ui::provider_name(session.scope.provider),
                        checkouts::session_context(l, session)
                    ),
                    k,
                ));
            let activity = sessions::local_excerpt(s, *index, k);
            if let Some((value, tone)) = &activity {
                body = body.child(detail(value, k).color(*tone));
            }
            // Keep the request and reply from the same turn. Both excerpts omit
            // attached context and only use messages already in memory.
            let mut turn = session.conversation.entries.as_slice();
            if let Some(start) = turn_start(turn, turn.len()) {
                turn = &turn[start..];
                if let Some((_, prompt)) = latest_message(&turn[..1])
                    && let Some(prompt) = sessions::snippet(prompt, session.display_title())
                {
                    body = body.child(exchange("You", prompt, k));
                }
            }
            latest_assistant_message(turn)
                .filter(|reply| !activity.is_some_and(|(text, _)| text.ends_with(reply)))
                .and_then(|reply| sessions::snippet(reply, session.display_title()))
        }
        FeedSession::Vm(link) => {
            let (checkout, thread) = link.resolve(&l.app.remote.saved)?;
            body = body
                .child(heading(thread.title(), k))
                .child(detail(checkouts::vm_context(&l.app, checkout), k));
            if let Some(turn) = TurnPreview::managed(thread) {
                body = body
                    .child(detail(turn.label, k))
                    .children(turn.text.map(|t| detail(t, k)));
                None
            } else {
                if let Some(line) = thread
                    .lines
                    .iter()
                    .rev()
                    .find(|line| line.speaker == Speaker::You)
                    && let Some(prompt) = sessions::snippet(excerpt(&line.text), thread.title())
                {
                    body = body.child(exchange("You", prompt, k));
                }
                sessions::vm_reply(thread)
            }
        }
    };
    Some(body.children(reply.map(|reply| exchange("Latest reply", reply, k))))
}

fn exchange(label: &str, message: String, k: &Kit) -> El {
    col()
        .w_full()
        .gap(6.)
        .child(ui::divider(k))
        .child(ui::caption(label, k))
        .child(
            text(message)
                .font(k.ty.ui)
                .color(k.c.text_base)
                .wrap_anywhere(),
        )
}

fn review(s: &Workspace, project: &str, url: &str, close: El, k: &Kit) -> Option<El> {
    let l = live(s);
    let pr = l
        .app
        .services
        .checkouts
        .get(project)?
        .pull_requests
        .iter()
        .find(|pr| pr.url == url)?;
    let owner = (project.to_owned(), url.to_owned());
    let review = l.app.services.reviews.get(&owner);
    let details = review.and_then(|r| r.details());
    let (status, tone) = pull_requests::Status::of(pr, details).display(pr, k);
    let repo = checkouts::project_name(&l.app, l.app.group_path(project));
    let header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(
            text(format!("{repo} #{}", pr.number))
                .font(k.ty.ui_medium)
                .color(k.c.text_muted)
                .truncate_middle()
                .min_w(0.)
                .shrink()
                .help(url),
        )
        .child(
            text(status)
                .key("overview-preview-state")
                .font(k.ty.small_medium)
                .color(tone)
                .px(8.)
                .py(2.)
                .radius(10.)
                .fill(k.alpha(tone, 0.1)),
        )
        .child(rune::el().grow(1.))
        .child(close);
    let target = l.overview.cursor.clone()?;
    let link = url.to_owned();
    let actions = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(4.)
        .child(
            ui::Button::new("Review")
                .variant(ButtonVariant::Contrast)
                .on_press_tx(move |s, tx| target.clone().open(s, false, tx))
                .build(k)
                .key("overview-preview-open"),
        )
        .child(
            ui::Button::new("Open on GitHub")
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |_: &mut Workspace, tx| {
                    let _ = tx.open_url(&link);
                })
                .build(k)
                .px(8.)
                .key("overview-preview-github"),
        )
        .children(l.app.pull_request_session(project, url).map(|index| {
            ui::Button::new("Open session")
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |s, tx| super::choose(s, &FeedSession::Local(index), tx))
                .build(k)
                .px(8.)
                .key("overview-preview-session")
        }));
    let mut body = col().key("overview-preview").w_full().gap(14.).child(
        col()
            .w_full()
            .gap(8.)
            .child(header)
            .child(
                heading(&pr.title, k)
                    .font(crate::theme::section_title())
                    .max_lines(3)
                    .help_when_truncated(&pr.title),
            )
            .child(actions),
    );
    if let Some(d) = details.filter(|d| !d.body.trim().is_empty()) {
        body = body.child(
            col()
                .key("overview-preview-description")
                .role("document")
                .label("Pull request description")
                .w_full()
                .min_h(0.)
                .max_h(160.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(panels::review_markdown(
                    s,
                    k,
                    project,
                    url,
                    &d.head_ref_oid,
                    d.body.trim(),
                    None,
                ))
                .scroll_bar(k),
        );
    } else if let Some(error) = review.and_then(|r| r.error.as_deref()) {
        body = body.child(detail(error, k).color(k.c.warning.fg));
    }
    if let Some(r) = review {
        let reviewers = r
            .reviews
            .iter()
            .filter_map(|c| c.author.as_ref().map(|a| a.login.as_str()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if !reviewers.is_empty() {
            body =
                body.child(detail(format!("Reviewers · {}", reviewers.join(", ")), k).max_lines(2));
        }
    }
    if let Some(checks) = details
        .and_then(|d| d.status_check_rollup.as_deref())
        .or_else(|| pr.summary.as_ref()?.status_check_rollup.as_deref())
        .filter(|c| !c.is_empty())
    {
        body = body.child(check_rows(l, owner, checks, k));
    }
    if let Some(r) = review.filter(|r| !r.files().is_empty()) {
        let rows = r.files().iter().map(|file| {
            let path = file.path.clone();
            let target = Target::PullRequest {
                project: project.into(),
                url: url.into(),
            };
            ui::inline_action(
                row()
                    .w_full()
                    .min_h(36.)
                    .center_y()
                    .gap(8.)
                    .child(crate::code_view::file_label(&path, k).grow(1.))
                    .child(pull_requests::changes(file.additions, file.deletions, k)),
                k,
            )
            .key(format!("overview-preview-file-{path}"))
            .label(&path)
            .help(&path)
            .hover_fill(k.c.hover)
            .on_press(move |s: &mut Workspace, tx: &mut Tx| {
                target.clone().open(s, false, tx);
                panels::reveal_review_file(s, &path, tx);
            })
        });
        let total = details.map_or(r.files().len() as u64, |d| d.changed_files);
        body = body.child(ui::group(&format!("Changed files · {total}"), rows, k));
    }
    Some(body)
}

fn check_rows(
    l: &Live,
    owner: (String, String),
    checks: &[caelum_protocol::GitHubStatusCheck],
    k: &Kit,
) -> El {
    let expanded = l.panels.expanded_checks.contains(&owner);
    let mut rows = Vec::new();
    if checks.len() >= 3 {
        let summary = CheckSummary::new(Some(checks));
        rows.push(
            ui::inline_action(
                row()
                    .w_full()
                    .min_h(36.)
                    .center_y()
                    .gap(8.)
                    .child(check_icon(summary.outcome, k))
                    .child(ui::caption(&summary.detail, k).wrap().min_w(0.).grow(1.))
                    .child(ui::disclosure(expanded, k)),
                k,
            )
            .key("overview-preview-checks-toggle")
            .label(summary.detail)
            .expanded(expanded)
            .on_press(move |s: &mut Workspace| {
                let open = &mut live_mut(s).panels.expanded_checks;
                if !open.remove(&owner) {
                    open.insert(owner.clone());
                }
            }),
        );
    }
    for raw in checks {
        let check = Check::new(raw, l.feed.displayed_at());
        if checks.len() >= 3 && !expanded && check.outcome != Outcome::Failure {
            continue;
        }
        rows.push(
            row()
                .w_full()
                .min_h(36.)
                .center_y()
                .gap(8.)
                .child(check_icon(check.outcome, k))
                .child(
                    text(check.name)
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .min_w(0.)
                        .grow(1.)
                        .truncate()
                        .help_when_truncated(check.name),
                )
                .child(ui::caption(ui::check_status(&check), k)),
        );
    }
    ui::group("Checks", rows, k)
}

fn check_icon(outcome: Outcome, k: &Kit) -> El {
    match outcome {
        Outcome::Running => row().w(14.).center().child(ui::status_dot(k.c.warning.fg)),
        _ => ui::outcome(outcome, k),
    }
}

fn worktree(l: &Live, project: &str, k: &Kit) -> Option<El> {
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
