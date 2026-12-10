use caelum_core::application::Task;
use rune::{El, col, row, text};
use rune_kit::{
    ButtonVariant, Kit,
    diff::{self, DiffMode, DiffState, DiffView},
};

use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::feedback::thread_view;
use super::review::{Owner, comment_on_line};
use super::scroll;

/// One badge for the most significant staged/worktree state, coloured by meaning.
fn status_badge(index: &str, worktree: &str, k: &Kit) -> (String, rune::Color) {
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
    if review
        && let Some(key) = &live(s).panels.review
        && let Some(position) = live(s).panels.review_positions.get(key)
    {
        position.capture("diff");
    }
    let kit = k.clone();
    let action_kit = k.clone();
    let mode = (if review {
        &live(s).panels.diff
    } else {
        &live(s).panels.change_diff
    })
    .mode();
    let mode_toggle = ui::segmented_track()
        .self_start()
        .label("Diff layout")
        .child(
            ui::segment("Unified", mode == DiffMode::Unified, k)
                .label("Unified diff")
                .on_press(move |s: &mut Workspace| {
                    let panels = &mut live_mut(s).panels;
                    let diff = if review {
                        &mut panels.diff
                    } else {
                        &mut panels.change_diff
                    };
                    diff.set_mode(DiffMode::Unified);
                }),
        )
        .child(
            ui::segment("Split", mode == DiffMode::Split, k)
                .label("Split diff")
                .on_press(move |s: &mut Workspace| {
                    let panels = &mut live_mut(s).panels;
                    let diff = if review {
                        &mut panels.diff
                    } else {
                        &mut panels.change_diff
                    };
                    diff.set_mode(DiffMode::Split);
                }),
        );
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            row()
                .w_full()
                .px(12.0)
                .py(6.0)
                .center_y()
                .child(mode_toggle),
        )
        .child(
            (if review {
                let view = DiffView::new(
                    |s: &Workspace| &live(s).panels.diff,
                    |s| &mut live_mut(s).panels.diff,
                );
                if let Some(owner) = Owner::current(live(s)).filter(|o| !o.busy(live(s))) {
                    // The gutter reports a file index; a refresh may replace that file list.
                    let patch = live(s).panels.diff_hash;
                    view.on_comment(move |s, lines, tx| {
                        let panels = &live(s).panels;
                        if panels.review_tab == 1 && panels.diff_hash == patch {
                            comment_on_line(s, &owner, lines, tx);
                        }
                    })
                } else {
                    view
                }
            } else {
                DiffView::new(
                    |s: &Workspace| &live(s).panels.change_diff,
                    |s| &mut live_mut(s).panels.change_diff,
                )
            })
            .key(if review { "diff" } else { "changes-diff" })
            .header_actions(move |s, i| {
                let l = live(s);
                let state = if review {
                    &l.panels.diff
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
                    return Button::new("Patch unavailable")
                        .icon(&ui::EXTERNAL)
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(move |_: &mut Workspace, tx| {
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
                crate::context::file(
                    Button::new(if selected.is_some() {
                        "Copy selection"
                    } else {
                        "Copy patch"
                    })
                    .variant(ButtonVariant::GhostMuted)
                    .on_press_tx(move |_: &mut Workspace, tx| tx.copy(copy.clone()))
                    .build(&action_kit)
                    .self_center()
                    .key(format!("patch-context-{path}")),
                    project.clone(),
                    path.clone(),
                    content,
                    selected.map(|s| {
                        (
                            s.start.line.min(s.end.line) as usize,
                            s.start.line.max(s.end.line) as usize,
                        )
                    }),
                    format!("patch-context-{path}"),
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

                    if l.panels.review_restore.is_none() {
                        l.panels.review_file =
                            l.panels.diff.files().get(index).map(|f| f.path().into());
                    }
                    if index + 3 >= l.panels.diff.files().len()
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
                let p = &mut live_mut(s).panels;
                crate::code_view::key(
                    if review {
                        &mut p.diff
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
    let Some(project) = &live(s).app.active_project else {
        return ui::empty(
            "No project open",
            "Open a project to review its working tree and patches.",
            k,
        );
    };
    let task = Task::Git {
        project: project.clone(),
    };
    let busy = live(s).app.services.busy(&task);
    let name = std::path::Path::new(project)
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
    let mut content = col().w_full().grow(1.0).min_h(0.0).gap(6.0).child(
        row()
            .w_full()
            .px(12.0)
            .pt(8.0)
            .center_y()
            .gap(6.0)
            .child(rune::icon(&ui::BRANCH, 14.0).color(k.c.icon_muted))
            .child(
                text(name)
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .truncate(),
            )
            .children(branch_text.map(|branch| {
                ui::caption(format!("· {branch}"), k)
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0)
            }))
            .children(branch_text.is_none().then(|| rune::el().grow(1.0)))
            .children(if busy {
                Some(ui::busy_text("Refreshing", k.ty.small, k).key("changes-refreshing"))
            } else {
                file_count.map(|count| ui::caption(count, k))
            })
            .child(
                quiet_button(&ui::REFRESH, "Refresh changes")
                    .disabled(busy)
                    .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
                    .build(k)
                    .key("refresh-changes"),
            ),
    );
    if let Some(git) = git {
        let mut files = col().w_full().px(8.0).gap(2.0);
        for change in &git.changes {
            let project = project.clone();
            let path = change.path.clone();
            let selected =
                live(s).panels.change_file.as_ref() == Some(&(project.clone(), path.clone()));
            let (badge, ink) = status_badge(&change.index_status, &change.worktree_status, k);
            files = files.child(
                k.interactive(
                    row()
                        .w_full()
                        .h(28.0)
                        .px(8.0)
                        .gap(8.0)
                        .center_y()
                        .radius(6.0)
                        .fill(if selected {
                            k.c.hover
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .child(
                            text(&badge)
                                .key(format!("change-status-{path}"))
                                .font(k.ty.small_medium)
                                .color(ink)
                                .w(22.0)
                                .shrink(),
                        )
                        .child(
                            text(&path)
                                .key(format!("change-path-{path}"))
                                .font(rune::TextStyle {
                                    size: 11.0,
                                    ..k.ty.mono
                                })
                                .color(k.c.text_base)
                                .truncate()
                                .min_w(0.0)
                                .grow(1.0)
                                .help(&path),
                        ),
                )
                .key(format!("change-{path}"))
                .role("button")
                .label(&path)
                .focusable(true)
                .focus_ring(1.0, 0.0, k.c.border_focus)
                .on_press(move |s: &mut Workspace| {
                    select_change(s, project.clone(), path.clone());
                }),
            );
        }
        let height = (git.changes.len() as f32 * 28.0).clamp(28.0, 160.0);
        content = content.child(scroll(files).min_h(height).max_h(height));
        if git.changes.is_empty() {
            content = content.child(ui::empty(
                "Working tree clean",
                "Changes appear here as you and your agents edit.",
                k,
            ));
        }
    } else {
        return content.child(ui::skeleton("Loading changes", 4, k).padding(12.0));
    }
    if live(s)
        .panels
        .change_file
        .as_ref()
        .is_some_and(|(p, _)| p == project)
    {
        let ready = live(s).panels.change_file.as_ref().is_some_and(|(p, f)| {
            live(s)
                .app
                .services
                .checkouts
                .get(p)
                .is_some_and(|c| c.diffs.contains_key(f))
        });
        content = content.child(if ready {
            diff_view(s, k, false)
        } else {
            ui::skeleton("Loading patch", 5, k).padding(12.0)
        });
    } else if live(s)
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
