mod authoring;
mod composer;
mod files;
mod header;
mod markdown;
mod preview;
mod threads;

pub(super) use authoring::Editor;
pub(super) use authoring::Owner;
pub(crate) use authoring::close as close_editor;
pub(super) use composer::comment_on_line;
pub(super) use composer::inline_editor;
pub(crate) use files::shortcut as review_file_shortcut;
pub(crate) use header::{navigation as review_navigation, repository_number};
pub(crate) use markdown::markdown;
pub(crate) use preview::{ReviewPreview, view as preview_files};
pub(super) use threads::{ThreadLocation, jump_thread, thread_actions, thread_key};

use caelum_core::application::Task;
use caelum_protocol::{GitHubFeedbackKind, GitHubReviewThread};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, CheckboxColors, Kit, ScrollBar};

use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::changes::diff_view;
use super::feedback::{comment_view, thread_view};
use super::{Screen, action, label, scroll};

pub fn open_review(s: &mut Workspace, project: String, url: String) {
    let live = live_mut(s);
    let key = (project.clone(), url.clone());
    let p = &mut live.panels;
    if p.review.as_ref() != Some(&key) {
        let next = p.review_cache.remove(&key).unwrap_or_default();
        let previous_view = std::mem::replace(&mut p.review_view, next);
        if let Some(previous) = p.review.replace(key) {
            p.review_cache.insert(previous, previous_view);
        }
    }
    show_full(live);
    live.app.open_review(project, url);
}

/// An explicit file jump takes precedence over the previous diff offset and filter.
pub(crate) fn reveal_review_file(s: &mut Workspace, path: &str, tx: &mut rune::Tx) {
    let l = live_mut(s);
    let view = &mut l.panels.review_view;
    view.tab = 1;
    view.position = Default::default();
    view.restore = None;
    view.search.clear();
    view.search.focused = false;
    // A preview has loaded the file page, but its diff may not have mounted yet.
    l.sync_panels();
    files::select(s, path, tx);
    tx.scroll_center_in_instant(files::SCROLL, format!("review-file-{path}"));
    tx.focus_when_shown("diff", false);
}

fn show_full(l: &mut crate::live::Live) {
    if l.panels.screen != Screen::Review {
        l.park_visible_reading();
        if l.panels.screen == Screen::Overview {
            l.overview.cover_with_review(l.panels.review_return);
        }
        l.panels.review_return = l.panels.screen;
        l.panels.screen = Screen::Review;
    }
}

pub(crate) fn expand_review(s: &mut Workspace, tx: &mut rune::Tx) {
    let l = live_mut(s);
    if !l.shows_split(l.window_width.get()) || !l.review_in_split() {
        return;
    }
    show_full(l);
    restore_review(s, tx);
}

/// The explicit Back action follows the reviewed branch to its session.
/// Escape just uncovers the original workspace.
pub(crate) fn back_from_review(s: &mut Workspace, tx: &mut rune::Tx) {
    let l = live_mut(s);
    if l.panels.review_return == Screen::Conversation
        && l.app.remote.saved.selected.is_none()
        && !l.split.is_open()
        && let Some(index) = l
            .panels
            .review
            .as_ref()
            .and_then(|(project, url)| l.app.pull_request_session(project, url))
    {
        l.app.select(index);
        l.panels.archived = l.app.sessions[index].archived();
    }
    return_to_workspace(s, tx);
}

pub(super) fn return_to_workspace(s: &mut Workspace, tx: &mut rune::Tx) {
    let l = live_mut(s);
    l.panels.screen = match l.panels.review_return {
        Screen::Conversation if l.app.selected_feed_session().is_none() => Screen::Home,
        screen => screen,
    };
    l.sync_editors();
    if l.shows_split(l.window_width.get()) && l.review_in_split() {
        crate::split::focus_pane(s, crate::split::ActivePane::Secondary);
        restore_review(s, tx);
    } else if crate::overview::active(l) {
        l.overview.resume_list(tx);
    } else {
        l.focus();
    }
}

