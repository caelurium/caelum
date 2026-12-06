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
