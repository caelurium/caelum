use super::*;
use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
use caelum_protocol::{
    GitHubDiffSide, GitHubReviewEvent, GitHubReviewWrite, GitHubReviewWriteResult,
};

fn write_request(rt: &mut Runtime<Workspace>) -> (u64, GitHubReviewWrite) {
    let l = rt.state.live.as_mut().unwrap();
    l.app
        .commands()
        .into_iter()
        .find_map(|(id, c)| match c {
            Command::Task(Task::WriteReview {
                project,
                url,
                head,
                base,
                action,
            }) => {
                assert_eq!(Some(&(project, url)), l.panels.review.as_ref());
                assert_eq!(head, "a".repeat(40));
                assert_eq!(base, "b".repeat(40));
                Some((id, action))
            }
            _ => None,
        })
        .expect("a write for the displayed revision")
}

fn assert_no_write(rt: &mut Runtime<Workspace>) {
    assert!(
        !crate::live::live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Task(Task::WriteReview { .. })))
    );
}

#[test]
fn split_context_line_draft_stays_on_the_selected_side_and_is_removable_without_posting() {
    let mut rt = design_runtime("review", (1280., 1000.));
    let split = rt
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Split diff"))
        .unwrap();
    let [x, y, w, h] = split.rect;
    rt.pointer_down(x + w / 2., y + h / 2.);
    rt.pointer_up(x + w / 2., y + h / 2.);
    advance(&mut rt, 0.3);
    let gutter = "df0.c1/old/plus";
    let (x, y) = rt.find(gutter).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    click(&mut rt, gutter);
    let field = element(&rt, "review-line-input");
    assert!(field.path.contains("/df0.c1/notes/old/"), "{}", field.path);
    assert_eq!(
        element(&rt, "review-line-editor").label.as_deref(),
        Some("src/workspace.rs:1 · old side")
    );
    fill(&mut rt, "review-line-input", "Keep this context.");
    click(&mut rt, "review-queue-line");
    assert!(element(&rt, "diff").focused);
    click(&mut rt, "review-composer-toggle");
    assert_eq!(element(&rt, "review-composer").role, "region");
    rt.set_viewport((800., 620.), 1.);
    advance(&mut rt, 0.3);
    click(&mut rt, "pending-review-toggle");
    assert!(element(&rt, "diff").visible[3] >= 100.);
    click(&mut rt, "review-tab-0");
    click(&mut rt, "review-tab-1");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Keep this context.") && e.visible[3] > 0.)
    );
    click(&mut rt, "remove-pending-review-0");
    assert!(!element(&rt, "review-submit").focusable);
    assert!(element(&rt, "review-summary-input").focused);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("review-composer").is_none());
    assert!(
        element(&rt, "review-composer-toggle").focused,
        "focused after close: {:?}",
        rt.elements().iter().find(|e| e.focused).map(|e| &e.path)
    );
    assert_no_write(&mut rt);
}

