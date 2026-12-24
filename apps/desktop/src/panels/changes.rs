use caelum_core::application::Task;
use rune::{El, col, row, text};
use rune_kit::{
    Kit,
    diff::{self, DiffMode, DiffState},
};

use crate::live::{live, live_mut};
use crate::{Workspace, code_view, quiet_button, ui};

use super::feedback::thread_view;
use super::review::{Owner, comment_on_line};
use super::scroll;

/// One badge for the most significant staged/worktree state, coloured by meaning.
pub(crate) fn status_badge(index: &str, worktree: &str, k: &Kit) -> (String, rune::Color) {
    let (index, worktree) = (index.trim(), worktree.trim());
    let code = if index == "?" && worktree == "?" {
        "??".to_owned()
    } else if index.is_empty() {
        worktree.to_owned()
    } else if worktree.is_empty() || index == worktree {
        index.to_owned()
    } else {
        format!("{index}{worktree}")
    };
    let ink = if code == "??" {
        k.c.text_muted
    } else if code.contains('D') || code.contains('U') {
        k.c.danger.fg
    } else if code.contains('A') {
        k.c.success.fg
    } else if code.contains('R') || code.contains('C') {
        k.c.text_accent
    } else if code.contains('M') {
        k.c.warning.fg
    } else {
        k.c.text_muted
    };
    (code, ink)
}

pub(super) fn mode_toggle(s: &Workspace, k: &Kit, review: bool) -> El {
    let mode = (if review {
        &live(s).panels.review_view.diff
    } else {
        &live(s).panels.change_diff
    })
    .mode();
    layout(mode, k, move |s, selected| {
        let p = &mut live_mut(s).panels;
        let diff = if review {
            &mut p.review_view.diff
        } else {
            &mut p.change_diff
        };
        diff.set_mode(selected);
    })
}

pub(crate) fn layout(
    mode: DiffMode,
    k: &Kit,
    select: impl Fn(&mut Workspace, DiffMode) + Copy + 'static,
) -> El {
    ui::segmented_track().label("Diff layout").children(
        [("Unified", DiffMode::Unified), ("Split", DiffMode::Split)].map(|(name, target)| {
            ui::segment(name, mode == target, k)
                .label(format!("{name} diff"))
                .on_press(move |s: &mut Workspace| select(s, target))
        }),
    )
}

