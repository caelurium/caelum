use caelum_core::application::Task;
use caelum_protocol::GitFileStatus;
use rune::{El, col, row, text};
use rune_kit::{
    Kit,
    diff::{self, DiffMode, DiffState},
};
use std::hash::{DefaultHasher, Hash, Hasher};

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
    let ink = if code.contains('D') || code.contains('U') {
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
    let l = live(s);
    let view = if review {
        l.panels.review_view.position.capture("diff");
        let kit = k.clone();
        let view = code_view::patch(
            k,
            |s: &Workspace| &live(s).panels.review_view.diff,
            |s| &mut live_mut(s).panels.review_view.diff,
        )
        .key("diff")
        .labels(|label| {
            matches!(label, diff::DiffLabel::BinaryFile).then(|| "Patch unavailable".into())
        })
        .annotation(move |s, annotation| {
            if let Some(editor) = super::review::inline_editor(s, &kit, annotation) {
                return editor;
            }
            let l = live(s);
            let Some(key) = &l.panels.review else {
                return col();
            };
            let Some(thread) = l
                .app
                .services
                .reviews
                .get(key)
                .and_then(|r| r.threads.iter().find(|t| t.id == annotation.id))
            else {
                return col();
            };
            thread_view(s, &kit, &key.0, &key.1, thread)
        })
        .on_visible_file(visible_review_file);
        if let Some(owner) = Owner::current(l).filter(|o| !o.busy(l)) {
            // The gutter reports a file index; a refresh may replace that file list.
            let patch = l.panels.review_view.diff_hash;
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
        if let Some(position) = l
            .panels
            .change_file
            .as_ref()
            .and_then(|key| l.panels.change_positions.get(key))
        {
            position.capture("changes-diff");
        }
        code_view::patch(
            k,
            |s: &Workspace| &live(s).panels.change_diff,
            |s| &mut live_mut(s).panels.change_diff,
        )
        .key("changes-diff")
    };
    let kit = k.clone();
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
            view.header_actions(move |s, i| patch_actions(s, &kit, review, i))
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

fn visible_review_file(s: &mut Workspace, index: usize) {
    let l = live_mut(s);
    let view = &mut l.panels.review_view;
    if view.restore.is_none() {
        let path = view.diff.files().get(index).map(|f| f.path());
        if view.file.as_deref() != path {
            view.file = path.map(str::to_owned);
        }
    }
    if index + 3 >= view.diff.files().len()
        && let Some(key) = &l.panels.review
        && let Some(r) = l.app.services.reviews.get(key)
        && !r.cached()
        && let (Some(page), Some(head)) = (r.next_page(), r.head())
    {
        l.app.task(Task::ReviewFiles {
            project: key.0.clone(),
            url: key.1.clone(),
            head: head.into(),
            base: r.expected_base().unwrap_or_default().into(),
            page,
        });
    }
}

fn patch_actions(s: &Workspace, k: &Kit, review: bool, i: usize) -> El {
    let l = live(s);
    let (state, owner) = if review {
        (&l.panels.review_view.diff, &l.panels.review)
    } else {
        (&l.panels.change_diff, &l.panels.change_file)
    };
    let Some(owner) = owner else { return col() };
    let path = state.files()[i].path();
    let remote = if review {
        l.app.services.reviews.get(owner).and_then(|r| {
            // A parsed patch usually has one file per GitHub entry.
            let files = r.files();
            files
                .get(i)
                .filter(|f| f.path == path)
                .or_else(|| files.iter().find(|f| f.path == path))
        })
    } else {
        None
    };
    if remote.is_some_and(|file| file.patch.is_none()) {
        let url = format!("{}/files", owner.1);
        return quiet_button(&ui::EXTERNAL, "Open on GitHub")
            .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| {
                let _ = tx.open_url(&url);
            })
            .build(k)
            .self_center()
            .help("Binary or omitted by GitHub. Open GitHub for the full file.")
            .key(format!("unavailable-patch-{path}"));
    }
    let selected = state.selection().filter(|selection| selection.file == i);
    let content = selected.and_then(|_| state.selected_text()).or_else(|| {
        if review {
            remote?.patch.clone()
        } else {
            let diff = l.app.services.checkouts.get(&owner.0)?.diffs.get(path)?;
            Some([diff.staged.as_str(), &diff.unstaged, &diff.untracked].concat())
        }
    });
    let Some(content) = content.filter(|text| !text.is_empty()) else {
        return col();
    };
    let key = format!("patch-context-{path}");
    let feedback = key.clone();
    let copy = content.clone();
    let label = if selected.is_some() {
        "Copy selection"
    } else {
        "Copy patch"
    };
    let button = crate::copy_feedback::button(s, &key, label)
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            crate::copy_feedback::text(s, tx, feedback.clone(), copy.clone());
        })
        .build(k)
        .self_center()
        .key(&key);
    let lines = selected.map(|s| {
        let (a, b) = (s.start.line as usize, s.end.line as usize);
        (a.min(b), a.max(b))
    });
    crate::context::file(button, owner.0.clone(), path.into(), content, lines, key)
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

fn changed_files(
    s: &Workspace,
    k: &Kit,
    project: &str,
    prefix: &str,
    changes: &[GitFileStatus],
) -> El {
    let selected = live(s)
        .panels
        .change_file
        .as_ref()
        .filter(|(owner, _)| owner == project)
        .map(|(_, path)| path.as_str());
    // Keep every row in the tab order, but don't rebuild them for unrelated
    // workspace updates or a new patch with the same paths and badges.
    let mut hash = DefaultHasher::new();
    for change in changes {
        (&change.path, &change.index_status, &change.worktree_status).hash(&mut hash);
    }
    let version = (project, selected, hash.finish(), &k.c, &k.ty, &k.motion);
    rune::memo(format!("{prefix}changes-list"), version, || {
        let project = std::rc::Rc::<str>::from(project);
        col()
            .w_full()
            .px(8.0)
            .gap(2.0)
            .children(changes.iter().map(|change| {
                let project = project.clone();
                let path = change.path.clone();
                change_row(
                    k,
                    prefix,
                    &path,
                    &change.index_status,
                    &change.worktree_status,
                    selected == Some(path.as_str()),
                )
                .on_press(move |s: &mut Workspace| {
                    select_change(s, project.to_string(), path.clone())
                })
            }))
    })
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
                text(name)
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
                git.map(|g| {
                    let n = g.changes.len();
                    ui::caption(format!("{n} {}", if n == 1 { "file" } else { "files" }), k)
                })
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
        if !git.changes.is_empty() {
            let files = changed_files(s, k, project, &prefix, &git.changes);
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
    let target = (project, path);
    if live.panels.change_file.as_ref() == Some(&target) {
        return;
    }
    let position = live
        .panels
        .change_positions
        .entry(target.clone())
        .or_default();
    live.panels.pending_scroll = Some(super::ScrollRestore {
        target: super::ScrollTarget::Change(target.clone()),
        offset: position.get().unwrap_or([0.0, 0.0]),
    });
    live.panels.change_file = Some(target.clone());
    live.panels.change_diff = DiffState::new(diff::parse(""));
    live.panels.change_hash = 0;
    let (project, path) = target;
    live.app.task(Task::Diff { project, path });
}