#[test]
fn review_and_conversation_editors_stay_in_their_own_columns_and_retain_their_drafts() {
    let mut rt = design_runtime("review", (800., 620.));
    assert!(rt.find("review-split-right").is_none());
    rt.set_viewport((1280., 1000.), 1.);
    advance(&mut rt, 0.4);
    click(&mut rt, "review-split-right");
    advance(&mut rt, 0.3);
    for key in [
        "review-split-right",
        "back-to-session",
        "split-toggle-orientation",
        "review-file-list",
    ] {
        assert!(rt.find(key).is_none(), "{key}");
    }
    click(&mut rt, "review-nav-toggle");
    fill(&mut rt, "review-file-search", "composer.rs");
    click(&mut rt, "review-file-src/composer.rs");
    click(&mut rt, "review-nav-toggle");
    fill(&mut rt, "live-draft-0", "The next conversation turn");
    click(&mut rt, "review-composer-toggle");
    fill(&mut rt, "review-summary-input", "Only send this to the PR");
    for (width, ratio) in [(1280., 0.5), (1100., 0.25), (1100., 0.75)] {
        rt.update(|s, _| crate::live::live_mut(s).split.ratio = ratio);
        rt.set_viewport((width, 840.), 1.);
        advance(&mut rt, 0.3);
        let divider = element(&rt, "split-divider").rect;
        for key in ["message-composer", "send", "live-draft-0"] {
            let field = element(&rt, key);
            assert!(
                field.rect[0] + field.rect[2] <= divider[0]
                    && field.visible[2] >= field.rect[2] - 1.,
                "{field:?}"
            );
        }
        for key in ["review-summary-input", "review-submit", "review-refresh"] {
            let field = element(&rt, key);
            assert!(
                field.rect[0] > divider[0] && field.visible[2] >= field.rect[2] - 1.,
                "{field:?}"
            );
        }
    }
    assert_eq!(
        element(&rt, "live-draft-0").text.as_deref(),
        Some("The next conversation turn")
    );
    assert_eq!(
        element(&rt, "review-summary-input").text.as_deref(),
        Some("Only send this to the PR")
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("review-composer").is_none());
    assert!(element(&rt, "review-composer-toggle").focused);
    click(&mut rt, "split-close");
    assert!(rt.find("review-header").is_none());
    assert!(element(&rt, "live-draft-0").focused);
    assert_no_write(&mut rt);
}

#[test]
fn expanding_a_review_and_returning_keeps_the_comment_and_split_deck() {
    use crate::{
        live::{live, live_mut},
        split::{self, SplitOrientation},
    };
    let mut rt = design_runtime("review", (1280., 1000.));
    click(&mut rt, "review-split-right");
    rt.update(|s, tx| {
        split::open_session(s, 1, SplitOrientation::Vertical);
        split::open_review(s, tx);
        live_mut(s).split.ratio = 0.56;
    });
    advance(&mut rt, 0.3);
    let deck = live(&rt.state).split.deck.clone();
    assert_eq!(deck.len(), 2);
    fill(&mut rt, "live-draft-1", "Next turn in this thread");
    let gutter = "df0.o2/gutter/plus";
    let (x, y) = rt.find(gutter).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    click(&mut rt, gutter);
    fill(&mut rt, "review-line-input", "Check this change");
    click(&mut rt, "review-expand");
    advance(&mut rt, 0.3);
    assert!(rt.find("split-workspace").is_none());
    assert!(rt.find("review-split-right").is_none());
    assert!(rt.find("review-file-list").is_some());
    assert_eq!(
        element(&rt, "nav-pull-requests").description.as_deref(),
        Some("Back to split")
    );
    assert!(element(&rt, "review-line-input").focused);
    rt.paste(" again");
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-pull-requests");
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.split.deck, deck);
    assert_eq!(l.split.ratio, 0.56);
    assert_eq!(l.app.selected, Some(1));
    assert_eq!(
        element(&rt, "live-draft-1").text.as_deref(),
        Some("Next turn in this thread")
    );
    assert_eq!(
        element(&rt, "review-line-input").text.as_deref(),
        Some("Check this change again")
    );
    assert!(element(&rt, "review-line-input").focused);
    assert_no_write(&mut rt);
}