/// Moving between the full window and a column remounts the diff. Reuse
/// its saved scroll offset and return typing to the same pending comment.
pub(crate) fn restore_review(s: &mut Workspace, tx: &mut rune::Tx) {
    live_mut(s).panels.active_review = None;
    let key = match Editor::active(s).map(|editor| &editor.field) {
        Some(authoring::Field::Summary) => "review-summary-input",
        Some(authoring::Field::Line { .. }) => "review-line-input",
        Some(authoring::Field::Reply(_)) => "thread-reply-input",
        None if live(s).panels.review_view.tab == 1 => "diff",
        None => "review-tab-0",
    };
    tx.focus_when_shown(key, false);
}

pub(super) fn review(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    page(s, k, layers).children(composer::dock(s, k))
}

fn compact() -> bool {
    rune::memo::window_layout("review-header").is_some_and(|r| r[2] < 640.)
}

fn page(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let mut content = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(header::view(s, k));
    let Some((project, url)) = &live(s).panels.review else {
        return content.child(ui::empty(
            "Choose a pull request",
            "Open a pull request to review its files, checks and discussion.",
            k,
        ));
    };
    let Some(review) = live(s)
        .app
        .services
        .reviews
        .get(&(project.clone(), url.clone()))
    else {
        return content.child(ui::skeleton("Loading pull request", 6, k));
    };
    let mut notices = col().w_full().gap(8.0);
    if let Some(error) = &review.error {
        notices = notices.child(
            ui::notice(
                if review.details().is_some() {
                    "Review request failed"
                } else {
                    "Review unavailable"
                },
                error,
                k,
            )
            .child(
                action(
                    if review.details().is_some() {
                        "Refresh review"
                    } else {
                        "Retry"
                    },
                    Task::Details {
                        project: project.clone(),
                        url: url.clone(),
                    },
                    s,
                    k,
                )
                .self_start(),
            ),
        );
    }
    if let Some(notice) = &review.notice {
        notices = notices.child(label(notice, k));
    }
    let Some(details) = review.details() else {
        return content.child(scroll(if review.error.is_some() {
            notices
        } else {
            notices.child(ui::skeleton("Loading overview", 6, k))
        }));
    };
    let authoring_summary =
        authoring::Editor::active(s).is_some_and(|e| e.field == authoring::Field::Summary);
    let head = &details.head_ref_oid;
    if live(s).panels.review_view.tab == 1 {
        if review.error.is_some() || review.notice.is_some() {
            content = content.child(notices);
        }
        return content
            .child(review_files_view(s, k, project, url, review))
            .children(
                (!review.selected_comments.is_empty() && !authoring_summary)
                    .then(|| review_actions(s, k, project, url, review)),
            );
    }
    let header = content
        .max_w(if review.cached() { 960. } else { 1120. })
        .self_center();
    let rail = rune::memo::window_layout("review-header").is_some_and(|r| r[2] >= 936.);
    let mut readiness = (!review.cached())
        .then(|| crate::merge::view(s, k, project, url, details, layers, rail || compact()));
    let mut content = col()
        .w_full()
        .gap(18.)
        .pt(if rail { 14. } else { 6. })
        .pb(16.);
    if review.error.is_some() || review.notice.is_some() {
        content = content.child(notices);
    }
    if !rail && let Some(status) = readiness.take() {
        content = content.child(status).child(ui::divider(k));
    }
    content = content
        .child(
            col()
                .key("review-description")
                .role("document")
                .label("Pull request description")
                .w_full()
                .child(if details.body.trim().is_empty() {
                    ui::caption("No description provided.", k)
                } else {
                    markdown(s, k, project, url, head, &details.body, None)
                }),
        )
        .child(ui::divider(k));
    let mut discussion_kit = k.clone();
    discussion_kit.metrics.checkbox = Some(CheckboxColors {
        radius: 8.,
        unchecked_fill: Some(k.c.layer_01),
        unchecked_border: Some(k.c.border_strong),
        fill: k.c.bg_accent,
        border: k.c.bg_accent,
        mark: k.c.submit_fg,
        ..CheckboxColors::kit(k)
    });
    let mut discussion = col().w_full().gap(4.0);
    let mut first = true;
    for comment in review.discussion.iter().chain(&review.reviews) {
        if !first {
            discussion = discussion.child(ui::divider(k));
        }
        first = false;
        discussion = discussion.child(comment_view(s, &discussion_kit, project, url, comment));
    }
    for thread in &review.threads {
        if !first {
            discussion = discussion.child(ui::divider(k));
        }
        first = false;
        discussion = discussion.child(thread_view(s, &discussion_kit, project, url, thread));
    }
    if first {
        content = content.child(if review.cursors.len() < 3 && review.error.is_none() {
            ui::skeleton("Loading discussion", 3, k)
        } else {
            ui::caption("No discussion yet", k).key("review-discussion-empty")
        });
    } else {
        content = content.child(
            col()
                .w_full()
                .gap(6.)
                .child(text("Discussion").font(k.ty.ui_medium).color(k.c.text_base))
                .child(discussion),
        );
    }
    for kind in [
        GitHubFeedbackKind::Discussion,
        GitHubFeedbackKind::Reviews,
        GitHubFeedbackKind::Threads,
    ] {
        if let Some(Some(cursor)) = review.cursors.get(&format!("{kind:?}")) {
            content = content.child(action(
                &format!("More {kind:?}"),
                Task::Feedback {
                    project: project.clone(),
                    url: url.clone(),
                    head: head.clone(),
                    kind,
                    cursor: Some(cursor.clone()),
                    thread: None,
                },
                s,
                k,
            ));
        }
    }
    let reading = scroll(content).key("review-overview-scroll").scroll_bar(k);
    let overview = if let Some(status) = readiness {
        row()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .gap(48.)
            .child(reading.min_w(0.).shrink())
            .child(
                col().w(344.).h_full().child(
                    scroll(status.pt(16.).pb(16.))
                        .key("review-readiness-scroll")
                        .scroll_bar(k),
                ),
            )
    } else {
        reading
    };
    header.child(overview).children(
        (!review.selected_comments.is_empty() && !authoring_summary)
            .then(|| review_actions(s, k, project, url, review)),
    )
}

