//! Offline pull-request, merge and feedback scenes.
use crate::Workspace;
use serde_json::json;

pub(super) fn scene(state: &mut Workspace, name: &str) {
    if matches!(
        name.strip_prefix("vercel-").unwrap_or(name),
        "pr-inbox" | "pr-inbox-blocked" | "pr-worktree"
    ) {
        inbox(state, name);
        return;
    }
    if name == "review-threads" {
        scene(state, "review");
        let l = state.live.as_mut().unwrap();
        let key = l.panels.review.clone().unwrap();
        let review = l.app.services.reviews.get_mut(&key).unwrap();
        let path = "apps/desktop/src/panels/review/threads/a_very_long_nested_module_name_for_file_list_truncation.rs";
        let hunk = "@@ -18,7 +18,9 @@\n pub fn restore(session: &mut Session) {\n-    session.reset();\n+    session.restore_draft();\n+    session.restore_reading_position();\n     session.focus();\n }";
        let mut files = review.files().to_vec();
        files[0].path = path.into();
        files[0].patch = Some(hunk.into());
        files[0].additions = 3;
        files[0].deletions = 1;
        review.threads = (0..3)
            .map(|n| {
                serde_json::from_value(json!({
                    "id":format!("thread-{n}"), "path":path, "line":20+n,
                    "originalLine":20+n, "diffSide":"RIGHT", "isResolved":false,
                    "isOutdated":n==2, "viewerCanReply":true,
                    "viewerCanResolve":true, "viewerCanUnresolve":false,
                    "comments":[{
                        "id":format!("thread-comment-{n}"),
                        "body":"Keep the review context beside the changed line.",
                        "url":key.1, "author":{"login":if n==0 {"reviewer-with-a-long-handle"} else {"maintainer"}},
                        "createdAt":"2026-11-07T10:00:00Z", "diffHunk":hunk
                    }]
                }))
                .unwrap()
            })
            .collect();
        review.selected_comments.clear();
        let next = review.next_page();
        seed_review_files(review, files, next);
        l.panels.review_view.tab = 1;
        l.app.services.revision += 1;
        return;
    }
    if name == "overview-cached" {
        scene(state, "overview");
        let l = state.live.as_mut().unwrap();
        let (project, url) = l.panels.review.clone().unwrap();
        let review = l
            .app
            .services
            .reviews
            .get_mut(&(project.clone(), url.clone()))
            .unwrap();
        let details = review.details().cloned().unwrap();
        let cached = caelum_core::github::CachedReview {
            files: Some(caelum_protocol::GitHubPullRequestFiles {
                files: review.files().to_vec(),
                base_oid: details.base_ref_oid.clone(),
                next_page: None,
            }),
            details,
        };
        review.clear_details();
        l.app.services.refresh_review(&project, &url);
        l.app.task(caelum_core::application::Task::ReviewCache {
            project: project.clone(),
            url: url.clone(),
        });
        let request = l
            .app
            .commands()
            .into_iter()
            .find(|(_, command)| {
                matches!(
                    command,
                    caelum_core::application::Command::Task(
                        caelum_core::application::Task::ReviewCache { .. }
                    )
                )
            })
            .unwrap()
            .0;
        l.apply(caelum_core::application::Event::Completed(
            request,
            Ok(caelum_core::application::Reply::Task(
                caelum_core::application::TaskReply::ReviewCache(Some(Box::new(cached))),
            )),
        ));
        l.app
            .task(caelum_core::application::Task::Details { project, url });
        return;
    }
    if matches!(name, "overview-long" | "overview-stale") {
        scene(state, "overview-blocked");
        let l = state.live.as_mut().unwrap();
        let owner = l.panels.review.as_ref().unwrap();
        let review = l.app.services.reviews.get_mut(owner).unwrap();
        if name == "overview-stale" {
            review.error = Some("GitHub is unavailable. Showing the last loaded review.".into());
        } else {
            let mut details = review.details().cloned().unwrap();
            details.pull_request.title = "Keep navigation, drafts and review context consistent across multiple projects and linked worktrees".into();
            details.head_ref_name =
                "feature/preserve-session-context-during-background-review-refresh".into();
            details.pull_request.base_ref_name =
                "release/native-workspace-and-provider-parity".into();
            details.body = (1..=12)
                .map(|i| format!("### Review area {i}\n\nPreserve the selected session, its draft and reading position while background changes arrive. Keep long branch names readable and make failed checks easy to find before reviewing the description.\n\n- Keep each response with its requesting checkout.\n- Restore the selected file after refreshing a review.\n\n"))
                .collect();
            review.set_details(details);
        }
        l.app.services.revision += 1;
        return;
    }
    let l = state.live.as_mut().unwrap();
    let project = "/projects/caelum";
    let feedback = name == "session-review-feedback";
    let url = if feedback {
        "https://github.com/example/caelum/pull/95"
    } else {
        "https://github.com/caelurium/caelum/pull/95"
    };
    let review = l
        .app
        .services
        .reviews
        .entry((project.into(), url.into()))
        .or_default();
    let mut details: caelum_protocol::GitHubPullRequestDetails = serde_json::from_value(json!({"number":95,"title":"Restore native workspace parity","url":url,"isDraft":false,"body":"Native composer, continuous review and durable session workflows.","state":"OPEN","author":{"login":"ch55secake"},"baseRefName":"feat/rune-design-parity","headRefName":"feat/rune-native-cutover","headRefOid":"a".repeat(40),"mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","additions":34,"deletions":8,"changedFiles":3,"reviewDecision":"APPROVED","statusCheckRollup":[{"__typename":"CheckRun","name":"Native interactions","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"https://github.com/caelurium/caelum/actions","startedAt":"2026-11-07T10:00:00Z","completedAt":"2026-11-07T10:02:43Z"},{"__typename":"StatusContext","context":"Provider adapters","state":"SUCCESS","targetUrl":"https://github.com/caelurium/caelum/actions"}]})).unwrap();
    let mut files = vec![
        caelum_protocol::GitHubPullRequestFile {path:"src/workspace.rs".into(),status:"modified".into(),previous_path:None,additions:3,deletions:1,patch:Some("@@ -1,4 +1,6 @@\n pub fn restore(session: &mut Session) {\n-    session.reset();\n+    session.restore_draft();\n+    session.restore_reading_position();\n+    session.focus();\n }\n ".into())},
        caelum_protocol::GitHubPullRequestFile {path:"src/composer.rs".into(),status:"renamed".into(),previous_path:Some("src/input.rs".into()),additions:1,deletions:1,patch:Some("@@ -1 +1 @@\n-const HEIGHT: f32 = 56.0;\n+const MAX_HEIGHT: f32 = 180.0;".into())},
        caelum_protocol::GitHubPullRequestFile {path:"assets/icon.png".into(),status:"modified".into(),previous_path:None,additions:0,deletions:0,patch:None}
    ];
    details.base_ref_oid = "b".repeat(40);
    review.threads = (0..2)
        .map(|n| {
            serde_json::from_value(json!({
        "id":format!("thread-{n}"), "path":"src/workspace.rs", "line":n+2, "originalLine":n+2,
        "diffSide":"RIGHT", "isResolved":n==1, "isOutdated":false,
        "viewerCanReply":true, "viewerCanResolve":n==0, "viewerCanUnresolve":n==1,
        "comments":[{"id":format!("comment-{n}"), "body":if n==0 {
            "Keep newer navigation intact while a restore is pending."
        } else {"Reading position now survives refresh. Looks good."},
        "url":url, "author":{"login":"reviewer"}, "createdAt":"2026-11-07T10:00:00Z"}]
    })).unwrap()
        })
        .collect();
    for n in 0..9 {
        files.push(caelum_protocol::GitHubPullRequestFile {
            path: format!("crates/core/src/session_{n}.rs"),
            status: "modified".into(),
            previous_path: None,
            additions: 24,
            deletions: 24,
            patch: Some(format!(
                "@@ -1,24 +1,24 @@\n{}",
                (0..24)
                    .map(|i| format!(
                        "-    restore_slot({i});\n+    restore_owned_slot(session, {i});\n"
                    ))
                    .collect::<String>()
            )),
        });
    }
    details.changed_files = files.len() as u64;
    let comments = [
        "The two-tab review flow is much easier to navigate. Please keep inline feedback visible beside each changed line.",
        "I checked the compact layout. The destination session should stay visible when selecting feedback.",
        "The default patch previews are helpful. Collapsing a patch should survive the next output event.",
        "Keyboard navigation should return to the model search after moving through favourites.",
    ];
    review.discussion = comments.iter().enumerate().map(|(n, body)| serde_json::from_value(json!({"id":format!("discussion-{n}"),"body":body,"url":url,"author":{"login":if n%2==0 {"reviewer"} else {"maintainer"}},"createdAt":"2026-11-07T10:00:00Z","state":null,"diffHunk":null})).unwrap()).collect();
    review.selected_comments.insert("comment-0".into());
    if name.starts_with("overview") {
        review.selected_comments.clear();
        details.body = "## A calmer native workspace\n\nThis follow-up brings the review and conversation surfaces back together, while keeping each session's **draft, attachments and reading position** independent.\n\n### What changed\n\n- A focused worktree form with a searchable starting branch\n- Compact background commands with a full output reader\n- Content-sized user messages and temporary archive Undo\n\n### Review notes\n\nUse the files tab to review the shared Rust changes, then select feedback to send to the current session.".into();
        if name == "overview-empty" {
            details.body.clear();
            details.status_check_rollup = Some(Vec::new());
            review.discussion.clear();
            review.reviews.clear();
            review.threads.clear();
        }
        if name == "overview-blocked" {
            details.merge_state_status = "BLOCKED".into();
            details.pull_request.review_decision = Some("CHANGES_REQUESTED".into());
            details.status_check_rollup = Some(serde_json::from_value(json!([
                {"__typename":"CheckRun","name":"Previous build","status":"COMPLETED","conclusion":"CANCELLED","detailsUrl":"https://github.com/caelurium/caelum/actions/runs/40"},
                {"__typename":"CheckRun","name":"Build native desktop / aarch64-apple-darwin","status":"COMPLETED","conclusion":"FAILURE","detailsUrl":"https://github.com/caelurium/caelum/actions/runs/41/job/12","startedAt":"2026-11-07T10:00:00Z","completedAt":"2026-11-07T10:02:43Z"},
                {"__typename":"CheckRun","name":"Core regression tests","status":"IN_PROGRESS","conclusion":null,"detailsUrl":url},
                {"__typename":"CheckRun","name":"Formatting and static analysis","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":url}
            ])).unwrap());
        }
        if name == "overview-image" {
            let source = format!(
                "https://raw.githubusercontent.com/caelurium/caelum/{}/apps/desktop/assets/home/backgrounds/starry-columns.jpg",
                details.head_ref_oid
            );
            let image = caelum_core::application::Attachment::image(
                "starry-columns.jpg".into(),
                crate::home::backgrounds::bytes("starry-columns", true),
            )
            .unwrap();
            l.app
                .services
                .images
                .insert((project.into(), source.clone()), image.content);
            details.pull_request.title = "Add background presets to the desktop workspace".into();
            details.pull_request.base_ref_name = "main".into();
            details.head_ref_name = "feat/home-backgrounds".into();
            details.body = format!(
                "## Description\n\nChoose a background for **Home** in [Appearance](docs/desktop.md#appearance-and-window-lifecycle). The selection follows the workspace across restarts.\n\n![Starry Columns background]({source})\n\n### What changed\n\n- Preview each scene before applying it.\n- Remember the selected background independently of the theme."
            );
            details.pull_request.review_decision = None;
            details.merge_state_status = "UNSTABLE".into();
            details.status_check_rollup.as_mut().unwrap().push(serde_json::from_value(json!({
                "__typename": "CheckRun", "name":"Previous build", "status":"COMPLETED",
                "conclusion":"CANCELLED", "detailsUrl":"https://github.com/caelurium/caelum/actions/runs/40"
            })).unwrap());
        }
    }
    if name.starts_with("merge-") {
        review.selected_comments.clear();
        details.body = "A focused native workspace refinement, ready for review.".into();
        match name {
            "merge-blocked" | "merge-auto-enabled" | "merge-auto-error" => {
                details.merge_state_status = "BLOCKED".into();
                details.pull_request.review_decision = Some("REVIEW_REQUIRED".into());
                if name == "merge-auto-enabled" {
                    details.auto_merge_request = Some(caelum_protocol::GitHubAutoMergeRequest {
                        merge_method: caelum_protocol::GitHubMergeMethod::Squash,
                    });
                }
            }
            "merge-pending" => {
                details.merge_state_status = "UNKNOWN".into();
                details.mergeable = "UNKNOWN".into();
                details.status_check_rollup = None;
            }
            "merge-conflicts" => {
                details.merge_state_status = "DIRTY".into();
                details.mergeable = "CONFLICTING".into();
            }
            "merge-behind" => details.merge_state_status = "BEHIND".into(),
            "merge-draft" => details.pull_request.is_draft = true,
            "merge-merged" => details.state = "MERGED".into(),
            "merge-closed" => details.state = "CLOSED".into(),
            _ => {}
        }
    }
    if feedback {
        details.pull_request.title = "Refine session navigation".into();
        details.pull_request.base_ref_name = "main".into();
        details.pull_request.review_decision = Some("CHANGES_REQUESTED".into());
        details.head_ref_name = "feat/session-navigation".into();
        details.merge_state_status = "BLOCKED".into();
    }
    review.set_details(details);
    seed_review_files(review, files, None);
    for kind in ["Discussion", "Reviews", "Threads"] {
        review.cursors.insert(kind.into(), None);
    }
    l.app.sessions[0].remote_id = Some("fixture".into());
    l.app
        .services
        .checkouts
        .get_mut(project)
        .unwrap()
        .pull_requests = vec![review.details().unwrap().pull_request.clone()];
    l.app.services.revision += 1;
    if feedback {
        use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
        let details = review.details().unwrap();
        let pr = details.pull_request.clone();
        let branch = details.head_ref_name.clone();
        l.app.sessions[0].details = Some(caelum_protocol::SessionDetails {
            branch: Some(branch.clone()),
            branches: vec![],
            branch_is_current: false,
            changes: None,
        });
        l.app.task(Task::Discover {
            project: project.into(),
            branch: branch.clone(),
        });
        let request = l.app.commands().into_iter().find_map(|(id, command)| {
            matches!(command, Command::Task(Task::Discover { branch: value, .. }) if value == branch)
                .then_some(id)
        }).unwrap();
        l.apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::Discovered(Some(pr)))),
        ));
    } else if name == "mentions" {
        l.sync_editors();
        l.drafts[0].replace_text("Review #9 before sending this draft");
        l.drafts[0].set_caret(9);
        l.drafts[0].focused = true;
    } else {
        crate::panels::open_review(state, project.into(), url.into());
        state.live.as_mut().unwrap().panels.review_view.tab = if name == "checks"
            || name == "discussion"
            || name.starts_with("overview")
            || name.starts_with("merge-")
        {
            0
        } else {
            1
        };
        if name == "review-loading" {
            let l = state.live.as_mut().unwrap();
            let r = l
                .app
                .services
                .reviews
                .get_mut(&(project.into(), url.into()))
                .unwrap();
            r.clear_details();
            l.app.services.revision += 1;
        }
        if matches!(name, "review-error" | "merge-auto-error") {
            let l = state.live.as_mut().unwrap();
            let r = l
                .app
                .services
                .reviews
                .get_mut(&(project.into(), url.into()))
                .unwrap();
            if name == "review-error" {
                r.clear_details();
                r.error =
                    Some("GitHub is unavailable. Check your connection and try again.".into());
            } else {
                r.error = Some(
                    "GitHub request failed: Auto-merge is not enabled for this repository.".into(),
                );
            }
            l.app.services.revision += 1;
        }
        if name != "review-loading" {
            super::finish_fixture_reads(state.live.as_mut().unwrap());
        }
    }
}

pub(super) fn review_inbox(state: &mut Workspace) {
    super::feed::scene(state, "session-feed");
    scene(state, "session-review-feedback");
}

fn inbox(state: &mut Workspace, name: &str) {
    super::feed::scene(state, "session-feed");
    scene(
        state,
        if name.ends_with("-blocked") {
            "overview-blocked"
        } else {
            "overview"
        },
    );
    let l = crate::live::live_mut(state);
    if name.starts_with("vercel-") {
        l.app.preferences.theme_family = "vercel".into();
        l.app.preferences.accent_color = "theme".into();
    }
    l.panels.screen = crate::panels::Screen::Conversation;
    let owner = l.panels.review.take().unwrap();
    let review = l.app.services.reviews.get_mut(&owner).unwrap();
    let mut details = review.details().unwrap().clone();
    details.pull_request.title = "Restore session context on tab switch".into();
    details.pull_request.base_ref_name = "main".into();
    details.head_ref_name = "feat/session-navigation".into();
    details.body = "## Session navigation\n\nSwitching tabs now restores the **draft and reading position** for each session.\n\n### What changed\n\n- Restore the active worktree before focusing the composer.\n- Keep pending review comments with the original branch.\n- Preserve the `Session` scroll anchor during background updates.\n\nSee the [desktop guide](docs/desktop.md) for keyboard shortcuts.".into();
    details.labels.push(caelum_protocol::GitHubLabel {
        name: "desktop".into(),
    });
    details.additions = review.files().iter().map(|f| f.additions).sum();
    details.deletions = review.files().iter().map(|f| f.deletions).sum();
    details.pull_request.summary = Some(caelum_protocol::GitHubPullRequestSummary {
        created_at: "2027-01-11T17:00:00Z".into(),
        updated_at: "2027-01-15T04:00:00Z".into(),
        author: details.author.clone(),
        head_ref_name: details.head_ref_name.clone(),
        additions: details.additions,
        deletions: details.deletions,
        status_check_rollup: details.status_check_rollup.clone(),
    });
    l.app.sessions[0].details =
        (!name.ends_with("-worktree")).then(|| caelum_protocol::SessionDetails {
            branch: Some(details.head_ref_name.clone()),
            branches: vec![],
            branch_is_current: false,
            changes: None,
        });
    l.app
        .services
        .checkouts
        .get_mut(&owner.0)
        .unwrap()
        .pull_requests[0] = details.pull_request.clone();
    review.set_details(details);
    for (name, created, updated, added, removed, draft) in [
        (
            "rune",
            "2027-01-14T18:00:00Z",
            "2027-01-14T19:00:00Z",
            24,
            3,
            false,
        ),
        (
            "tools",
            "2027-01-10T08:00:00Z",
            "2027-01-13T07:00:00Z",
            486,
            24,
            false,
        ),
        (
            "website",
            "2027-01-12T08:00:00Z",
            "2027-01-14T03:00:00Z",
            71,
            15,
            true,
        ),
    ] {
        let path = format!("/projects/{name}");
        let pr = &mut l
            .app
            .services
            .checkouts
            .get_mut(&path)
            .unwrap()
            .pull_requests[0];
        pr.is_draft = draft;
        let summary = pr.summary.as_mut().unwrap();
        summary.created_at = created.into();
        summary.updated_at = updated.into();
        summary.additions = added;
        summary.deletions = removed;
    }
    l.app.services.revision += 1;
}

pub(super) fn large(live: &mut crate::live::Live) {
    let url = "https://github.com/example/evaluation/pull/1";
    let review = live
        .app
        .services
        .reviews
        .entry(("/evaluation".into(), url.into()))
        .or_default();
    review.set_details(serde_json::from_value(json!({"number":1,"title":"Large review workload","url":url,"isDraft":true,"body":"Deterministic, offline review workload.","state":"OPEN","author":null,"baseRefName":"main","headRefName":"evaluation","headRefOid":"a".repeat(40),"mergeable":"UNKNOWN","mergeStateStatus":"UNKNOWN","additions":10000,"deletions":10000,"changedFiles":300,"reviewDecision":null,"statusCheckRollup":[]})).unwrap());
    let files = (0..300)
        .map(|i| caelum_protocol::GitHubPullRequestFile {
            path: format!("src/file-{i}.rs"),
            status: "modified".into(),
            previous_path: None,
            additions: 100,
            deletions: 100,
            patch: Some(format!(
                "@@ -1,100 +1,100 @@\n{}",
                (0..100)
                    .map(|n| format!("-let value_{n} = {n};\n+let value_{n} = {};\n", n + 1))
                    .collect::<String>()
            )),
        })
        .collect();
    seed_review_files(review, files, None);
    let checkout = live
        .app
        .services
        .checkouts
        .entry("/evaluation".into())
        .or_default();
    checkout
        .pull_requests
        .push(review.details().unwrap().pull_request.clone());
}

pub(crate) fn seed_review_files(
    review: &mut caelum_core::application::Review,
    files: Vec<caelum_protocol::GitHubPullRequestFile>,
    next_page: Option<u32>,
) {
    let head = review.head().unwrap().to_owned();
    let base_oid = review.expected_base().unwrap().to_owned();
    assert!(review.apply_file_page(
        &head,
        1,
        caelum_protocol::GitHubPullRequestFiles {
            files,
            base_oid,
            next_page
        }
    ));
}