#[test]
fn a_compact_stack_skips_a_parked_review_and_restores_its_editor_when_wide() {
    use crate::{
        live::live,
        split::{self, SecondaryPane, SplitOrientation},
    };
    let mut rt = design_runtime("review", (1280., 900.));
    click(&mut rt, "review-split-right");
    click(&mut rt, "review-composer-toggle");
    fill(&mut rt, "review-summary-input", "Ready for the next pass");
    rt.update(|s, _| split::open_session(s, 1, SplitOrientation::Horizontal));
    advance(&mut rt, 0.3);
    rt.set_viewport((800., 620.), 1.);
    advance(&mut rt, 0.3);
    assert!(rt.find("split-switcher-trigger").is_none());
    rt.update(crate::overview::open);
    advance(&mut rt, 0.3);
    click(&mut rt, "split-switcher-trigger");
    assert!(rt.find("split-switcher-2").is_some());
    assert!(rt.find("split-switcher-3").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    let rotate = |rt: &mut Runtime<Workspace>, key_char| {
        key(
            rt,
            Key::Command(key_char),
            Mods {
                cmd: true,
                alt: true,
                ..Default::default()
            },
        );
        advance(rt, 0.3);
        assert!(rt.find("split-bottom-pane").is_some());
        assert_eq!(live(&rt.state).app.selected, Some(0));
    };
    rotate(&mut rt, ']');
    assert_eq!(live(&rt.state).secondary_session(), Some(1));
    rotate(&mut rt, '[');
    assert!(rt.find("overview-search").is_some());
    rotate(&mut rt, ']');
    click(&mut rt, "split-close");
    assert_eq!(
        live(&rt.state).split.visible_secondary(),
        Some(&SecondaryPane::Overview)
    );
    assert!(rt.find("split-switcher-trigger").is_none());
    rt.set_viewport((1280., 900.), 1.);
    advance(&mut rt, 0.3);
    click(&mut rt, "split-switcher-trigger");
    click(&mut rt, "split-switcher-2");
    advance(&mut rt, 0.3);
    assert!(rt.find("split-right-pane").is_some());
    let editor = element(&rt, "review-summary-input");
    assert!(editor.focused);
    assert_eq!(editor.text.as_deref(), Some("Ready for the next pass"));
    assert_no_write(&mut rt);
}

#[test]
fn a_hidden_split_retains_a_line_comment_until_the_review_head_changes() {
    let mut rt = design_runtime("review", (1280., 1000.));
    click(&mut rt, "review-split-right");
    advance(&mut rt, 0.3);
    let gutter = "df0.o2/gutter/plus";
    let (x, y) = rt.find(gutter).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    click(&mut rt, gutter);
    fill(&mut rt, "review-line-input", "Still drafting on this line");
    for changed in [false, true] {
        rt.set_viewport((800., 620.), 1.);
        advance(&mut rt, 0.4);
        assert!(rt.find("review-header").is_none());
        if changed {
            rt.update(|s, _| {
                let l = crate::live::live_mut(s);
                let review = l
                    .app
                    .services
                    .reviews
                    .get_mut(l.panels.review.as_ref().unwrap())
                    .unwrap();
                let mut details = review.details().unwrap().clone();
                details.head_ref_oid = "f".repeat(40);
                review.set_details(details);
                l.app.services.revision += 1;
            });
        }
        rt.set_viewport((1280., 1000.), 1.);
        advance(&mut rt, 0.4);
        if changed {
            assert!(rt.find("review-line-input").is_none());
        } else {
            assert_eq!(
                element(&rt, "review-line-input").text.as_deref(),
                Some("Still drafting on this line")
            );
        }
    }
    assert_no_write(&mut rt);
}

#[test]
fn changed_head_invalidates_a_mounted_summary_and_its_submit_button() {
    let mut rt = design_runtime("review", (800., 620.));
    click(&mut rt, "review-composer-toggle");
    fill(&mut rt, "review-summary-input", "For the original head");
    let (x, y) = rt.find("review-submit").unwrap();
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let key = l.panels.review.clone().unwrap();
        let r = l.app.services.reviews.get_mut(&key).unwrap();
        let mut details = r.details().unwrap().clone();
        details.head_ref_oid = "c".repeat(40);
        r.set_details(details);
        l.app.services.revision += 1;
    });
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(&mut rt, 0.3);
    assert!(rt.find("review-submit").is_none());
    click(&mut rt, "review-composer-toggle");
    assert!(!element(&rt, "review-submit").focusable);
    assert_no_write(&mut rt);
}

