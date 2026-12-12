use super::*;
use caelum_core::application::{Command, Event, Reply, Task, TaskReply};

fn diff_offset(rt: &Runtime<Workspace>) -> f32 {
    let elements = rt.elements();
    let view = elements
        .iter()
        .find(|e| e.path.ends_with("/diff/scroll") && !e.exiting)
        .unwrap();
    let rows = elements
        .iter()
        .find(|e| e.path.ends_with("/diff/scroll/rows") && !e.exiting)
        .unwrap();
    rows.scrolled[1] - view.scrolled[1]
}

fn find_changed_file(rt: &mut Runtime<Workspace>) {
    key(
        rt,
        Key::Command('f'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(rt, 0.2);
    assert!(element(rt, "review-file-search").focused);
    assert!(rt.find("session-search").is_none());
}

fn selected_file(rt: &Runtime<Workspace>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.path.contains("review-file-list") && e.item_selected)
        .and_then(|e| e.label)
}

#[test]
fn file_search_browses_without_moving_the_patch_and_opens_the_highlighted_path() {
    for split in [false, true] {
        let mut rt = design_runtime("review", if split { (1280., 840.) } else { (800., 620.) });
        if split {
            click(&mut rt, "review-split-right");
        } else {
            click(&mut rt, "review-nav-toggle");
        }
        advance(&mut rt, 0.2);
        assert!(rt.find("review-file-search").is_none());
        find_changed_file(&mut rt);
        let before = diff_offset(&rt);
        fill(&mut rt, "review-file-search", "renamed INPUT");
        assert_eq!(selected_file(&rt).as_deref(), Some("src/composer.rs"));
        click(&mut rt, "review-file-search-clear");
        assert!(element(&rt, "review-file-search").focused);
        rt.paste("CORE session_");
        advance(&mut rt, 0.2);
        for _ in 0..6 {
            key(&mut rt, Key::Down, Mods::default());
        }
        advance(&mut rt, 0.2);
        assert_eq!(
            selected_file(&rt).as_deref(),
            Some("crates/core/src/session_6.rs")
        );
        let row = element(&rt, "review-file-crates/core/src/session_6.rs");
        assert!(row.visible[3] >= row.rect[3] - 1., "{row:?}");
        assert!((diff_offset(&rt) - before).abs() < 1.);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert!(element(&rt, "diff").focused);
        assert!(diff_offset(&rt) > 1000.);
        let opened = diff_offset(&rt);
        find_changed_file(&mut rt);
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, "review-file-search").text.as_deref(), Some(""));
        assert!((diff_offset(&rt) - opened).abs() < 1.);
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, "diff").focused);
    }
}

#[test]
fn a_refresh_cannot_redirect_enter_to_a_different_changed_file() {
    let mut rt = design_runtime("review", (800., 620.));
    fill(&mut rt, "review-file-search", "core session_");
    key(&mut rt, Key::Down, Mods::default());
    advance(&mut rt, 0.2);
    let selected = selected_file(&rt).unwrap();
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let review = l
            .app
            .services
            .reviews
            .get_mut(l.panels.review.as_ref().unwrap())
            .unwrap();
        let mut files = review.files().to_vec();
        files.retain(|f| f.path != selected);
        crate::evaluation::seed_review_files(review, files, None);
        l.app.services.revision += 1;
    });
    advance(&mut rt, 0.2);
    let before = diff_offset(&rt);
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "review-file-search").focused);
    assert!((diff_offset(&rt) - before).abs() < 1.);
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "diff").focused);
    assert!(diff_offset(&rt) > before);
}

#[test]
fn expanding_a_scrolled_diff_and_escaping_restores_the_same_place() {
    let mut rt = design_runtime("overview-cached", (1280., 840.));
    click(&mut rt, "review-tab-1");
    click(&mut rt, "review-split-right");
    advance(&mut rt, 0.3);
    rt.update(|_, tx| tx.scroll_to_y("diff/scroll", 1000.));
    advance(&mut rt, 0.3);
    let before = diff_offset(&rt);
    assert!(before > 900.);
    click(&mut rt, "review-expand");
    advance(&mut rt, 0.3);
    assert!((diff_offset(&rt) - before).abs() < 1.);
    assert!(element(&rt, "diff").focused);
    rt.update(|_, tx| tx.scroll_to_y("diff/scroll", 550.));
    advance(&mut rt, 0.3);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(rt.find("split-right-pane").is_some());
    assert!((diff_offset(&rt) - 550.).abs() < 1.);
    assert!(element(&rt, "diff").focused);
}

#[test]
fn cached_reviews_show_files_without_presenting_old_checks_as_current() {
    for dark in [false, true] {
        let app = spec();
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "overview-cached");
        let mut rt = Runtime::new(state, app.view, (800.0, 620.0), Env::new(dark, 1.0));
        rt.poll = app.poll;
        advance(&mut rt, 0.5);
        assert_eq!(
            element(&rt, "review-cached").text.as_deref(),
            Some("Cached · refreshing")
        );
        for key in [
            "review-merge-box",
            "merge-pull-request",
            "set-auto-merge",
            "review-check-summary",
        ] {
            assert!(rt.find(key).is_none(), "{key}");
        }

        rt.update(|s, _| s.inspector.set_open(true));
        advance(&mut rt, 0.3);
        for key in ["review-cached", "review-refresh", "review-github"] {
            let e = element(&rt, key);
            assert!(e.visible[2] >= e.rect[2] - 1.0, "{key}: {e:?}");
        }
        rt.update(|s, _| s.inspector.set_open(false));
        click(&mut rt, "review-tab-1");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.path.ends_with("/diff/scroll") && !e.exiting)
        );
        rt.update(|_, tx| tx.scroll_to_y("diff/scroll", 1000.0));
        advance(&mut rt, 0.3);
        let before = diff_offset(&rt);
        assert!(before > 900.0);

        rt.update(|s, _| {
            let l = s.live.as_mut().unwrap();
            let owner = l.panels.review.clone().unwrap();
            let details = l.app.services.reviews[&owner].details().cloned().unwrap();
            let request = l
                .app
                .commands()
                .into_iter()
                .find(|(_, c)| matches!(c, Command::Task(Task::Details { .. })))
                .unwrap()
                .0;
            l.apply(Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::Details(Box::new(details)))),
            ));
        });
        advance(&mut rt, 0.3);
        assert!((diff_offset(&rt) - before).abs() < 1.0);
        assert!(rt.find("review-cached").is_none());
        click(&mut rt, "review-tab-0");
        assert!(element(&rt, "merge-pull-request").focusable);
        assert!(rt.find("review-check-summary").is_some());
    }
}

#[test]
fn failed_background_refresh_leaves_a_quiet_cached_review_and_readable_diff() {
    let mut rt = design_runtime("overview-cached", (800.0, 620.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let request = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Task(Task::Details { .. })))
            .unwrap()
            .0;
        l.apply(Event::Completed(
            request,
            Err("GitHub is unavailable".into()),
        ));
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "review-cached").text.as_deref(),
        Some("Cached")
    );
    assert!(rt.find("merge-pull-request").is_none());
    click(&mut rt, "review-tab-1");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.ends_with("/diff/scroll") && !e.exiting)
    );
    assert!(element(&rt, "review-refresh").focusable);
}