fn review_actions(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    review: &caelum_core::application::Review,
) -> El {
    let index = live(s).app.selected;
    let destination = index
        .map(|i| ui::tabs::title_line(live(s).app.sessions[i].display_title()))
        .unwrap_or("No session selected");
    let blocker = index.map_or(Some("Choose a session in this checkout"), |i| {
        live(s).app.review_blocker(i, project)
    });
    let project = project.to_owned();
    let url = url.to_owned();
    let compact = compact();
    let clear_project = project.clone();
    let clear_url = url.clone();
    row()
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .padding(12.0)
        .radius(10.0)
        .fill(k.c.layer_02)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    ui::caption(format!("Send to {destination}"), k)
                        .truncate()
                        .help_when_truncated(destination),
                )
                .children(blocker.map(|reason| {
                    ui::caption(reason, k)
                        .truncate()
                        .help_when_truncated(reason)
                })),
        )
        .children((!review.selected_comments.is_empty()).then(|| {
            Button::new("Clear")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    if let Some(review) = live_mut(s)
                        .app
                        .services
                        .reviews
                        .get_mut(&(clear_project.clone(), clear_url.clone()))
                    {
                        review.selected_comments.clear();
                    }
                })
                .build(k)
                .key("clear-selected-comments")
        }))
        .child(
            Button::new(if compact {
                format!(
                    "Address {} comment{}",
                    review.selected_comments.len(),
                    if review.selected_comments.len() == 1 {
                        ""
                    } else {
                        "s"
                    }
                )
            } else {
                format!(
                    "Address {} selected comment{}",
                    review.selected_comments.len(),
                    if review.selected_comments.len() == 1 {
                        ""
                    } else {
                        "s"
                    }
                )
            })
            .variant(ButtonVariant::Contrast)
            .disabled(blocker.is_some() || review.selected_comments.is_empty())
            .on_press_tx(move |s: &mut Workspace, tx| {
                let Some(index) = index else {
                    return;
                };
                let l = live_mut(s);
                if l.app.address_review(index, &project, &url) {
                    l.panels.screen = Screen::Conversation;
                    l.focus_session(index);
                    tx.scroll_to_bottom_instant(format!("live-transcript-{index}"));
                }
            })
            .build(k)
            .help("Start a new turn with the selected feedback")
            .key("address-comments"),
        )
}

