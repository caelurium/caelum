use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Dialog, Kit, Placement, ScrollBar, glyphs};

use crate::checkouts::session_machine;
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::{Live, live, live_mut};

pub fn new_general_session(s: &mut Workspace) {
    let l = live_mut(s);
    let provider = l.app.preferences.default_provider;
    if !l.prepare_draft(None, provider) {
        return;
    }
    l.attach_menu = None;
    if let Some(current) = crate::split::composer_target(l)
        && l.app.sessions.get(current).is_some_and(|session| {
            session.unbound
                && session.composer_draft()
                && session.draft.trim().is_empty()
                && session.attachments.is_empty()
        })
    {
        l.focus();
        return;
    }
    let index = l.app.new_background_general_draft(provider);
    l.sync_editors();
    crate::split::choose_session(l, index);
    l.sync_tabs();
}

impl Live {
    pub(crate) fn tick_archive(&mut self, now: u64) -> bool {
        self.app.tick_archive_notice(
            now,
            self.archive_hovered
                || self
                    .focus_key
                    .as_ref()
                    .is_some_and(|key| key == "undo-archive" || key == "dismiss-archive"),
        )
    }
}

pub(crate) fn archive_disabled(live: &Live, index: usize) -> bool {
    let session = &live.app.sessions[index];
    session.working()
        || session.archiving()
        || session.deleting()
        || !session.queue.is_empty()
        || !session.inbox.items.is_empty()
        || live.app.approvals.iter().any(|p| {
            p.project_path == session.scope.project
                && p.provider == session.scope.provider.as_str()
                && p.session_id == session.remote_id
        })
        || live.app.questions.iter().any(|p| {
            p.project_path == session.scope.project
                && p.provider == session.scope.provider.as_str()
                && Some(&p.session_id) == session.remote_id.as_ref()
        })
}

pub fn overlays(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let l = live(s);
    layers.extend(super::sidebar::preview(s, k));
    crate::ui::tabs::recent::overlay(s, k, layers);
    if let Some(index) = l.app.last_archived() {
        let session = &l.app.sessions[index];
        let heading = session_machine(l, &session.scope.project).map_or_else(
            || "Session archived".to_owned(),
            |machine| format!("Session archived on {machine}"),
        );
        let width =
            rune::memo::window_layout("main-pane").map_or(480.0, |r| (r[2] - 32.0).min(480.0));
        let toast = row()
            .key("archive-toast")
            .role("status")
            .label(&heading)
            .w(width)
            .padding(10.0)
            .gap(10.0)
            .center_y()
            .on_hover_change(|s: &mut Workspace, inside, _| live_mut(s).archive_hovered = inside)
            .child(icon(&ui::ARCHIVE, 15.0).color(k.c.icon_muted))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        text(&heading)
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .truncate()
                            .help_when_truncated(heading),
                    )
                    .child(
                        ui::caption(&session.title, k)
                            .truncate()
                            .help_when_truncated(&session.title),
                    )
                    .children(
                        session
                            .error
                            .as_ref()
                            .map(|e| ui::caption(e, k).color(k.c.danger.fg)),
                    ),
            )
            .child(
                Button::new(if session.archiving() {
                    "Restoring…"
                } else {
                    "Undo"
                })
                .variant(ButtonVariant::Neutral)
                .disabled(session.archiving())
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if l.app.last_archived() == Some(index) {
                        l.app.undo_archive();
                        l.sync_editors();
                    }
                })
                .build(k)
                .h(28.0)
                .px(10.0)
                .self_center()
                .key("undo-archive"),
            )
            .child(
                quiet_button(&glyphs::CLOSE, "Dismiss archive notice")
                    .on_press(move |s: &mut Workspace| live_mut(s).app.dismiss_archive(index))
                    .build(k)
                    .key("dismiss-archive"),
            );
        let x =
            rune::memo::window_layout("main-pane").map_or(16.0, |r| r[0] + (r[2] - width) / 2.0);
        let bottom = rune::memo::window_layout("message-composer")
            .zip(rune::memo::window_layout("shell"))
            .map_or(18.0, |(composer, shell)| shell[3] - composer[1] + 12.0);
        layers.push(
            rune_kit::popover::raised(k, toast, ui::POPUP_RADIUS)
                .transition(
                    rune::Transition::offset(0.0, 6.0).combined(rune::Transition::opacity()),
                )
                .transition_motion(
                    rune::Curve::tween(0.14, rune::Easing::EASE_OUT),
                    rune::Curve::tween(0.10, rune::Easing::EASE_IN),
                )
                .pin(Some(x), None, None, Some(bottom)),
        );
    }
    attach_project_overlay(s, k, layers);
}