pub(super) fn diff_view(s: &Workspace, k: &Kit, review: bool) -> El {
    if !review
        && let Some(position) = live(s)
            .panels
            .change_file
            .as_ref()
            .and_then(|key| live(s).panels.change_positions.get(key))
    {
        position.capture("changes-diff");
    }
    if review {
        live(s).panels.review_view.position.capture("diff");
    }
    let kit = k.clone();
    let action_kit = k.clone();
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .children((!review).then(|| {
            row()
                .w_full()
                .px(12.0)
                .py(6.0)
                .center_y()
                .child(mode_toggle(s, k, false))
        }))
        .child(
            (if review {
                let view = code_view::patch(
                    k,
                    |s: &Workspace| &live(s).panels.review_view.diff,
                    |s| &mut live_mut(s).panels.review_view.diff,
                )
                .labels(|label| {
                    matches!(label, diff::DiffLabel::BinaryFile).then(|| "Patch unavailable".into())
                });
                if let Some(owner) = Owner::current(live(s)).filter(|o| !o.busy(live(s))) {
                    // The gutter reports a file index; a refresh may replace that file list.
                    let patch = live(s).panels.review_view.diff_hash;
                    view.on_comment(move |s, lines, tx| {
                        let view = &live(s).panels.review_view;
                        if view.tab == 1 && view.diff_hash == patch {
                            comment_on_line(s, &owner, lines, tx);
                        }
                    })
                } else {
                    view
                }
            } else {
                code_view::patch(
                    k,
                    |s: &Workspace| &live(s).panels.change_diff,
                    |s| &mut live_mut(s).panels.change_diff,
                )
            })
            .key(if review { "diff" } else { "changes-diff" })
            .header_actions(move |s, i| {
                let l = live(s);
                let state = if review {
                    &l.panels.review_view.diff
                } else {
                    &l.panels.change_diff
                };
                let file = &state.files()[i];
                let path = file.path().to_owned();
                let Some(project) = (if review {
                    l.panels.review.as_ref().map(|v| v.0.clone())
                } else {
                    l.panels.change_file.as_ref().map(|v| v.0.clone())
                }) else {
                    return col();
                };
                if review
                    && let Some((key, file)) = l.panels.review.as_ref().and_then(|key| {
                        l.app
                            .services
                            .reviews
                            .get(key)?
                            .files()
                            .iter()
                            .find(|f| f.path == path)
                            .map(|file| (key, file))
                    })
                    && file.patch.is_none()
                {
                    let url = format!("{}/files", key.1);
                    return quiet_button(&ui::EXTERNAL, "Open on GitHub")
                        .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| {
                            let _ = tx.open_url(&url);
                        })
                        .build(&action_kit)
                        .self_center()
                        .help("Binary or omitted by GitHub. Open GitHub for the full file.")
                        .key(format!("unavailable-patch-{path}"));
                }
                let selected = state.selection().filter(|selection| selection.file == i);
                let content = selected
                    .and_then(|_| state.selected_text())
                    .unwrap_or_else(|| {
                        if review {
                            l.panels
                                .review
                                .as_ref()
                                .and_then(|key| l.app.services.reviews.get(key))
                                .and_then(|r| r.files().iter().find(|f| f.path == path))
                                .and_then(|f| f.patch.clone())
                                .unwrap_or_default()
                        } else {
                            l.app
                                .services
                                .checkouts
                                .get(&project)
                                .and_then(|c| c.diffs.get(&path))
                                .map(|d| format!("{}{}{}", d.staged, d.unstaged, d.untracked))
                                .unwrap_or_default()
                        }
                    });
                let copy = content.clone();
                if content.is_empty() {
                    return col();
                }
                let key = format!("patch-context-{path}");
                let feedback = key.clone();
                let label = if selected.is_some() {
                    "Copy selection"
                } else {
                    "Copy patch"
                };
                crate::context::file(
                    crate::copy_feedback::button(s, &key, label)
                        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                            crate::copy_feedback::text(s, tx, feedback.clone(), copy.clone());
                        })
                        .build(&action_kit)
                        .self_center()
                        .key(key.clone()),
                    project.clone(),
                    path.clone(),
                    content,
                    selected.map(|s| {
                        (
                            s.start.line.min(s.end.line) as usize,
                            s.start.line.max(s.end.line) as usize,
                        )
                    }),
                    key,
                )
            })
            .annotation(move |s, annotation| {
                if let Some(editor) = super::review::inline_editor(s, &kit, annotation) {
                    return editor;
                }
                let Some((project, url)) = &live(s).panels.review else {
                    return col();
                };
                let Some(thread) = live(s)
                    .app
                    .services
                    .reviews
                    .get(&(project.clone(), url.clone()))
                    .and_then(|r| r.threads.iter().find(|t| t.id == annotation.id))
                else {
                    return col();
                };
                thread_view(s, &kit, project, url, thread)
            })
            .on_visible_file(move |s, index| {
                if review {
                    let l = s.live.as_mut().unwrap();

                    let view = &mut l.panels.review_view;
                    if view.restore.is_none() {
                        view.file = view.diff.files().get(index).map(|f| f.path().into());
                    }
                    if index + 3 >= view.diff.files().len()
                        && let Some((project, url)) = l.panels.review.clone()
                        && let Some(r) = l.app.services.reviews.get(&(project.clone(), url.clone()))
                        && !r.cached()
                        && let (Some(page), Some(head)) = (r.next_page(), r.head())
                    {
                        l.app.task(Task::ReviewFiles {
                            project,
                            url,
                            head: head.into(),
                            base: r.expected_base().unwrap_or_default().into(),
                            page,
                        });
                    }
                }
            })
            .build(s, k)
            .focusable(true)
            .on_key(move |s: &mut Workspace, ev, tx| {
                if review
                    && (tx.focus_within("review-line-editor")
                        || tx.focus_within("thread-reply-form"))
                {
                    return ev.key == rune::Key::Escape && crate::on_key(s, ev, tx);
                }
                if review && super::review::thread_key(s, ev, tx) {
                    return true;
                }
                let p = &mut live_mut(s).panels;
                crate::code_view::key(
                    if review {
                        &mut p.review_view.diff
                    } else {
                        &mut p.change_diff
                    },
                    ev,
                    tx,
                )
            }),
        )
}