fn review_files_view(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    review: &caelum_core::application::Review,
) -> El {
    let owner = (project.to_owned(), url.to_owned());
    let lookup = owner.clone();
    let kit = k.clone();
    let view = &live(s).panels.review_view;
    let indices: Vec<_> = files::matching(review, &view.search.text).collect();
    let no_matches = indices.is_empty();
    let keys = indices.clone();
    let files = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            indices.len(),
            50.0,
            move |s: &Workspace, i| {
                format!(
                    "review-file-{}",
                    live(s).app.services.reviews[&owner].files()[keys[i]].path
                )
                .into()
            },
            move |s: &Workspace, i| {
                let r = &live(s).app.services.reviews[&lookup];
                let f = &r.files()[indices[i]];
                let path = f.path.clone();
                let view = &live(s).panels.review_view;
                let mut links: Vec<_> = view
                    .file_threads(&r.threads, &path)
                    .map(|(_, t)| t)
                    .collect();
                let selected = view.highlighted_file() == Some(path.as_str());
                let target = lookup.clone();
                let mut item = col().w_full().child(
                    review_file_row(f, links.len(), selected, &kit)
                        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                            if live(s).panels.review.as_ref() == Some(&target) {
                                files::select(s, &path, tx);
                            }
                        })
                        .h(48.0)
                        .w_full(),
                );
                // Show nearby open threads, keeping the current stop even if resolved.
                let active = |t: &GitHubReviewThread| view.active_thread.as_ref() == Some(&t.id);
                links.retain(|t| !t.is_resolved || active(t));
                let current = links.iter().copied().position(active).unwrap_or_default();
                let start = current.saturating_sub(1).min(links.len().saturating_sub(3));
                for thread in links.into_iter().skip(start).take(3) {
                    item = item.child(review_thread_link(thread, active(thread), &kit));
                }
                item
            },
        );
    let file_list = col()
        .w_full()
        .children((no_matches && review.files_loaded()).then(|| {
            ui::caption(
                if view.search.text.trim().is_empty() {
                    "No changed files"
                } else {
                    "No changed files match"
                },
                k,
            )
            .padding(8.0)
        }))
        .child(files);
    let compact = compact();
    let show_nav = live(s).panels.review_nav.unwrap_or(!compact);
    let search = || files::search(view, k);
    let nav = col()
        .key("review-file-list")
        .min_h(0.0)
        .h_full()
        .gap(8.0)
        .children(compact.then(search))
        .child(
            col()
                .key(files::SCROLL)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(file_list)
                .scroll_bar(k),
        );
    let nav = if compact {
        nav.w_full().h(126.0)
    } else {
        nav.w(232.0)
    };
    let mut code = if !review.files_loaded() {
        ui::skeleton("Loading changed files", 6, k).grow(1.0)
    } else {
        diff_view(s, k, true)
    };
    if let Some(path) = &view.file {
        let mut notes = view
            .file_threads(&review.threads, path)
            .filter_map(|(location, thread)| location.at.is_none().then_some(thread))
            .peekable();
        if notes.peek().is_some() {
            code = code.child(
                col()
                    .w_full()
                    .gap(6.)
                    .children(notes.map(|thread| thread_view(s, k, project, url, thread)))
                    .max_h(220.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .key("review-file-notes"),
            );
        }
    }
    let toggle = quiet_button(&rune_kit::shell::SIDEBAR, "Toggle changed files")
        .expanded(show_nav)
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            if show_nav
                && (tx.focus_within("review-file-list") || tx.focus_within("review-file-search"))
            {
                tx.focus("review-nav-toggle", false);
            }
            live_mut(s).panels.review_nav = Some(!show_nav);
        })
        .build(k)
        .key("review-nav-toggle");
    // Keep the toggle on the same focus path when the search field comes and goes.
    let files_control = row().center_y().gap(8.).child(toggle);
    let toolbar = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(if show_nav && !compact {
            files_control.w(232.).child(search().min_w(0.).grow(1.))
        } else {
            files_control
        })
        .children(
            review
                .files_loaded()
                .then(|| super::changes::mode_toggle(s, k, true)),
        )
        .child(rune::el().grow(1.0))
        .children(threads::navigation(view, k).filter(|_| review.files_loaded()));
    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(toolbar)
        .child(
            (if compact { col() } else { row() })
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(12.0)
                .children(show_nav.then_some(nav))
                .child(code.grow(1.0).min_w(0.0)),
        );
    body = body.children(more_files(s, k, project, url, review));
    body
}