fn attach_project_overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let Some(index) = live(s).attach_menu else {
        return;
    };
    let l = live(s);
    if !l.app.sessions.get(index).is_some_and(|s| s.unbound) {
        return;
    }
    let mut list = col().w_full().gap(2.0);
    for project in &l.app.projects {
        let path = project.path.clone();
        let detail = l
            .app
            .services
            .worktrees(l.app.group_path(&path))
            .and_then(|listing| listing.worktrees.iter().find(|t| t.project.path == path))
            .and_then(|t| t.branch.as_deref())
            .map_or_else(|| path.clone(), |branch| format!("{branch} · {path}"));
        list = list.child(
            ui::choice(&project.name, &detail, false, k)
                .key(format!("attach-project-{}", project.path))
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    l.attach_menu = None;
                    if l.app.attach_to_project(index, path.clone()) {
                        l.schedule();
                        l.focus();
                    }
                }),
        );
    }
    let content = col()
        .w(320.0)
        .gap(6.0)
        .child(ui::popup_header("Attach to project", None, None, k))
        .children((!l.app.projects.is_empty()).then(|| {
            list.max_h(240.0).scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
        }))
        .child(
            Button::new("Open project folder…")
                .icon(&ui::FOLDER)
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    live_mut(s).attach_menu = None;
                    attach_folder(index, tx);
                })
                .build(k)
                .key("attach-open-folder"),
        );
    ui::popup(
        "attach-project-menu",
        "attach-project",
        content.role("menu").focus_group(),
        Placement::BottomStart,
        |s: &mut Workspace| live_mut(s).attach_menu = None,
        k,
        layers,
    );
}

fn attach_folder(index: usize, tx: &mut rune::Tx) {
    tx.open_folder(
        rune::FileDialogOptions {
            title: "Choose a project to attach".into(),
            ..Default::default()
        },
        move |s: &mut Workspace, result, _| {
            if let Ok(Some(path)) = result {
                let path = path.to_string_lossy().into_owned();
                let l = live_mut(s);
                if l.app.attach_to_project(index, path.clone()) {
                    l.app.open_project(path);
                    l.focus();
                }
            }
        },
    );
}

pub fn delete_confirmation(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let l = live(s);
    let Some(index) = l.delete_confirmation else {
        worktree_confirmation(l, k, layers);
        return;
    };
    let Some(session) = l.app.sessions.get(index) else {
        return;
    };
    let title = &session.title;
    let machine = session_machine(l, &session.scope.project);
    let (subject, kind, contents) = if session.remote_id.is_some() {
        let location = machine.map_or_else(String::new, |m| format!(" on {m}"));
        let provider = session.scope.provider.name();
        (
            format!("“{title}”{location}"),
            format!("the session{location}"),
            format!("its {provider} history and any child sessions"),
        )
    } else {
        let target = machine.map_or_else(String::new, |m| format!(" for {m}"));
        (
            format!("the unsent draft “{title}”{target}"),
            format!("the unsent draft{target}"),
            "its attachments".into(),
        )
    };
    // The kit header is single-line. Keep long titles and hosts intact in the wrapping body.
    const WIDTH: f32 = 460.;
    let shell = rune::memo::window_layout("shell");
    let width = shell.map_or(WIDTH, |r| WIDTH.min(r[2] - 32.));
    let heading = format!("Delete {subject}?");
    let (heading, description) = if !heading.contains(['\n', '\r'])
        && rune::text::measure(&heading, &[], k.ty.ui_medium, None).0 <= width - 64.
    {
        (
            heading,
            format!("This removes {contents}. This cannot be undone."),
        )
    } else {
        (
            "Delete session permanently?".into(),
            format!(
                "This removes {kind}, including {contents}. This cannot be undone.\n\n“{title}”"
            ),
        )
    };
    Dialog::new("delete-session", heading)
        .open(true)
        .click_outside(false)
        .width(width)
        .fit()
        .on_close(|s: &mut Workspace| live_mut(s).cancel_delete_session())
        .child(
            col()
                .w_full()
                .gap(16.0)
                .px(16.0)
                .pb(16.0)
                .child(
                    col()
                        .w_full()
                        .max_h(shell.map_or(320., |r| (r[3] - 160.).clamp(60., 320.)))
                        .scroll(rune::ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(
                            text(description)
                                .key("delete-session-description")
                                .font(k.ty.ui.lh(20.0))
                                .color(k.c.text_muted)
                                .wrap()
                                .w_full(),
                        )
                        .scroll_bar(k),
                )
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(8.0)
                        .child(
                            crate::ui::Button::new("Cancel")
                                .variant(ButtonVariant::GhostMuted)
                                .on_press(|s: &mut Workspace| live_mut(s).cancel_delete_session())
                                .build(k)
                                .key("cancel-delete-session"),
                        )
                        .child(
                            crate::ui::Button::new("Delete permanently")
                                .variant(ButtonVariant::Danger)
                                .on_press(move |s: &mut Workspace| {
                                    live_mut(s).confirm_delete_session(index)
                                })
                                .build(k)
                                .key("confirm-delete-session"),
                        ),
                ),
        )
        .build(k, layers);
}

