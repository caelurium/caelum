use super::authoring::{Editor, Field, LINE_EDITOR, Owner, close};
use crate::live::{live, live_mut};
use crate::panels::Target;
use crate::{
    Workspace, quiet_button,
    ui::{self, Button},
};
use caelum_core::application::Review;
use caelum_protocol::{
    GitHubDiffSide, GitHubPendingReviewComment, GitHubReviewEvent, GitHubReviewWrite,
};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, diff, glyphs};

pub(super) const TRIGGER: &str = "review-composer-toggle";

pub(super) fn trigger(s: &Workspace, k: &Kit, target: &Target, review: &Review) -> Option<El> {
    let l = live(s);
    let owner = Owner::for_review(target, review)?;
    let count = review.draft.comments.len();
    let open = Editor::active(s).is_some_and(|e| e.field == Field::Summary);
    Some(
        Button::new(if count == 0 || open {
            "Review".into()
        } else {
            format!("Review ({count})")
        })
        .variant(ButtonVariant::Neutral)
        .disabled(owner.busy(l))
        .on_press_tx(move |s: &mut Workspace, tx| {
            if open {
                if Editor::active_for(s, &owner, &Field::Summary).is_some() {
                    close(s, tx);
                }
            } else if owner.open(s, Field::Summary) {
                tx.focus_when_shown("review-summary-input", false);
            }
        })
        .build(k)
        .expanded(open)
        .h(26.)
        .px(9.)
        .key(TRIGGER)
        .help("Write a pull request review"),
    )
}

pub(in crate::panels) fn comment_on_line(
    s: &mut Workspace,
    owner: &Owner,
    range: diff::LineRange,
    tx: &mut Tx,
) {
    let l = live(s);
    let Some(file) = l.panels.review_view.diff.files().get(range.file) else {
        return;
    };
    let at = range.end;
    if crate::code_view::patch_row(file, at).is_none() {
        return;
    }
    let field = Field::Line {
        path: file.path().into(),
        side: match at.side {
            diff::Side::Old => GitHubDiffSide::Left,
            diff::Side::New => GitHubDiffSide::Right,
        },
        line: at.line,
    };
    if owner.open(s, field) {
        live_mut(s)
            .panels
            .review_view
            .diff
            .set_selection(Some(range));
        tx.focus_when_shown("review-line-input", false);
    }
}

fn location(path: &str, side: GitHubDiffSide, line: u32) -> String {
    let side = if side == GitHubDiffSide::Left {
        "old"
    } else {
        "new"
    };
    format!("{path}:{line} · {side} side")
}

fn close_button(editor: &Editor, k: &Kit) -> El {
    let owner = editor.owner.clone();
    let field = editor.field.clone();
    quiet_button(&glyphs::CLOSE, "Close review editor")
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            if Editor::active_for(s, &owner, &field).is_some() {
                close(s, tx);
            }
        })
        .build(k)
        .key("review-composer-close")
}

pub(in crate::panels) fn inline_editor(
    s: &Workspace,
    k: &Kit,
    note: &diff::Annotation,
) -> Option<El> {
    if note.id != LINE_EDITOR {
        return None;
    }
    let editor = Editor::active(s)?;
    let Field::Line { path, side, line } = &editor.field else {
        return None;
    };
    let label = location(path, *side, *line);
    let field = editor.field.clone();
    let owner = editor.owner.clone();
    Some(
        col()
            .key("review-line-editor")
            .role("region")
            .label(&label)
            .w_full()
            .min_w(0.)
            .my(6.)
            .radius(8.)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_base)
            .clip_rounded(8.0)
            .child(ui::popup_header(
                &label,
                None,
                Some(close_button(editor, k)),
                k,
            ))
            .child(
                col()
                    .w_full()
                    .min_w(0.)
                    .padding(10.)
                    .gap(8.)
                    .child(editor.input("review-line-input", "Comment on this line…", k))
                    .child(
                        Button::new("Add to review")
                            .variant(ButtonVariant::Neutral)
                            .disabled(editor.text.text.trim().is_empty())
                            .on_press_tx(move |s: &mut Workspace, tx| {
                                let Some(e) = Editor::active_for(s, &owner, &field) else {
                                    return;
                                };
                                let Field::Line { path, side, line } = &field else {
                                    return;
                                };
                                if e.text.text.trim().is_empty() {
                                    return;
                                }
                                let comment = GitHubPendingReviewComment {
                                    path: path.clone(),
                                    side: *side,
                                    line: *line,
                                    body: e.text.text.clone(),
                                };
                                if let Some(r) = owner.editable(live_mut(s)) {
                                    r.draft.comments.push(comment);
                                    close(s, tx);
                                }
                            })
                            .build(k)
                            .self_end()
                            .key("review-queue-line"),
                    ),
            ),
    )
}

