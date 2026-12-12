mod authoring;
mod composer;
mod header;
mod threads;

pub(super) use authoring::Editor;
pub(super) use authoring::Owner;
pub(crate) use authoring::close as close_editor;
pub(super) use composer::comment_on_line;
pub(super) use composer::inline_editor;
pub(crate) use header::navigation as review_navigation;
pub(super) use threads::thread_actions;

use caelum_core::application::Task;
use caelum_protocol::GitHubFeedbackKind;
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, Markdown, ScrollBar, diff, glyphs};

use crate::context::EditMenu;
use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, theme, ui};

use super::changes::diff_view;
use super::feedback::{comment_view, jump_thread, thread_view};
use super::{Screen, action, label, scroll};

pub fn open_review(s: &mut Workspace, project: String, url: String) {
    let live = live_mut(s);
    let key = (project.clone(), url.clone());
    if live.panels.review.as_ref() != Some(&key) {
        live.panels.set_review_editor(None);
        live.panels.review_restore = None;
        if let Some(previous) = live.panels.review.take() {
            live.panels.review_cache.insert(
                previous,
                (
                    std::mem::take(&mut live.panels.diff),
                    live.panels.diff_hash,
                    live.panels.annotations_hash,
                    live.panels.review_file.take(),
                ),
            );
        }
        let (diff, hash, notes, file) = live.panels.review_cache.remove(&key).unwrap_or_default();
        live.panels.diff = diff;
        live.panels.diff_hash = hash;
        live.panels.annotations_hash = notes;
        live.panels.review_file = file;
    }
    live.panels.screen = Screen::Review;
    live.panels.review = Some((project.clone(), url.clone()));
    live.app.open_review(project, url);
}

pub(crate) fn expand_review(s: &mut Workspace, tx: &mut rune::Tx) {
    let l = live_mut(s);
    if l.panels.screen != Screen::Conversation || !l.review_in_split() {
        return;
    }
    l.park_visible_reading();
    l.panels.screen = Screen::Review;
    restore_review(s, tx);
}