fn worktree_confirmation(l: &Live, k: &Kit, layers: &mut Vec<El>) {
    let Some((request, changes)) = l.app.worktree_discard() else {
        return;
    };
    let branch = match &changes.branch {
        Some(branch) => format!("{branch} · branch and commits kept"),
        None => format!(
            "Detached HEAD · {}",
            changes.head_oid.get(..12).unwrap_or(&changes.head_oid)
        ),
    };
    let warning = if changes.ignored_only {
        "Deleting this worktree permanently removes its ignored files."
    } else {
        "Deleting this worktree permanently discards uncommitted changes, untracked files and ignored files."
    };
    let cancel = move |s: &mut Workspace| live_mut(s).app.answer_worktree_discard(request, false);
    let paths = changes.affected_paths.clone();
    let kit = k.clone();
    Dialog::new(format!("discard-worktree-{request}"), "Delete worktree?")
        .open(true)
        .click_outside(false)
        .width(460.)
        .fit()
        .on_close(cancel)
        .child(
            col()
                .w_full()
                .shrink()
                .min_h(0.)
                .gap(16.)
                .px(16.)
                .pb(16.)
                .child(
                    col()
                        .w_full()
                        .shrink()
                        .min_h(0.)
                        .gap(4.)
                        .scroll(rune::ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(
                            text(branch)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .w_full()
                                .wrap(),
                        )
                        .child(
                            ui::metadata(&changes.path, k)
                                .wrap()
                                .w_full()
                                .selectable(true),
                        )
                        .child(
                            text(warning)
                                .mt(8.)
                                .font(k.ty.ui.lh(20.))
                                .color(k.c.text_muted)
                                .wrap()
                                .w_full(),
                        )
                        .child(
                            col()
                                .w_full()
                                .growth(rune::GrowthSpec::default())
                                .virtual_rows(
                                    paths.len(),
                                    20.,
                                    move |_: &Workspace, i| format!("discard-{request}-{i}").into(),
                                    move |_: &Workspace, i| {
                                        ui::metadata(&paths[i], &kit)
                                            .w_full()
                                            .h(20.)
                                            .truncate()
                                            .help_when_truncated(&paths[i])
                                            .selectable(true)
                                    },
                                ),
                        )
                        .scroll_bar(k),
                )
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(8.)
                        .child(
                            Button::new("Cancel")
                                .variant(ButtonVariant::GhostMuted)
                                .on_press(cancel)
                                .build(k)
                                .autofocus()
                                .key("cancel-discard-worktree"),
                        )
                        .child(
                            Button::new("Discard and delete")
                                .variant(ButtonVariant::Danger)
                                .on_press(move |s: &mut Workspace| {
                                    live_mut(s).app.answer_worktree_discard(request, true)
                                })
                                .build(k)
                                .key("confirm-discard-worktree"),
                        ),
                ),
        )
        .build(k, layers);
}
