use caelum_core::application::Task;
use caelum_protocol::GitHubFeedbackKind;
use rune::{El, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, Markdown, diff};

use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, theme, ui};

use super::action;

pub(super) fn jump_thread(s: &mut Workspace, id: &str, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(thread) = l
        .panels
        .review
        .as_ref()
        .and_then(|key| l.app.services.reviews.get(key))
        .and_then(|r| r.threads.iter().find(|t| t.id == id))
    else {
        return;
    };
    let view = &mut l.panels.review_view;
    view.tab = 1;
    view.restore = None;
    view.file = Some(thread.path.clone());
    view.expanded_threads.retain(|t| !t.starts_with("active:"));
    view.expanded_threads.insert(format!("active:{id}"));
    view.expanded_threads.insert(id.into());
    if let Some(i) = view.diff.file_index(&thread.path) {
        if let Some(line) = thread.line.filter(|_| !thread.is_outdated) {
            view.diff.scroll_to_line(
                i,
                diff::LineRef::new(
                    if thread.diff_side == "LEFT" {
                        diff::Side::Old
                    } else {
                        diff::Side::New
                    },
                    line as u32,
                ),
                tx,
            );
        } else {
            view.diff.scroll_to_file(i, tx);
        }
    }
}

pub(super) fn comment_view(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    comment: &caelum_protocol::GitHubReviewComment,
) -> El {
    let key = (project.into(), url.into());
    let id = comment.id.clone();
    let selected = live(s)
        .app
        .services
        .reviews
        .get(&key)
        .is_some_and(|r| r.selected_comments.contains(&id));
    let inline = live(s).panels.review_view.tab == 1;
    let link = comment.url.clone();
    let header = row()
        .w_full()
        .px(if inline { 10.0 } else { 0.0 })
        .py(if inline { 7.0 } else { 2.0 })
        .gap(8.0)
        .center_y()
        .child(
            rune_kit::Checkbox::new(selected)
                .label(format!(
                    "{} · {}",
                    comment
                        .author
                        .as_ref()
                        .map(|a| a.login.as_str())
                        .unwrap_or("Unknown"),
                    comment.state.as_deref().unwrap_or("Comment")
                ))
                .on_toggle(move |s: &mut Workspace| {
                    let review = live_mut(s).app.services.reviews.get_mut(&key).unwrap();
                    if !review.selected_comments.remove(&id) {
                        review.selected_comments.insert(id.clone());
                    }
                })
                .build(k)
                .key(format!("select-comment-{}", comment.id)),
        )
        .child(rune::el().grow(1.0))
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
    let body = Markdown::new(&comment.body)
        .selectable(true)
        .render(&theme::markdown(k));
    if !inline {
        return col()
            .w_full()
            .gap(6.0)
            .px(if selected { 10.0 } else { 0.0 })
            .py(if selected { 10.0 } else { 8.0 })
            .radius(8.0)
            .fill(if selected {
                k.alpha(k.c.text_accent, 0.08)
            } else {
                rune::Color::TRANSPARENT
            })
            .child(header)
            .child(col().w_full().pl(24.0).child(body));
    }
    col()
        .w_full()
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
        .child(col().w_full().padding(10.0).child(body))
}

/// A quiet location row whose path can shrink instead of widening the thread.
fn location_row(
    id: &str,
    path: &str,
    line: u64,
    tags: &[&str],
    k: &Kit,
    on_press: impl Fn(&mut Workspace, &mut Tx) + 'static,
) -> El {
    let location = format!("{path}:{line}");
    let mut label = location.clone();
    for tag in tags {
        label.push_str(" · ");
        label.push_str(tag);
    }
    k.interactive(
        row()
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
            .children(tags.iter().map(|tag| ui::caption(*tag, k).shrink())),
    )
    .role("button")
    .label(&label)
    .focusable(true)
    .focus_ring(1.0, 0.0, k.c.border_focus)
    .on_press_tx(on_press)
    .key(format!("thread-location-{id}"))
    .help(&location)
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
    let line = thread.line.or(thread.original_line).unwrap_or(0);
    if !open {
        let id = thread.id.clone();
        let expand = id.clone();
        let count = thread.comments.len();
        let replies = format!("{count} {}", if count == 1 { "reply" } else { "replies" });
        return location_row(
            &id,
            &thread.path,
            line,
            &["Resolved", &replies],
            k,
            move |s: &mut Workspace, _| {
                live_mut(s)
                    .panels
                    .review_view
                    .expanded_threads
                    .insert(expand.clone());
            },
        )
        .key(format!("thread-{}", thread.id));
    }
    let id = thread.id.clone();
    let mut content = col().w_full().gap(8.0);
    if inline {
        content = content.py(6.0);
    }
    if !inline || thread.is_outdated {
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
            move |s: &mut Workspace, tx| jump_thread(s, &jump, tx),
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
    for comment in &thread.comments {
        content = content.child(comment_view(s, k, project, url, comment));
    }
    content = content.children(super::review::thread_actions(s, k, thread));
    if thread.is_resolved {
        let id = thread.id.clone();
        content = content.child(
            Button::new("Collapse resolved thread")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).panels.review_view.expanded_threads.remove(&id);
                })
                .build(k),
        );
    }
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