#[test]
fn pr_files_promotes_the_patch_without_losing_an_unqueued_comment() {
    let mut rt = design_runtime("pr-inbox", (1280., 1000.));
    click(&mut rt, "nav-pull-requests");
    click(&mut rt, "pr-tab-files");
    click(&mut rt, "overview-preview-open");
    advance(&mut rt, 0.3);
    assert!(element(&rt, "review-tab-1").item_selected);
    let gutter = "df0.o2/gutter/plus";
    let (x, y) = rt.find(gutter).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    click(&mut rt, gutter);
    fill(
        &mut rt,
        "review-line-input",
        "Keep this draft attached to the old line.",
    );
    click(&mut rt, "nav-pull-requests");
    advance(&mut rt, 0.3);
    assert!(rt.find("pr-diff").is_some());
    assert!(rt.find("review-line-input").is_none());
    click(&mut rt, "overview-preview-file-src/composer.rs");
    click(&mut rt, "overview-preview-file-src/workspace.rs");
    click(&mut rt, "overview-preview-open");
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "review-line-input").text.as_deref(),
        Some("Keep this draft attached to the old line.")
    );
    assert_no_write(&mut rt);
}

#[test]
fn unqueued_line_comment_and_file_search_follow_their_pr_across_reviews() {
    use crate::live::{live, live_mut};
    let mut rt = design_runtime("review", (1280., 1000.));
    fill(&mut rt, "review-file-search", "workspace.rs");
    let gutter = "df0.o2/gutter/plus";
    let (x, y) = rt.find(gutter).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    click(&mut rt, gutter);
    fill(&mut rt, "review-line-input", "Only on the original line");
    let first = live(&rt.state).panels.review.clone().unwrap();
    click(&mut rt, "nav-pull-requests");
    advance(&mut rt, 0.2);
    for changed in [false, true] {
        rt.update(|s, _| {
            crate::panels::open_review(
                s,
                first.0.clone(),
                "https://github.com/example/repo/pull/2".into(),
            )
        });
        advance(&mut rt, 0.2);
        assert!(rt.find("review-line-input").is_none());
        rt.update(|s, _| {
            if changed {
                let services = &mut live_mut(s).app.services;
                let r = services.reviews.get_mut(&first).unwrap();
                let mut details = r.details().unwrap().clone();
                details.head_ref_oid = "d".repeat(40);
                r.set_details(details);
                services.revision += 1;
            }
            crate::panels::open_review(s, first.0.clone(), first.1.clone());
        });
        advance(&mut rt, 0.3);
        assert_eq!(
            element(&rt, "review-file-search").text.as_deref(),
            Some("workspace.rs")
        );
        if changed {
            assert!(rt.find("review-line-input").is_none());
        } else {
            assert_eq!(
                element(&rt, "review-line-input").text.as_deref(),
                Some("Only on the original line")
            );
        }
    }
    assert_no_write(&mut rt);
}

