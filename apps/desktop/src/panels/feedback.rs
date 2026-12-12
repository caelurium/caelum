use caelum_core::application::Task;
use caelum_protocol::GitHubFeedbackKind;
use rune::{El, Tx, col, row, text};
use rune_kit::Kit;

use crate::live::{live, live_mut};
use crate::{Workspace, quiet_button, ui};

use super::{action, review::jump_thread};

pub(super) fn comment_view(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    comment: &caelum_protocol::GitHubReviewComment,
) -> El {
    let key = (project.into(), url.into());
    let id = comment.id.clone();
    let review = live(s).app.services.reviews.get(&key);
    let selected = review.is_some_and(|r| r.selected_comments.contains(&id));
    let inline = live(s).panels.review_view.tab == 1;
    let link = comment.url.clone();
    let author = comment
        .author
        .as_ref()
        .map_or("Unknown", |a| a.login.as_str());
    let label = match comment.state.as_deref() {
        Some("APPROVED") => format!("{author} · Approved"),
        Some("CHANGES_REQUESTED") => format!("{author} · Changes requested"),
        Some("DISMISSED") => format!("{author} · Dismissed"),
        Some("COMMENTED" | "") | None => author.to_owned(),
        Some(other) => format!("{author} · {other}"),
    };
    let header = row()
        .w_full()
        .px(if inline { 9.0 } else { 0.0 })
        .py(if inline { 6.0 } else { 2.0 })
        .gap(8.0)
        .center_y()
        .child(
            rune_kit::Checkbox::new(selected)
                .on_toggle(move |s: &mut Workspace| {
                    let review = live_mut(s).app.services.reviews.get_mut(&key).unwrap();
                    if !review.selected_comments.remove(&id) {
                        review.selected_comments.insert(id.clone());
                    }
                })
                .build(k)
                .label(&label)
                .min_w(0.)
                .shrink()
                .gap(8.)
                .child(
                    text(&label)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .min_w(0.)
                        .shrink()
                        .help_when_truncated(&label)
                        .a11y_hidden(),
                )
                .key(format!("select-comment-{}", comment.id)),
        )
        .child(rune::el().grow(1.))
        .child(ui::metadata(
            comment.created_at.split('T').next().unwrap_or_default(),
            k,
        ))
        .child(
            quiet_button(&ui::EXTERNAL, "Open comment on GitHub")
                .on_press_tx(move |_: &mut Workspace, tx| {
                    let _ = tx.open_url(&link);
                })
                .build(k)
                .label("Open comment on GitHub"),
        );
    let body = super::review::markdown(
        s,
        k,
        project,
        url,
        review.and_then(|r| r.head()).unwrap_or_default(),
        &comment.body,
        Some(&comment.id),
    );
    if !inline {
        return col()
            .w_full()
            .gap(2.0)
            .py(8.0)
            .child(header)
            .child(col().w_full().pl(24.0).child(body));
    }
    col()
        .w_full()
        .padding(1.)
        .radius(10.0)
        .fill(k.c.layer_01)
        .border(
            1.0,
            if selected {
                k.alpha(k.c.text_accent, 0.34)
            } else {
                k.c.border_base
            },
        )
        .clip_rounded(10.0)
        .child(header.fill(if selected {
            k.alpha(k.c.text_accent, 0.08)
        } else {
            k.c.layer_02
        }))
        .child(ui::divider(k))
        .child(col().w_full().px(9.).py(10.).child(body))
}

/// A quiet location row whose path can shrink instead of widening the thread.
fn location_row(
    id: &str,
    path: &str,
    line: Option<u64>,
    tags: &[&str],
    k: &Kit,
    on_press: Option<impl Fn(&mut Workspace, &mut Tx) + 'static>,
) -> El {
    let location = line.map_or_else(|| path.to_owned(), |line| format!("{path}:{line}"));
    let mut label = location.clone();
    for tag in tags {
        label.push_str(" · ");
        label.push_str(tag);
    }
    let location = row()
        .w_full()
        .min_w(0.0)
        .px(6.0)
        .py(3.0)
        .gap(8.0)
        .radius(5.0)
        .center_y()
        .child(
            text(&location)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .children(tags.iter().map(|tag| ui::caption(*tag, k).shrink()))
        .label(&label)
        .key(format!("thread-location-{id}"))
        .help(&location);
    let Some(press) = on_press else {
        return location;
    };
    k.interactive(location)
        .role("button")
        .focusable(true)
        .focus_ring(1.0, 0.0, k.c.border_focus)
        .on_press_tx(press)
}

pub(super) fn thread_view(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    thread: &caelum_protocol::GitHubReviewThread,
) -> El {
    let view = &live(s).panels.review_view;
    let inline = view.tab == 1;
    let open = !thread.is_resolved || view.expanded_threads.contains(&thread.id);
    let line = thread.line.or(thread.original_line);
    if !open {
        let id = thread.id.clone();
        let expand = id.clone();
        let count = thread.comments.len();
        let comments = format!(
            "{count} {}",
            if count == 1 { "comment" } else { "comments" }
        );
        return location_row(
            &id,
            &thread.path,
            line,
            &["Resolved", &comments],
            k,
            Some(move |s: &mut Workspace, _: &mut Tx| {
                live_mut(s)
                    .panels
                    .review_view
                    .expanded_threads
                    .insert(expand.clone());
            }),
        )
        .key(format!("thread-{}", thread.id));
    }
    let id = thread.id.clone();
    let mut content = col().key(format!("thread-{id}")).w_full().gap(8.0);
    if inline {
        content = content.py(6.0);
    }
    let location = view.thread_location(&id);
    if !inline || location.is_none_or(|loc| loc.at.is_none()) {
        let mut tags = Vec::new();
        if thread.is_resolved {
            tags.push("Resolved");
        }
        if thread.is_outdated {
            tags.push("Outdated");
        }
        let jump = id.clone();
        content = content.child(location_row(
            &id,
            &thread.path,
            line,
            &tags,
            k,
            location
                .is_some()
                .then_some(move |s: &mut Workspace, tx: &mut Tx| jump_thread(s, &jump, tx)),
        ));
    }
    if live(s).panels.review_view.tab == 0
        && let Some(hunk) = thread.comments.first().and_then(|c| c.diff_hunk.as_ref())
    {
        content = content.child(
            col()
                .key(format!("thread-hunk-{}", thread.id))
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .radius(6.0)
                .fill(k.c.bg_deep)
                .border(1.0, k.c.border_weak)
                .child(
                    text(hunk)
                        .font(k.ty.mono)
                        .color(k.c.text_muted)
                        .wrap()
                        .selectable(true),
                ),
        );
    }
    for (i, comment) in thread.comments.iter().enumerate() {
        let comment = comment_view(s, k, project, url, comment);
        content = content.child(
            if inline && i == 0 && view.active_thread.as_ref() == Some(&id) {
                comment.border(1., k.c.text_muted)
            } else {
                comment
            },
        );
    }
    content = content.children(super::review::thread_actions(s, k, thread));
    if let Some(cursor) = &thread.next_cursor
        && let Some(head) = live(s)
            .app
            .services
            .reviews
            .get(&(project.into(), url.into()))
            .and_then(|r| r.head())
    {
        content = content.child(action(
            "More replies",
            Task::Feedback {
                project: project.into(),
                url: url.into(),
                head: head.into(),
                kind: GitHubFeedbackKind::Replies,
                cursor: Some(cursor.clone()),
                thread: Some(thread.id.clone()),
            },
            s,
            k,
        ));
    }
    content
}