pub(super) fn changes(s: &Workspace, k: &Kit) -> El {
    let Some(project) = crate::checkouts::displayed_project(live(s)) else {
        return ui::empty(
            "No project open",
            "Open a project to review its working tree and patches.",
            k,
        );
    };
    let additional = crate::split::composer_target(live(s))
        .and_then(|i| live(s).app.sessions.get(i))
        .filter(|session| session.scope.project == project)
        .and_then(|session| session.projects.as_deref())
        .unwrap_or_default();
    let multi = !additional.is_empty();
    let mut content = col().w_full().grow(1.).min_h(0.).gap(6.);
    if multi {
        let mut repos = col().w_full();
        repos = repos.child(repository(s, k, project, true, true));
        for binding in additional {
            repos = repos.child(repository(
                s,
                k,
                &binding.worktree,
                true,
                binding.access == caelum_core::application::Access::Write,
            ));
        }
        content = content.child(scroll(repos).max_h(270.));
    } else {
        content = content.child(repository(s, k, project, false, false));
    }
    if let Some((p, f)) = &live(s).panels.change_file
        && (p == project || additional.iter().any(|b| b.worktree == *p))
    {
        if multi {
            content = content.child(
                ui::caption(format!("{} · {f}", live(s).app.checkout_directory(p)), k)
                    .truncate_middle()
                    .px(12.),
            );
        }
        let ready = live(s)
            .app
            .services
            .checkouts
            .get(p)
            .is_some_and(|c| c.diffs.contains_key(f));
        let task = Task::Diff {
            project: p.clone(),
            path: f.clone(),
        };
        content = content.child(if let Some(error) = live(s).app.services.error(&task) {
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .wrap()
                .padding(12.)
        } else if ready {
            diff_view(s, k, false)
        } else {
            ui::skeleton("Loading patch", 5, k).padding(12.0)
        });
    } else if !multi
        && live(s)
            .app
            .services
            .checkouts
            .get(project)
            .and_then(|c| c.git.as_ref())
            .is_some_and(|g| !g.changes.is_empty())
    {
        content = content.child(ui::caption("Select a file to review its patch", k).padding(16.0));
    }
    content
}