#[test]
fn navigating_to_another_pr_on_the_same_head_separates_summary_drafts() {
    let mut rt = design_runtime("review", (800., 620.));
    click(&mut rt, "review-composer-toggle");
    fill(&mut rt, "review-summary-input", "Only the first PR");
    let first = crate::live::live(&rt.state).panels.review.clone().unwrap();
    let second = (
        first.0.clone(),
        "https://github.com/example/repo/pull/2".to_owned(),
    );
    rt.update(|s, _| {
        let services = &mut crate::live::live_mut(s).app.services;
        let mut details = services.reviews[&first].details().unwrap().clone();
        details.pull_request.url.clone_from(&second.1);
        details.pull_request.number = 2;
        services
            .reviews
            .entry(second.clone())
            .or_default()
            .set_details(details);
        crate::panels::open_review(s, second.0.clone(), second.1.clone());
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("review-summary-input").is_none());
    click(&mut rt, "review-composer-toggle");
    assert!(!element(&rt, "review-submit").focusable);
    fill(&mut rt, "review-summary-input", "Only the second PR");
    let services = &crate::live::live(&rt.state).app.services;
    assert_eq!(services.reviews[&first].draft.body, "Only the first PR");
    assert_eq!(services.reviews[&second].draft.body, "Only the second PR");
    assert_no_write(&mut rt);
}

#[test]
fn gutter_comments_batch_on_both_sides_and_retry_with_the_summary_intact() {
    let mut rt = design_runtime("review", (1440.0, 1000.0));
    for (gutter, body) in [
        ("df0.o2/gutter/plus", "Keep the old behavior."),
        ("df0.n2/line/gutter/plus", "Cover the new behavior."),
    ] {
        let (x, y) = rt.find(gutter).unwrap();
        rt.pointer_move(x, y);
        advance(&mut rt, 0.2);
        click(&mut rt, gutter);
        assert!(
            rt.find("review-line-input").is_some(),
            "gutter {gutter} at ({x}, {y}) picked {:?}",
            rt.element_at(x, y)
        );
        fill(&mut rt, "review-line-input", body);
        click(&mut rt, "review-queue-line");
    }
    assert_eq!(
        element(&rt, "review-composer-toggle").label.as_deref(),
        Some("Review (2)")
    );
    click(&mut rt, "review-tab-0");
    click(&mut rt, "review-composer-toggle");
    click(&mut rt, "review-event-RequestChanges");
    assert!(!element(&rt, "review-submit").focusable);
    fill(
        &mut rt,
        "review-summary-input",
        "Please address both cases.",
    );
    click(&mut rt, "review-submit");
    let (id, GitHubReviewWrite::Submit(draft)) = write_request(&mut rt) else {
        panic!("expected review")
    };
    assert_eq!(draft.event, GitHubReviewEvent::RequestChanges);
    assert_eq!(draft.body, "Please address both cases.");
    assert_eq!(draft.comments.len(), 2);
    for (c, side) in draft
        .comments
        .iter()
        .zip([GitHubDiffSide::Left, GitHubDiffSide::Right])
    {
        assert_eq!(c.path, "src/workspace.rs");
        assert_eq!((c.line, c.side), (2, side));
    }
    assert!(!element(&rt, "review-composer-toggle").focusable);
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .apply(Event::Completed(id, Err("Offline".into())))
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "review-composer-toggle");
    click(&mut rt, "review-submit");
    let (_, GitHubReviewWrite::Submit(retry)) = write_request(&mut rt) else {
        panic!("expected retry")
    };
    assert_eq!(retry, draft);
}

#[test]
fn reply_resolve_and_reopen_a_thread_at_its_diff_location() {
    let mut rt = design_runtime("review", (800.0, 620.0));
    click(&mut rt, "thread-reply-thread-0");
    advance(&mut rt, 0.3);
    let input = element(&rt, "thread-reply-input");
    assert!(input.visible[3] >= input.rect[3] - 1.0);
    fill(&mut rt, "thread-reply-input", "Addressed in this revision.");
    click(&mut rt, "thread-reply-submit");
    let (id, GitHubReviewWrite::Reply { thread_id, body }) = write_request(&mut rt) else {
        panic!("expected reply")
    };
    assert_eq!(thread_id, "thread-0");
    assert_eq!(body, "Addressed in this revision.");
    let reply = serde_json::from_value(serde_json::json!({"id":"new-comment","url":"https://git.example.com/team/repo/pull/3","body":body,"createdAt":"2026-01-01T00:00:00Z"})).unwrap();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().apply(Event::Completed(
            id,
            Ok(Reply::Task(TaskReply::ReviewWritten(
                GitHubReviewWriteResult::Replied(reply),
            ))),
        ))
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("select-comment-new-comment").is_some());
    for resolve in [true, false] {
        if !resolve {
            reveal(&mut rt, "thread-thread-0");
            click(&mut rt, "thread-thread-0");
        }
        reveal(&mut rt, "thread-resolve-thread-0");
        click(&mut rt, "thread-resolve-thread-0");
        let (
            id,
            GitHubReviewWrite::SetResolved {
                thread_id,
                resolved,
            },
        ) = write_request(&mut rt)
        else {
            panic!("expected resolution")
        };
        assert_eq!(thread_id, "thread-0");
        assert_eq!(resolved, resolve);
        rt.update(|s, _| {
            s.live.as_mut().unwrap().apply(Event::Completed(
                id,
                Ok(Reply::Task(TaskReply::ReviewWritten(
                    GitHubReviewWriteResult::Resolution {
                        resolved,
                        can_resolve: !resolved,
                        can_unresolve: resolved,
                    },
                ))),
            ))
        });
        advance(&mut rt, 0.2);
    }
}