pub(super) fn dock(s: &Workspace, k: &Kit) -> Option<El> {
    let editor = Editor::active(s).filter(|e| e.field == Field::Summary)?;
    let owner = &editor.owner;
    let l = live(s);
    let draft = &l.app.services.reviews[&owner.key].draft;
    let count = draft.comments.len();
    let compact = super::compact();
    let mut choices = ui::segmented_track()
        .role("radiogroup")
        .label("Review decision");
    for (event, name) in [
        (GitHubReviewEvent::Comment, "Comment"),
        (GitHubReviewEvent::Approve, "Approve"),
        (GitHubReviewEvent::RequestChanges, "Request changes"),
    ] {
        let owner = owner.clone();
        choices = choices.child(
            ui::segment(name, event == draft.event, k)
                .role("radio")
                .on_press(move |s: &mut Workspace| {
                    if Editor::active_for(s, &owner, &Field::Summary).is_some()
                        && let Some(r) = owner.editable(live_mut(s))
                    {
                        r.draft.event = event;
                    }
                })
                .key(format!("review-event-{event:?}")),
        );
    }
    let expected = draft.clone();
    let owner = owner.clone();
    let submit = Button::new("Submit review")
        .variant(ButtonVariant::Contrast)
        .disabled(!draft.can_submit() || owner.busy(l))
        .on_press_tx(move |s: &mut Workspace, tx| {
            if Editor::active_for(s, &owner, &Field::Summary).is_some()
                && owner
                    .editable(live_mut(s))
                    .is_some_and(|r| r.draft == expected && r.draft.can_submit())
            {
                owner.send(s, GitHubReviewWrite::Submit(expected.clone()), tx);
            }
        })
        .build(k)
        .key("review-submit");
    Some(
        col()
            .key("review-composer")
            .role("region")
            .label("Review summary")
            .w_full()
            .min_w(0.)
            .gap(6.)
            .child(ui::divider(k))
            .children(
                (count > 0 && editor.pending_expanded)
                    .then(|| pending_list(&editor.owner, count, compact, k)),
            )
            .child(
                editor
                    .input(
                        "review-summary-input",
                        if draft.event == GitHubReviewEvent::RequestChanges {
                            "Explain the requested changes…"
                        } else {
                            "Review summary…"
                        },
                        k,
                    )
                    .h(if compact { 48. } else { 68. }),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .flex_wrap()
                    .gap(6.)
                    .child(choices)
                    .child(rune::el().grow(1.))
                    .children((count > 0).then(|| pending_toggle(editor, count, k)))
                    .child(submit)
                    .child(close_button(editor, k)),
            ),
    )
}

fn pending_toggle(editor: &Editor, count: usize, k: &Kit) -> El {
    let expanded = editor.pending_expanded;
    let toggle = editor.owner.clone();
    Button::new(format!("{count} pending"))
        .icon(if expanded {
            &glyphs::CHEVRON_DOWN
        } else {
            &glyphs::CARET_RIGHT
        })
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |s: &mut Workspace| {
            if Editor::active_for(s, &toggle, &Field::Summary).is_some()
                && let Some(e) = &mut live_mut(s).panels.review_view.editor
            {
                e.pending_expanded = !expanded;
            }
        })
        .build(k)
        .px(6.)
        .label(format!("Pending comments ({count})"))
        .expanded(expanded)
        .key("pending-review-toggle")
}

fn pending_list(owner: &Owner, count: usize, compact: bool, k: &Kit) -> El {
    let lookup = owner.clone();
    let kit = k.clone();
    let list = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            44.,
            |_: &Workspace, i| format!("pending-review-{i}").into(),
            move |s: &Workspace, i| {
                let Some(comment) = live(s)
                    .app
                    .services
                    .reviews
                    .get(&lookup.key)
                    .and_then(|r| r.draft.comments.get(i))
                else {
                    return col();
                };
                let remove = lookup.clone();
                let expected = comment.clone();
                row()
                    .w_full()
                    .h(44.)
                    .gap(6.)
                    .center_y()
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .child(
                                ui::caption(
                                    location(&comment.path, comment.side, comment.line),
                                    &kit,
                                )
                                .truncate(),
                            )
                            .child(
                                text(&comment.body)
                                    .font(kit.ty.ui)
                                    .color(kit.c.text_base)
                                    .truncate()
                                    .help(&comment.body),
                            ),
                    )
                    .child(
                        quiet_button(&glyphs::CLOSE, "Remove pending comment")
                            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                                if Editor::active_for(s, &remove, &Field::Summary).is_some()
                                    && let Some(r) = remove.editable(live_mut(s))
                                    && r.draft.comments.get(i) == Some(&expected)
                                {
                                    r.draft.comments.remove(i);
                                    tx.focus(
                                        if r.draft.comments.is_empty() {
                                            "review-summary-input"
                                        } else {
                                            "pending-review-toggle"
                                        },
                                        false,
                                    );
                                }
                            })
                            .build(&kit)
                            .key(format!("remove-pending-review-{i}")),
                    )
            },
        );
    col()
        .w_full()
        .h((count.min(if compact { 1 } else { 2 }) * 44) as f32)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k)
}