fn more_files(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    review: &caelum_core::application::Review,
) -> Option<El> {
    if review.cached() {
        return None;
    }
    Some(
        action(
            "Load more files",
            Task::ReviewFiles {
                project: project.into(),
                url: url.into(),
                head: review.head()?.into(),
                base: review.expected_base()?.into(),
                page: review.next_page()?,
            },
            s,
            k,
        )
        .key("review-more-files"),
    )
}

fn review_thread_link(thread: &GitHubReviewThread, active: bool, k: &Kit) -> El {
    let id = thread.id.clone();
    let press = id.clone();
    let location = thread
        .line
        .or(thread.original_line)
        .map_or_else(|| "File".into(), |line| format!("Line {line}"));
    let author = thread
        .comments
        .first()
        .and_then(|comment| comment.author.as_ref())
        .map(|author| author.login.as_str())
        .unwrap_or("Thread");
    k.interactive(
        row()
            .w_full()
            .min_w(0.0)
            .h(24.0)
            .pl(14.0)
            .pr(8.0)
            .gap(6.0)
            .radius(5.0)
            .center_y()
            .fill(if active {
                ui::tonal_fill(k)
            } else {
                rune::Color::TRANSPARENT
            })
            .child(
                text(&location)
                    .font(k.ty.small)
                    .color(if active {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    })
                    .shrink(),
            )
            .child(rune::el().w(1.0).h(10.0).fill(k.c.border_weak))
            .child(
                text(author)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0),
            )
            .children(thread.is_resolved.then(|| ui::caption("Resolved", k))),
    )
    .role("button")
    .label(format!("{location} thread by {author}"))
    .focusable(true)
    .focus_selected(active)
    .focus_ring(1.0, 0.0, k.c.border_focus)
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| jump_thread(s, &press, tx))
    .key(format!("thread-link-{id}"))
}

fn review_file_row(
    file: &caelum_protocol::GitHubPullRequestFile,
    comments: usize,
    selected: bool,
    k: &Kit,
) -> El {
    let status = match &file.previous_path {
        Some(path) => format!("{} from {path}", file.status),
        None => file.status.clone(),
    };
    let detail = format!("{status} · +{} −{}", file.additions, file.deletions);
    let mut meta = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .children((file.status != "modified").then(|| {
            ui::caption(&status, k)
                .min_w(0.)
                .shrink()
                .truncate()
                .help_when_truncated(&status)
        }))
        .children(
            (file.additions > 0)
                .then(|| ui::metadata(format!("+{}", file.additions), k).color(k.c.success.fg)),
        )
        .children(
            (file.deletions > 0)
                .then(|| ui::metadata(format!("−{}", file.deletions), k).color(k.c.danger.fg)),
        );
    if comments > 0 {
        let unit = if comments == 1 { "thread" } else { "threads" };
        meta = meta.child(
            ui::caption(format!("{comments} {unit}"), k)
                .min_w(0.)
                .shrink()
                .truncate(),
        );
    }
    if file.patch.is_none() {
        meta = meta.child(ui::caption("No patch", k));
    }
    k.interactive(
        col()
            .w_full()
            .h_full()
            .px(10.0)
            .py(6.0)
            .gap(2.0)
            .justify_center()
            .radius(6.0)
            .fill(if selected {
                k.c.pressed
            } else {
                rune::Color::TRANSPARENT
            })
            .child(crate::code_view::file_label(&file.path, k).w_full())
            .child(meta),
    )
    .role("button")
    .label(&file.path)
    .description(detail)
    .focusable(true)
    .focus_selected(selected)
    .focus_ring(1.5, 0.0, k.c.border_focus)
}