pub(crate) fn change_row(
    k: &Kit,
    prefix: &str,
    path: &str,
    index: &str,
    worktree: &str,
    selected: bool,
) -> El {
    let (badge, ink) = status_badge(index, worktree, k);
    k.interactive(
        row()
            .w_full()
            .h(28.)
            .px(8.)
            .gap(8.)
            .center_y()
            .radius(6.)
            .fill(if selected {
                k.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
            .child(
                text(&badge)
                    .key(format!("{prefix}change-status-{path}"))
                    .font(k.ty.small_medium)
                    .color(ink)
                    .w(18.),
            )
            .child(
                crate::code_view::file_label(path, k)
                    .key(format!("{prefix}change-path-{path}"))
                    .grow(1.),
            ),
    )
    .key(format!("{prefix}change-{path}"))
    .role("button")
    .label(path)
    .focusable(true)
    .focus_ring(1., 0., k.c.border_focus)
}

fn repository(s: &Workspace, k: &Kit, project: &str, multi: bool, writable: bool) -> El {
    let task = Task::Git {
        project: project.into(),
    };
    let busy = live(s).app.services.busy(&task);
    let error = live(s).app.services.error(&task);
    let directory = live(s).app.checkout_directory(project);
    let name = std::path::Path::new(directory.as_ref())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(project);
    let git = live(s)
        .app
        .services
        .checkouts
        .get(project)
        .and_then(|c| c.git.as_ref());
    let branch_text = git.map(|g| g.branch.as_deref().unwrap_or("Detached / non-repository"));
    let review = git
        .filter(|_| multi)
        .and_then(|g| g.branch.as_deref())
        .and_then(|branch| live(s).app.services.branch_pull_request(project, branch));
    let file_count = git.map(|g| {
        format!(
            "{} {}",
            g.changes.len(),
            if g.changes.len() == 1 {
                "file"
            } else {
                "files"
            }
        )
    });
    let prefix = if multi {
        format!("{project}:")
    } else {
        String::new()
    };
    let mut content = col().w_full().gap(6.0).child(
        row()
            .w_full()
            .px(12.0)
            .pt(8.0)
            .center_y()
            .gap(6.0)
            .child(rune::icon(&ui::BRANCH, 14.0).color(k.c.icon_muted))
            .child(
                text(name.to_owned())
                    .help(directory.to_string())
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .truncate(),
            )
            .children(branch_text.map(|branch| {
                ui::metadata(format!("· {branch}"), k)
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0)
            }))
            .children(branch_text.is_none().then(|| rune::el().grow(1.0)))
            .children(if busy {
                Some(
                    ui::busy_text("Refreshing", k.ty.small, k)
                        .key(format!("{prefix}changes-refreshing")),
                )
            } else {
                file_count.map(|count| ui::caption(count, k))
            })
            .children(review.map(|pr| {
                let path = project.to_owned();
                let url = pr.url.clone();
                quiet_button(&ui::PULL_REQUEST, "Review pull request")
                    .on_press(move |s: &mut Workspace| {
                        super::open_review(s, path.clone(), url.clone())
                    })
                    .build(k)
                    .key(format!("{prefix}review"))
                    .help(format!("{directory} · #{} {}", pr.number, pr.title))
            }))
            .children(writable.then(|| {
                let path = project.to_owned();
                quiet_button(&ui::TERMINAL, "Open repository terminal")
                    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                        super::terminal::repository(s, &path, tx)
                    })
                    .build(k)
                    .key(format!("{prefix}publish-terminal"))
                    .help(format!("Commit, push or open a PR in {directory}"))
            }))
            .child(
                quiet_button(&ui::REFRESH, "Refresh changes")
                    .disabled(busy)
                    .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
                    .build(k)
                    .key(format!("{prefix}refresh-changes")),
            ),
    );
    if let Some(error) = error {
        return content.child(ui::caption(error, k).color(k.c.danger.fg).wrap().px(12.));
    }
    if let Some(git) = git {
        let mut files = col().w_full().px(8.0).gap(2.0);
        for change in &git.changes {
            let project = project.to_owned();
            let path = change.path.clone();
            let selected =
                live(s).panels.change_file.as_ref() == Some(&(project.clone(), path.clone()));
            files = files.child(
                change_row(
                    k,
                    &prefix,
                    &path,
                    &change.index_status,
                    &change.worktree_status,
                    selected,
                )
                .on_press(move |s: &mut Workspace| {
                    select_change(s, project.clone(), path.clone());
                }),
            );
        }
        if !git.changes.is_empty() {
            let height = (git.changes.len() as f32 * 30.0 - 2.0).clamp(28.0, 160.0);
            content = content.child(if multi {
                files
            } else {
                scroll(files).min_h(height).max_h(height)
            });
        } else if !multi {
            content = content.child(ui::empty(
                "Working tree clean",
                "Changes appear here as you and your agents edit.",
                k,
            ));
        }
    } else {
        return content.child(ui::skeleton("Loading changes", 4, k).padding(12.0));
    }
    content
}

pub fn select_change(s: &mut Workspace, project: String, path: String) {
    let live = live_mut(s);
    if live.panels.change_file.as_ref() == Some(&(project.clone(), path.clone())) {
        return;
    }
    let position = live
        .panels
        .change_positions
        .entry((project.clone(), path.clone()))
        .or_default();
    live.panels.pending_scroll = Some(super::ScrollRestore {
        target: super::ScrollTarget::Change((project.clone(), path.clone())),
        offset: position.get().unwrap_or([0.0, 0.0]),
    });
    live.panels.change_file = Some((project.clone(), path.clone()));
    live.panels.change_diff = DiffState::new(diff::parse(""));
    live.panels.change_hash = 0;
    live.app.task(Task::Diff { project, path });
}