pub(super) fn return_to_workspace(s: &mut Workspace, tx: &mut rune::Tx) {
    let l = live_mut(s);
    l.panels.screen = Screen::Conversation;
    l.sync_editors();
    if l.review_in_split() {
        crate::split::focus_pane(s, crate::split::ActivePane::Secondary);
        restore_review(s, tx);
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
        None if live(s).panels.review_tab == 1 => "diff",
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
    if live(s).panels.review_tab == 1 {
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
    let header = content.max_w(960.0).self_center();
    let mut content = col().w_full().gap(20.0).pb(16.0);
    if review.error.is_some() || review.notice.is_some() {
        content = content.child(notices);
    }
    content = content
        .children(
            (!review.cached()).then(|| crate::merge::view(s, k, project, url, details, layers)),
        )
        .child(
            col()
                .key("review-description")
                .w_full()
                .gap(10.0)
                .child(
                    text("Description")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_muted),
                )
                .child(
                    Markdown::new(if details.body.trim().is_empty() {
                        "No description provided."
                    } else {
                        &details.body
                    })
                    .selectable(true)
                    .render(&theme::markdown(k)),
                ),
        )
        .child(ui::divider(k))
        .child(
            text("Discussion & reviews")
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        );
    if review.discussion.is_empty() && review.reviews.is_empty() && review.threads.is_empty() {
        content = content.child(if review.cursors.len() < 3 && review.error.is_none() {
            ui::skeleton("Loading discussion", 3, k)
        } else {
            ui::empty(
                "No discussion yet",
                "Review comments and replies will appear here.",
                k,
            )
            .key("review-discussion-empty")
        });
    }
    let mut discussion = col().w_full().gap(4.0);
    let mut first = true;
    for comment in review.discussion.iter().chain(&review.reviews) {
        if !first {
            discussion = discussion.child(ui::divider(k));
        }
        first = false;
        discussion = discussion.child(comment_view(s, k, project, url, comment));
    }
    for thread in &review.threads {
        if !first {
            discussion = discussion.child(ui::divider(k));
        }
        first = false;
        discussion = discussion.child(thread_view(s, k, project, url, thread));
    }
    content = content.child(discussion);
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
    header
        .child(scroll(content).key("review-overview-scroll").scroll_bar(k))
        .children(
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
    row()
        .w_full()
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
                .children(blocker.map(|reason| ui::caption(reason, k).truncate())),
        )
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
    let query = live(s).panels.review_search.text.to_lowercase();
    let indices: Vec<_> = review
        .files()
        .iter()
        .enumerate()
        .filter(|(_, f)| f.path.to_lowercase().contains(&query))
        .map(|(i, _)| i)
        .collect();
    let no_matches = indices.is_empty();
    let keys = indices.clone();
    let rows = indices.clone();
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
                let f = &r.files()[rows[i]];
                let path = f.path.clone();
                let count = r.threads.iter().filter(|t| t.path == path).count();
                let selected = live(s).panels.review_file.as_ref() == Some(&path);
                let mut item = col().w_full().child(
                    review_file_row(f, count, selected, &kit)
                        .on_press_tx(move |s: &mut Workspace, tx| {
                            let p = &mut live_mut(s).panels;
                            p.review_restore = None;
                            p.review_file = Some(path.clone());
                            if let Some(index) = p.diff.file_index(&path) {
                                p.diff.scroll_to_file(index, tx);
                            }
                        })
                        .h(48.0)
                        .w_full(),
                );
                for thread in r
                    .threads
                    .iter()
                    .filter(|t| t.path == f.path && !t.is_resolved)
                    .take(3)
                {
                    item = item.child(review_thread_link(thread, &kit));
                }
                item
            },
        );
    let file_list = col()
        .w_full()
        .children((no_matches && review.files_loaded()).then(|| {
            ui::caption(
                if query.is_empty() {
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
    let search = || {
        ui::search_field(
            &live(s).panels.review_search,
            "Find changed file",
            "Find a file…",
            k,
        )
        .edit_menu("review-file-search", |s| {
            Some(&mut live_mut(s).panels.review_search)
        })
    };
    let nav = col()
        .key("review-file-list")
        .min_h(0.0)
        .h_full()
        .gap(8.0)
        .children(compact.then(search))
        .child(
            col()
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
    if let Some(file) = review
        .files()
        .iter()
        .find(|f| live(s).panels.review_file.as_ref() == Some(&f.path))
    {
        let mut fallback = col().w_full().gap(6.0);
        let mut has_fallback = false;
        if file.patch.is_none() {
            has_fallback = true;
            fallback = fallback.child(ui::caption(
                "Patch unavailable: binary or omitted by GitHub. Open GitHub for the full file.",
                k,
            ));
        }
        for thread in review.threads.iter().filter(|t| {
            t.path == file.path
                && (t.is_outdated
                    || t.line.is_none_or(|line| {
                        let side = if t.diff_side == "LEFT" {
                            diff::Side::Old
                        } else {
                            diff::Side::New
                        };
                        live(s).panels.diff.file_index(&file.path).is_none_or(|i| {
                            !crate::code_view::has_line(&live(s).panels.diff.files()[i], side, line)
                        })
                    }))
        }) {
            has_fallback = true;
            fallback = fallback.child(thread_view(s, k, project, url, thread));
        }
        if has_fallback {
            code = code.child(
                fallback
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
        .on_press_tx(move |s: &mut Workspace, tx| {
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
    let mut toolbar = row()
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
        .child(rune::el().grow(1.0));
    for (label, backwards) in [("Previous thread", true), ("Next thread", false)] {
        toolbar = toolbar.child(
            quiet_button(
                if backwards {
                    &ui::BACK
                } else {
                    &glyphs::CARET_RIGHT
                },
                label,
            )
            .disabled(review.threads.is_empty())
            .on_press_tx(move |s: &mut Workspace, tx| {
                let l = live(s);
                let Some(r) = l
                    .panels
                    .review
                    .as_ref()
                    .and_then(|key| l.app.services.reviews.get(key))
                else {
                    return;
                };
                let current = r.threads.iter().position(|t| {
                    l.panels
                        .expanded_threads
                        .contains(&format!("active:{}", t.id))
                });
                let next = if backwards {
                    current
                        .unwrap_or(0)
                        .checked_sub(1)
                        .unwrap_or(r.threads.len().saturating_sub(1))
                } else {
                    current.map_or(0, |i| (i + 1) % r.threads.len().max(1))
                };
                if let Some(id) = r.threads.get(next).map(|t| t.id.clone()) {
                    jump_thread(s, &id, tx);
                }
            })
            .build(k),
        );
    }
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
    if !review.cached()
        && let (Some(page), Some(head), Some(base)) =
            (review.next_page(), review.head(), review.expected_base())
    {
        body = body.child(
            action(
                "Load more files",
                Task::ReviewFiles {
                    project: project.into(),
                    url: url.into(),
                    head: head.into(),
                    base: base.into(),
                    page,
                },
                s,
                k,
            )
            .key("review-more-files"),
        );
    }
    body
}

fn review_thread_link(thread: &caelum_protocol::GitHubReviewThread, k: &Kit) -> El {
    let id = thread.id.clone();
    let press = id.clone();
    let line = thread.line.or(thread.original_line).unwrap_or(0);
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
            .child(
                text(format!("Line {line}"))
                    .font(k.ty.small)
                    .color(k.c.text_muted)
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
            ),
    )
    .role("button")
    .label(format!("Line {line} thread by {author}"))
    .focusable(true)
    .focus_ring(1.0, 0.0, k.c.border_focus)
    .on_press_tx(move |s: &mut Workspace, tx| jump_thread(s, &press, tx))
    .key(format!("thread-link-{id}"))
}

fn review_file_row(
    file: &caelum_protocol::GitHubPullRequestFile,
    comments: usize,
    selected: bool,
    k: &Kit,
) -> El {
    let detail = format!("{} · +{} −{}", file.status, file.additions, file.deletions);
    let mut meta = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .children((file.status != "modified").then(|| ui::caption(&file.status, k)))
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
        meta = meta.child(ui::caption("Binary", k));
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
